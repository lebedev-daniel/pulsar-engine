use std::ffi::c_void;
use std::io;
use std::mem::{self, size_of};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{self, Path, PathBuf};
use std::ptr::{self, NonNull};
use std::time::Instant;

use libloading::Library;
use pulsar_api::{
    self as abi, AbiVersion, DiagnosticLevel, EngineServices, FrameInfo, GameModuleApi,
    GameModuleDescriptor, GameModuleEntryFn, InitializeFn, RunFrameFn, ShutdownFn, Status,
    TableHeader, Utf8View,
};

use crate::{HostError, LOG_TARGET};

pub(crate) struct GameModule {
    path: PathBuf,
    lifecycle: Lifecycle,
    services: Box<HostServices>,
    instance: InstanceState,
    // The exported callbacks remain valid while this handle is held.
    _library: Library,
}

struct Lifecycle {
    initialize: InitializeFn,
    run_frame: RunFrameFn,
    shutdown: ShutdownFn,
}

enum InstanceState {
    Inactive,
    Live(Instance),
    CleanupUnverified,
}

struct Instance {
    token: NonNull<c_void>,
    initialized_at: Instant,
    last_frame: Option<(u64, u64)>,
}

impl GameModule {
    pub(crate) fn load(application_root: &Path) -> Result<Self, HostError> {
        let filename = match std::env::consts::OS {
            "linux" => "game.so",
            "windows" => "game.dll",
            os => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("Game Module loading is unavailable on {os}"),
                )
                .into());
            }
        };
        let path = path::absolute(application_root.join("bin").join(filename))?;
        // SAFETY: The application supplies the root of a trusted deployment.
        // Loading or unloading native code can run its initializers or finalizers.
        let library = unsafe { Library::new(&path) }.map_err(|error| {
            io::Error::other(format!(
                "Could not open Game Module {}: {error}",
                path.display()
            ))
        })?;
        // SAFETY: This symbol is reserved for the declared major-1 ABI entry.
        let entry = unsafe { library.get::<GameModuleEntryFn>(abi::GAME_MODULE_ENTRY_SYMBOL) }
            .map_err(|error| {
                io::Error::other(format!(
                    "Could not find pulsar_game_module_v1 in {}: {error}",
                    path.display()
                ))
            })?;

        let unset_version = AbiVersion { major: 0, minor: 0 };
        let mut descriptor = GameModuleDescriptor {
            version: unset_version,
            lifecycle: ptr::null(),
        };
        // SAFETY: The descriptor is aligned and exclusively writable for the
        // advertised capacity. The library stays loaded through the call.
        let status = unsafe {
            entry(
                abi::ABI_MIN_MINOR,
                abi::ABI_MAX_MINOR,
                &mut descriptor,
                size_of::<GameModuleDescriptor>() as u32,
            )
        };
        if status != abi::OK {
            let certified = matches!(
                status,
                abi::INVALID_ARGUMENT | abi::INCOMPATIBLE_ABI | abi::PANICKED
            ) && descriptor.version == unset_version
                && descriptor.lifecycle.is_null();
            if !certified {
                // Discovery has no Host context or Runtime. Retain the native
                // library when the module cannot certify its own cleanup.
                mem::forget(library);
            }
            return Err(lifecycle_error(
                &path,
                "negotiate ABI for",
                status,
                certified,
            ));
        }

        // SAFETY: Successful discovery lends the lifecycle table from the
        // trusted library, which remains loaded through validation and use.
        let lifecycle = unsafe { Lifecycle::validate(&descriptor) }.map_err(|reason| {
            io::Error::other(format!(
                "Invalid Game Module ABI in {}: {reason}",
                path.display()
            ))
        })?;
        Ok(Self {
            path,
            lifecycle,
            services: Box::new(HostServices {
                table: EngineServices {
                    header: TableHeader {
                        byte_size: size_of::<EngineServices>() as u32,
                        version: descriptor.version,
                        capabilities: 0,
                    },
                    report_diagnostic: Some(report_diagnostic),
                },
                active: false,
            }),
            instance: InstanceState::Inactive,
            _library: library,
        })
    }

    pub(crate) fn initialize(&mut self) -> Result<(), HostError> {
        let mut token = ptr::null_mut();
        let initialize = self.lifecycle.initialize;
        let status = self.services.call(|services, context| {
            // SAFETY: The services are lent for this call and the token slot
            // is aligned, exclusively writable, and initialized to null.
            unsafe { initialize(services, context, &mut token) }
        });
        let initialized_at = Instant::now();
        match (status, NonNull::new(token)) {
            (abi::OK, Some(token)) => {
                self.instance = InstanceState::Live(Instance {
                    token,
                    initialized_at,
                    last_frame: None,
                });
                let version = self.services.table.header.version;
                log::info!(
                    target: LOG_TARGET,
                    "Initialized Game Module {} (ABI {}.{})",
                    self.path.display(),
                    version.major,
                    version.minor
                );
                Ok(())
            }
            (abi::INVALID_ARGUMENT | abi::INCOMPATIBLE_ABI | abi::FAILED | abi::PANICKED, None) => {
                Err(lifecycle_error(&self.path, "initialize", status, true))
            }
            _ => {
                self.instance = InstanceState::CleanupUnverified;
                Err(lifecycle_error(&self.path, "initialize", status, false))
            }
        }
    }

    pub(crate) fn run_frame(&mut self) -> Result<(), HostError> {
        let InstanceState::Live(instance) = &mut self.instance else {
            return Err(io::Error::other("Game Module instance is unavailable").into());
        };
        let elapsed_ns = u64::try_from(instance.initialized_at.elapsed().as_nanos())
            .map_err(|_| io::Error::other("Game Module frame time is out of range"))?;
        let (frame_index, delta_ns) = match instance.last_frame {
            None => (0, 0),
            Some((previous_index, previous_elapsed_ns)) => (
                previous_index
                    .checked_add(1)
                    .ok_or_else(|| io::Error::other("Game Module frame index is out of range"))?,
                elapsed_ns
                    .checked_sub(previous_elapsed_ns)
                    .ok_or_else(|| io::Error::other("Game Module frame time moved backwards"))?,
            ),
        };
        let frame = FrameInfo {
            frame_index,
            elapsed_ns,
            delta_ns,
        };
        let run_frame = self.lifecycle.run_frame;
        let status = self.services.call(|services, context| {
            // SAFETY: The services are lent for this call. The module is
            // loaded and receives its original live token on the main thread.
            unsafe { run_frame(services, context, instance.token.as_ptr(), frame) }
        });
        match status {
            abi::OK => {
                instance.last_frame = Some((frame_index, elapsed_ns));
                Ok(())
            }
            abi::INVALID_ARGUMENT | abi::FAILED | abi::PANICKED => {
                Err(lifecycle_error(&self.path, "run a frame in", status, true))
            }
            _ => {
                self.instance = InstanceState::CleanupUnverified;
                Err(lifecycle_error(&self.path, "run a frame in", status, false))
            }
        }
    }

    pub(crate) fn shutdown(&mut self) -> Result<(), HostError> {
        let InstanceState::Live(instance) = &self.instance else {
            return Ok(());
        };
        let token = instance.token;
        // Shutdown consumes the token regardless of its result.
        self.instance = InstanceState::CleanupUnverified;
        let shutdown = self.lifecycle.shutdown;
        let status = self.services.call(|services, context| {
            // SAFETY: Frame dispatch has stopped. The Runtime and library
            // are alive and the original token is passed exactly once.
            unsafe { shutdown(services, context, token.as_ptr()) }
        });
        let certified = matches!(status, abi::OK | abi::FAILED | abi::PANICKED);
        if certified {
            self.instance = InstanceState::Inactive;
        }
        if status == abi::OK {
            Ok(())
        } else {
            Err(lifecycle_error(&self.path, "shut down", status, certified))
        }
    }

    pub(crate) fn cleanup_unverified(&self) -> bool {
        matches!(self.instance, InstanceState::CleanupUnverified)
    }
}

