use std::ffi::c_void;
use std::io;
use std::mem::{self, offset_of, size_of};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{self, Path, PathBuf};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use libloading::Library;
use pulsar_api::{
    self as abi, AbiVersion, CollectDrawsFn, DiagnosticLevel, EngineServices, EngineServicesV3_0,
    FrameInfo, GameModuleApi, GameModuleDescriptor, GameModuleEntryFn, InitializeFn, MeshDraw,
    MeshHandle, RenderViewFn, RenderViewOutput, RunFrameFn, ShutdownFn, Status, TableHeader,
    Utf8View,
};
use pulsar_runtime::{
    DrawCommand, EngineRuntime, Mat4, MeshHandle as RuntimeMeshHandle, Projection, Quat,
    RenderView, Vec3,
};

use crate::{HostError, LOG_TARGET};

static LAST_INSTANCE_ID: AtomicU64 = AtomicU64::new(0);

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
    render_view: RenderViewFn,
    collect_draws: CollectDrawsFn,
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
        // SAFETY: This symbol is reserved for the declared major-3 ABI entry.
        let entry = unsafe { library.get::<GameModuleEntryFn>(abi::GAME_MODULE_ENTRY_SYMBOL) }
            .map_err(|error| {
                io::Error::other(format!(
                    "Could not find pulsar_game_module_v3 in {}: {error}",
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
            services: Box::new(HostServices::new(descriptor.version)),
            instance: InstanceState::Inactive,
            _library: library,
        })
    }

    pub(crate) fn initialize(&mut self, runtime: &mut EngineRuntime) -> Result<(), HostError> {
        let previous_id = LAST_INSTANCE_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| io::Error::other("Game Module instance identities exhausted"))?;
        self.services.owner = previous_id + 1;
        let mut token = ptr::null_mut();
        let initialize = self.lifecycle.initialize;
        let status = self
            .services
            .call(LifecycleCall::Initialize, runtime, |services, context| {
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
                self.services.release_pending(runtime);
                let version = self.services.version;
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
                self.services.release_all(runtime);
                Err(lifecycle_error(&self.path, "initialize", status, true))
            }
            _ => {
                self.instance = InstanceState::CleanupUnverified;
                Err(lifecycle_error(&self.path, "initialize", status, false))
            }
        }
    }

    pub(crate) fn run_frame(&mut self, runtime: &mut EngineRuntime) -> Result<(), HostError> {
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
        debug_assert!(self.services.draws.is_empty());
        let status = self
            .services
            .call(LifecycleCall::Frame, runtime, |services, context| {
                // SAFETY: The services are lent for this call. The module is
                // loaded and receives its original live token on the main thread.
                unsafe { run_frame(services, context, instance.token.as_ptr(), frame) }
            });
        match status {
            abi::OK => {
                instance.last_frame = Some((frame_index, elapsed_ns));
                self.services.release_pending(runtime);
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

    pub(crate) fn render_view(&mut self) -> Result<Option<RenderView>, HostError> {
        let InstanceState::Live(instance) = &self.instance else {
            return Err(io::Error::other("Game Module instance is unavailable").into());
        };
        let mut output = RenderViewOutput {
            projection_kind: u32::MAX,
            ..RenderViewOutput::NONE
        };
        // SAFETY: The original live token and exclusive output storage are
        // lent for this serialized call. The module remains loaded.
        let status = unsafe { (self.lifecycle.render_view)(instance.token.as_ptr(), &mut output) };
        match status {
            abi::OK => {}
            abi::INVALID_ARGUMENT | abi::FAILED | abi::PANICKED => {
                return Err(lifecycle_error(
                    &self.path,
                    "acquire the render view from",
                    status,
                    true,
                ));
            }
            _ => {
                self.instance = InstanceState::CleanupUnverified;
                return Err(lifecycle_error(
                    &self.path,
                    "acquire the render view from",
                    status,
                    false,
                ));
            }
        }

        let projection = match output.projection_kind {
            abi::VIEW_NONE => return Ok(None),
            abi::VIEW_PERSPECTIVE => Projection::Perspective {
                vertical_fov: output.vertical,
                near: output.near,
                far: output.far,
            },
            abi::VIEW_ORTHOGRAPHIC => Projection::Orthographic {
                vertical_size: output.vertical,
                near: output.near,
                far: output.far,
            },
            tag => {
                log::warn!(target: LOG_TARGET, "Skipping scene rendering for Game Module {} with unknown RenderView projection tag {tag}", self.path.display());
                return Ok(None);
            }
        };
        Ok(Some(RenderView {
            origin: Vec3::from_array(output.origin),
            orientation: Quat::from_array(output.orientation_xyzw),
            projection,
        }))
    }

    pub(crate) fn frame_draws(&self) -> &[DrawCommand] {
        &self.services.draws
    }

    pub(crate) fn collect_draws(&mut self) -> Result<(), HostError> {
        let InstanceState::Live(instance) = &self.instance else {
            return Err(io::Error::other("Game Module instance is unavailable").into());
        };
        self.services.draws.clear();
        self.services.draw_status = Some(abi::OK);
        // SAFETY: The module and its original live token are available for the
        // serialized call. Only the frame sink can use the lent context.
        let status = unsafe {
            (self.lifecycle.collect_draws)(
                instance.token.as_ptr(),
                ptr::from_mut(self.services.as_mut()).cast(),
                Some(collect_mesh),
            )
        };
        let draw_status = self.services.draw_status.take().expect("active draw sink");
        let status = if status == abi::OK {
            draw_status
        } else {
            status
        };
        match status {
            abi::OK => Ok(()),
            abi::INVALID_ARGUMENT | abi::FAILED | abi::PANICKED => {
                self.services.draws.clear();
                Err(lifecycle_error(
                    &self.path,
                    "collect draws from",
                    status,
                    true,
                ))
            }
            _ => {
                self.instance = InstanceState::CleanupUnverified;
                Err(lifecycle_error(
                    &self.path,
                    "collect draws from",
                    status,
                    false,
                ))
            }
        }
    }

    pub(crate) fn finish_frame(&mut self) {
        self.services.draws.clear();
    }

    pub(crate) fn shutdown(&mut self, runtime: &mut EngineRuntime) -> Result<(), HostError> {
        let InstanceState::Live(instance) = &self.instance else {
            return Ok(());
        };
        let token = instance.token;
        // Shutdown consumes the token regardless of its result.
        self.instance = InstanceState::CleanupUnverified;
        let shutdown = self.lifecycle.shutdown;
        let status = self
            .services
            .call(LifecycleCall::Shutdown, runtime, |services, context| {
                // SAFETY: Frame dispatch has stopped. The Runtime and library
                // are alive and the original token is passed exactly once.
                unsafe { shutdown(services, context, token.as_ptr()) }
            });
        let certified = matches!(status, abi::OK | abi::FAILED | abi::PANICKED);
        if certified {
            self.instance = InstanceState::Inactive;
            self.services.release_all(runtime);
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
        if (header.byte_size as usize) < offset_of!(GameModuleApi, describe_gameplay)
            || !table.is_aligned()
        {
            return Err("required lifecycle prefix is too small or misaligned");
        }

        // SAFETY: The validated table covers all required slots. Copy
        // only the required fields through the original raw pointer.
        let (initialize, run_frame, shutdown, render_view, collect_draws) = unsafe {
            (
                (*table).initialize,
                (*table).run_frame,
                (*table).shutdown,
                (*table).render_view,
                (*table).collect_draws,
            )
        };
        Ok(Self {
            initialize: initialize.ok_or("missing initialize callback")?,
            run_frame: run_frame.ok_or("missing run_frame callback")?,
            shutdown: shutdown.ok_or("missing shutdown callback")?,
            render_view: render_view.ok_or("missing render_view callback")?,
            collect_draws: collect_draws.ok_or("missing collect_draws callback")?,
        })
    }
}

static SERVICES: EngineServicesV3_0 = EngineServicesV3_0 {
    base: EngineServices {
        header: TableHeader {
            byte_size: size_of::<EngineServicesV3_0>() as u32,
            version: AbiVersion {
                major: abi::ABI_MAJOR,
                minor: abi::ABI_MIN_MINOR,
            },
            capabilities: abi::CAPABILITY_MESH_SERVICES,
        },
        report_diagnostic: Some(report_diagnostic),
    },
    load_mesh: Some(load_mesh),
    release_mesh: Some(release_mesh),
};

enum LifecycleCall {
    Initialize,
    Frame,
    Shutdown,
}

struct ActiveCall {
    kind: LifecycleCall,
    runtime: NonNull<EngineRuntime>,
}

struct MeshClaim {
    generation: u64,
    mesh: Option<RuntimeMeshHandle>,
}

struct HostServices {
    version: AbiVersion,
    active_call: Option<ActiveCall>,
    owner: u64,
    claims: Vec<MeshClaim>,
    free_slots: Vec<u32>,
    draws: Vec<DrawCommand>,
    // None outside extraction. A fatal sink failure invalidates the frame.
    draw_status: Option<Status>,
    pending_releases: Vec<RuntimeMeshHandle>,
}

impl HostServices {
    fn new(version: AbiVersion) -> Self {
        Self {
            version,
            active_call: None,
            owner: 0,
            claims: Vec::new(),
            free_slots: Vec::new(),
            draws: Vec::new(),
            draw_status: None,
            pending_releases: Vec::new(),
        }
    }

    fn call(
        &mut self,
        kind: LifecycleCall,
        runtime: &mut EngineRuntime,
        invoke: impl FnOnce(*const EngineServices, *mut c_void) -> Status,
    ) -> Status {
        // Preserve provenance for the appended mesh slots.
        let table = (&raw const SERVICES).cast();
        self.active_call = Some(ActiveCall {
            kind,
            runtime: NonNull::from(runtime),
        });
        let status = invoke(table, ptr::from_mut(self).cast());
        self.active_call = None;
        status
    }

    fn load_mesh(&mut self, runtime: &mut EngineRuntime, path: &str) -> Result<MeshHandle, Status> {
        let slot = if let Some(&slot) = self.free_slots.last() {
            slot
        } else {
            let slot = u32::try_from(self.claims.len()).map_err(|_| abi::FAILED)?;
            self.claims.try_reserve(1).map_err(|_| abi::FAILED)?;
            slot
        };
        // The slot and its storage are ready before the Runtime acquires a claim.
        let mesh = runtime.load_mesh(path).map_err(|_| abi::FAILED)?;
        if self.free_slots.pop().is_none() {
            self.claims.push(MeshClaim {
                generation: 1,
                mesh: None,
            });
        }
        let claim = &mut self.claims[slot as usize];
        claim.mesh = Some(mesh);
        Ok(MeshHandle {
            kind: abi::MESH_HANDLE_KIND,
            slot,
            owner: self.owner,
            generation: claim.generation,
        })
    }

    fn resolve_mesh(&self, handle: MeshHandle) -> Option<RuntimeMeshHandle> {
        if handle.kind != abi::MESH_HANDLE_KIND || handle.owner == 0 || handle.owner != self.owner {
            return None;
        }
        let claim = self.claims.get(handle.slot as usize)?;
        if claim.generation != handle.generation {
            return None;
        }
        claim.mesh
    }

    fn release_mesh(&mut self, handle: MeshHandle) -> Result<(), Status> {
        let mesh = self.resolve_mesh(handle).ok_or(abi::INVALID_ARGUMENT)?;
        let next_generation = handle.generation.checked_add(1);
        self.pending_releases
            .try_reserve(1)
            .map_err(|_| abi::FAILED)?;
        if next_generation.is_some() {
            self.free_slots.try_reserve(1).map_err(|_| abi::FAILED)?;
        }

        // Invalidate the handle now and release its Runtime claim when the
        // current lifecycle call completes successfully or cleanup is certified.
        self.pending_releases.push(mesh);
        let claim = &mut self.claims[handle.slot as usize];
        claim.mesh = None;
        if let Some(generation) = next_generation {
            claim.generation = generation;
            self.free_slots.push(handle.slot);
        }
        Ok(())
    }

    fn release_pending(&mut self, runtime: &mut EngineRuntime) {
        for mesh in self.pending_releases.drain(..) {
            runtime.release_mesh(mesh);
        }
    }

    fn release_all(&mut self, runtime: &mut EngineRuntime) {
        self.owner = 0;
        self.draws.clear();
        self.release_pending(runtime);
        for claim in self.claims.drain(..) {
            if let Some(mesh) = claim.mesh {
                runtime.release_mesh(mesh);
            }
        }
        self.free_slots.clear();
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
    // SAFETY: The module supplies the context lent by the Host for this call.
    if unsafe { active_services(context) }.is_none() {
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

    contain_service_unwind(|| {
        log::log!(target: target, level, "{message}");
        Ok(())
    })
}

/// # Safety
/// The module uses the lent context on the main thread. The path and output
/// satisfy the readable and exclusive writable borrows in the mesh ABI.
unsafe extern "C" fn load_mesh(
    context: *mut c_void,
    path: Utf8View,
    out_mesh: *mut MeshHandle,
) -> Status {
    let load = |services: &mut HostServices, mut runtime: NonNull<EngineRuntime>| {
        if out_mesh.is_null() || !out_mesh.is_aligned() {
            return Err(abi::INVALID_ARGUMENT);
        }
        // SAFETY: The module supplies the readable path for this call.
        let path = unsafe { utf8(&path) }.ok_or(abi::INVALID_ARGUMENT)?;
        // SAFETY: The Host lends the Runtime exclusively to the active call.
        let mesh = services.load_mesh(unsafe { runtime.as_mut() }, path)?;
        // SAFETY: The checked output is exclusively writable and disjoint.
        unsafe { out_mesh.write(mesh) };
        Ok(())
    };
    // SAFETY: The module supplies its lent context and serializes service calls.
    unsafe { with_mesh_services(context, load) }
}

/// # Safety
/// The module uses the context lent for this lifecycle call on the main thread.
unsafe extern "C" fn release_mesh(context: *mut c_void, handle: MeshHandle) -> Status {
    // SAFETY: The module supplies its lent context and serializes service calls.
    unsafe { with_mesh_services(context, |services, _| services.release_mesh(handle)) }
}

/// # Safety
/// The module supplies the context lent to `collect_draws` and serializes
/// all sink calls on the main thread while that context is live.
unsafe extern "C" fn collect_mesh(context: *mut c_void, draw: MeshDraw) -> Status {
    let services = context.cast::<HostServices>();
    if services.is_null() || !services.is_aligned() {
        return abi::INVALID_ARGUMENT;
    }
    // SAFETY: The Host lent the boxed context exclusively for extraction.
    let services = unsafe { &mut *services };
    match services.draw_status {
        Some(abi::OK) => {}
        Some(status) => return status,
        None => return abi::INVALID_ARGUMENT,
    }
    let status = contain_service_unwind(|| {
        let mesh = services
            .resolve_mesh(draw.mesh)
            .ok_or(abi::INVALID_ARGUMENT)?;
        let model = Mat4::from_cols_array(&draw.model);
        if !model.is_finite() {
            return Err(abi::INVALID_ARGUMENT);
        }
        services.draws.try_reserve(1).map_err(|_| abi::FAILED)?;
        services.draws.push(DrawCommand { mesh, model });
        Ok(())
    });
    if matches!(status, abi::FAILED | abi::PANICKED) {
        services.draw_status = Some(status);
    }
    status
}

/// # Safety
/// A non-null, aligned context points to the boxed Host services storage
/// lent to this module. The caller serializes access on the main thread.
unsafe fn active_services(context: *mut c_void) -> Option<NonNull<HostServices>> {
    let context = NonNull::new(context.cast::<HostServices>())?;
    if !context.is_aligned() {
        return None;
    }
    // SAFETY: The checked context points to the live boxed services storage.
    if unsafe { (*context.as_ptr()).active_call.is_none() } {
        return None;
    }
    Some(context)
}

/// # Safety
/// The context meets `active_services`'s contract. The call is synchronous
/// and cannot reenter the module or borrow the Runtime outside this callback.
unsafe fn with_mesh_services(
    context: *mut c_void,
    invoke: impl FnOnce(&mut HostServices, NonNull<EngineRuntime>) -> Result<(), Status>,
) -> Status {
    // SAFETY: The module supplies the context lent by the Host for this call.
    let Some(mut context) = (unsafe { active_services(context) }) else {
        return abi::INVALID_ARGUMENT;
    };
    // SAFETY: The main thread serializes service calls and the Host is
    // waiting for the module lifecycle call to return.
    let services = unsafe { context.as_mut() };
    let Some(ActiveCall {
        kind: LifecycleCall::Initialize | LifecycleCall::Frame,
        runtime,
    }) = services.active_call
    else {
        return abi::INVALID_ARGUMENT;
    };
    contain_service_unwind(|| invoke(services, runtime))
}

fn contain_service_unwind(operation: impl FnOnce() -> Result<(), Status>) -> Status {
    match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(Ok(())) => abi::OK,
        Ok(Err(status)) => status,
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