impl Lifecycle {
    /// # Safety
    /// A non-null lifecycle pointer comes from a loaded, trusted module with
    /// a readable fixed header, accurately advertised size, and ABI slots.
    unsafe fn validate(descriptor: &GameModuleDescriptor) -> Result<Self, &'static str> {
        if descriptor.version.major != abi::ABI_MAJOR
            || !(abi::ABI_MIN_MINOR..=abi::ABI_MAX_MINOR).contains(&descriptor.version.minor)
        {
            return Err("negotiated version is outside the Host's supported range");
        }

        let table = descriptor.lifecycle;
        let header = table.cast::<TableHeader>();
        if header.is_null() || !header.is_aligned() {
            return Err("lifecycle header is null or misaligned");
        }
        // SAFETY: Only the validated, fixed header is accessed here. The
        // module owns the readable memory while the library is loaded.
        let header = unsafe { &*header };
        if header.version != descriptor.version {
            return Err("lifecycle header version differs from the negotiated version");
        }
        if (header.byte_size as usize) < size_of::<GameModuleApi>() || !table.is_aligned() {
            return Err("required lifecycle prefix is too small or misaligned");
        }

        // SAFETY: The full prefix, including all three slots and their
        // alignment and padding, is covered by the validated table. Copy
        // only the required fields through the original raw pointer.
        let (initialize, run_frame, shutdown) =
            unsafe { ((*table).initialize, (*table).run_frame, (*table).shutdown) };
        Ok(Self {
            initialize: initialize.ok_or("missing initialize callback")?,
            run_frame: run_frame.ok_or("missing run_frame callback")?,
            shutdown: shutdown.ok_or("missing shutdown callback")?,
        })
    }
}

struct HostServices {
    table: EngineServices,
    active: bool,
}

impl HostServices {
    fn call(
        &mut self,
        invoke: impl FnOnce(*const EngineServices, *mut c_void) -> Status,
    ) -> Status {
        self.active = true;
        let context = ptr::from_mut(self);
        // SAFETY: The table belongs to this live, boxed context. Both
        // pointers are lent together for the synchronous lifecycle call.
        let table = unsafe { &raw const (*context).table };
        let status = invoke(table, context.cast());
        self.active = false;
        status
    }
}

/// # Safety
/// The module calls on the main thread with its lent context and keeps the
/// buffers readable for the duration of this call.
unsafe extern "C" fn report_diagnostic(
    context: *mut c_void,
    level: DiagnosticLevel,
    target: Utf8View,
    message: Utf8View,
) -> Status {
    let context = context.cast::<HostServices>();
    if context.is_null() || !context.is_aligned() {
        return abi::INVALID_ARGUMENT;
    }
    // SAFETY: The module supplies the context lent by the Host for this call.
    if !unsafe { (*context).active } {
        return abi::INVALID_ARGUMENT;
    }
    let level = match level {
        abi::DIAGNOSTIC_ERROR => log::Level::Error,
        abi::DIAGNOSTIC_WARN => log::Level::Warn,
        abi::DIAGNOSTIC_INFO => log::Level::Info,
        abi::DIAGNOSTIC_DEBUG => log::Level::Debug,
        abi::DIAGNOSTIC_TRACE => log::Level::Trace,
        _ => return abi::INVALID_ARGUMENT,
    };
    // SAFETY: Under the callback contract, nonempty view buffers are readable
    // for the length of this call. The helper validates their shape and UTF-8.
    let (Some(target), Some(message)) = (unsafe { (utf8(&target), utf8(&message)) }) else {
        return abi::INVALID_ARGUMENT;
    };

    match catch_unwind(|| log::log!(target: target, level, "{message}")) {
        Ok(()) => abi::OK,
        Err(payload) => {
            // A custom panic payload can itself panic when dropped. Keep
            // that second payload contained at the boundary as well.
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                mem::forget(payload);
            }
            abi::PANICKED
        }
    }
}

/// # Safety
/// A nonempty view with valid shape points to one readable allocation of at
/// least the advertised length, live for the duration of the borrow.
unsafe fn utf8(view: &Utf8View) -> Option<&str> {
    if view.len == 0 {
        return Some("");
    }
    let len = usize::try_from(view.len).ok()?;
    if view.data.is_null() || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: The length and pointer shape are checked and the caller
    // supplies the readable borrow for this callback.
    let bytes = unsafe { std::slice::from_raw_parts(view.data, len) };
    str::from_utf8(bytes).ok()
}

fn lifecycle_error(path: &Path, operation: &str, status: Status, certified: bool) -> HostError {
    let reason = match status {
        abi::OK => "contradictory success result",
        abi::INVALID_ARGUMENT => "invalid argument",
        abi::INCOMPATIBLE_ABI => "incompatible ABI",
        abi::FAILED => "operation failed",
        abi::PANICKED => "module panicked",
        abi::CLEANUP_INCOMPLETE => "module reported incomplete cleanup",
        _ => "unexpected status",
    };
    let cleanup = if certified {
        ""
    } else {
        ". Cleanup is unverified, so the Host is retaining the module until process exit"
    };
    io::Error::other(format!(
        "Could not {operation} Game Module {}: {reason} (status {}){cleanup}",
        path.display(),
        status.0
    ))
    .into()
}
