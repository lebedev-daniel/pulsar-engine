use std::ffi::c_void;
use std::mem::{self, offset_of, size_of};
use std::panic::{AssertUnwindSafe, UnwindSafe, catch_unwind};
use std::ptr::{self, NonNull};

use pulsar_api::{
    ABI_MAJOR, ABI_MIN_MINOR, AbiVersion, BUFFER_TOO_SMALL, CAPABILITY_DESCRIBE_GAMEPLAY,
    CAPABILITY_MESH_SERVICES, CLEANUP_INCOMPLETE, CatalogDiagnosticBuffer, CollectMeshFn,
    EngineServices, EngineServicesV3_0, FAILED, FrameInfo, GameModuleApi, GameModuleDescriptor,
    INCOMPATIBLE_ABI, INVALID_ARGUMENT, OK, PANICKED, RenderViewOutput, ReportDiagnosticFn, Status,
    TableHeader, VIEW_ORTHOGRAPHIC, VIEW_PERSPECTIVE,
};

use crate::catalog::{self, MAX_BUFFER_SIZE};
use crate::services::{MeshCallbacks, Services};
use crate::session::{FrameError, ModuleSession};
use crate::{Projection, RenderView};

static LIFECYCLE: GameModuleApi = GameModuleApi {
    header: TableHeader {
        byte_size: size_of::<GameModuleApi>() as u32,
        version: AbiVersion {
            major: ABI_MAJOR,
            minor: ABI_MIN_MINOR,
        },
        capabilities: CAPABILITY_DESCRIBE_GAMEPLAY,
    },
    initialize: Some(initialize),
    run_frame: Some(run_frame),
    shutdown: Some(shutdown),
    render_view: Some(render_view),
    collect_draws: Some(collect_draws),
    describe_gameplay: Some(describe_gameplay),
};

/// Negotiates and writes the descriptor for a Game Module ABI major 3 export.
///
/// # Safety
/// If the output pointer is non-null and aligned and its advertised capacity
/// covers the descriptor, it must point to an exclusively writable buffer with
/// that capacity.
pub unsafe fn discover_v3(
    min_minor: u32,
    max_minor: u32,
    out_descriptor: *mut GameModuleDescriptor,
    out_descriptor_size: u32,
) -> Status {
    let descriptor = contain_unwind(PANICKED, || {
        if min_minor > max_minor
            || out_descriptor.is_null()
            || !out_descriptor.is_aligned()
            || (out_descriptor_size as usize) < size_of::<GameModuleDescriptor>()
        {
            return Err(INVALID_ARGUMENT);
        }
        if !(min_minor..=max_minor).contains(&LIFECYCLE.header.version.minor) {
            return Err(INCOMPATIBLE_ABI);
        }

        Ok(GameModuleDescriptor {
            version: LIFECYCLE.header.version,
            lifecycle: &raw const LIFECYCLE,
        })
    });

    match descriptor {
        Ok(descriptor) => {
            // SAFETY: The checked buffer has the alignment and capacity for
            // the descriptor. The caller grants exclusive write access.
            unsafe { out_descriptor.write(descriptor) };
            OK
        }
        Err(status) => status,
    }
}

/// # Safety
/// The caller supplies live, exclusively writable, disjoint outputs according
/// to the catalog ABI. Calls are serialized on the main thread.
unsafe extern "C" fn describe_gameplay(
    buffer: *mut u8,
    capacity: u32,
    out_size: *mut u32,
    diagnostic: CatalogDiagnosticBuffer,
) -> Status {
    if !valid_catalog_buffer(buffer, capacity)
        || out_size.is_null()
        || !out_size.is_aligned()
        || !valid_catalog_buffer(diagnostic.data, diagnostic.capacity)
        || !diagnostic.out_size.is_aligned()
        || (diagnostic.out_size.is_null() && diagnostic.capacity != 0)
    {
        return INVALID_ARGUMENT;
    }

    let prepared = contain_unwind(PANICKED, || Ok(catalog::build()));
    let (status, message): (Status, &[u8]) = match &prepared {
        Ok(Ok(bytes)) => {
            // The bounded writer keeps lengths representable in the ABI.
            let size = bytes.len() as u32;
            let status = if buffer.is_null() {
                OK
            } else if capacity < size {
                BUFFER_TOO_SMALL
            } else {
                // SAFETY: The caller grants exclusive access to this buffer.
                // Its capacity covers the initialized, disjoint payload.
                unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len()) };
                OK
            };
            // SAFETY: The checked size slot is aligned and exclusively
            // writable, and cannot overlap either buffer.
            unsafe { out_size.write(size) };
            (status, b"")
        }
        Ok(Err(message)) => (FAILED, message),
        Err(PANICKED) => (PANICKED, b"gameplay catalog preparation panicked"),
        Err(status) => (*status, b"gameplay catalog cleanup could not be certified"),
    };

    if !diagnostic.out_size.is_null() {
        let size = message.len() as u32;
        if size != 0 && size <= diagnostic.capacity {
            // SAFETY: Positive capacity requires a non-null buffer. The
            // validated range is writable and disjoint from the message.
            unsafe { ptr::copy_nonoverlapping(message.as_ptr(), diagnostic.data, message.len()) };
        }
        // SAFETY: The enabled size slot was checked for alignment and the
        // caller keeps it exclusively writable for the call.
        unsafe { diagnostic.out_size.write(size) };
    }
    status
}

fn valid_catalog_buffer(data: *mut u8, capacity: u32) -> bool {
    data.is_null() == (capacity == 0)
        && usize::try_from(capacity).is_ok_and(|capacity| capacity <= MAX_BUFFER_SIZE)
}

/// # Safety
/// The Host supplies service arguments under the ABI contract and an aligned,
/// exclusively writable, null-initialized token slot.
unsafe extern "C" fn initialize(
    services: *const EngineServices,
    context: *mut c_void,
    out_state: *mut *mut c_void,
) -> Status {
    if out_state.is_null() || !out_state.is_aligned() {
        return INVALID_ARGUMENT;
    }
    // SAFETY: The aligned slot contains an initialized pointer according to
    // the Host's contract, and the Host grants access for this call.
    if !unsafe { out_state.read() }.is_null() {
        return INVALID_ARGUMENT;
    }

    // Keep ownership outside the unwind boundary so a failing callback and
    // the destruction of its partial state have separate panic boundaries.
    let mut candidate = None;
    let result = contain_unwind(
        PANICKED,
        AssertUnwindSafe(|| {
            // SAFETY: The Host lends the table and context for this call. The
            // scoped service validation precedes creation of any instance state.
            unsafe {
                with_services(services, context, |mut services| {
                    let session = ModuleSession::new(&mut services).map_err(|()| FAILED)?;
                    candidate
                        .insert(session)
                        .initialize_game_rules(&mut services)
                        .map_err(|()| FAILED)
                })
            }
            .map_err(|error| match error {
                ServiceArgumentsError::Invalid => INVALID_ARGUMENT,
                ServiceArgumentsError::Incompatible => INCOMPATIBLE_ABI,
            })?
        }),
    );

    match (result, candidate) {
        (Ok(()), Some(session)) => {
            // SAFETY: The Host's checked slot is still exclusively writable.
            // The token carries the module's allocation until consuming shutdown.
            unsafe { out_state.write(Box::into_raw(Box::new(session)).cast()) };
            OK
        }
        (Ok(()), None) => FAILED,
        (Err(CLEANUP_INCOMPLETE), candidate) => {
            mem::forget(candidate);
            CLEANUP_INCOMPLETE
        }
        (Err(status), Some(session)) => drop_session(session).err().unwrap_or(status),
        (Err(status), None) => status,
    }
}

/// # Safety
/// The Host supplies the unchanged live session token and valid service
/// arguments. Calls are serialized on the main thread, with no reentry.
unsafe extern "C" fn run_frame(
    services: *const EngineServices,
    context: *mut c_void,
    state: *mut c_void,
    frame: FrameInfo,
) -> Status {
    let session = state.cast::<ModuleSession>();
    if session.is_null() || !session.is_aligned() {
        return CLEANUP_INCOMPLETE;
    }

    // SAFETY: The Host returns the original live token and serializes module
    // calls. This borrow lasts only for this frame.
    let session = unsafe { &mut *session };
    // The World restores checked-out values on unwind. The session keeps
    // ownership of live and queued values even when a frame ends early.
    let result = contain_unwind(
        PANICKED,
        AssertUnwindSafe(|| {
            // SAFETY: The Host lends both service arguments for this call. The
            // scoped service borrow ends before returning to the Host.
            let dispatch = unsafe {
                with_services(services, context, |mut services| {
                    session.run_frame(frame.into(), &mut services)
                })
            };
            dispatch
                .map_err(|_| INVALID_ARGUMENT)?
                .map_err(|error| match error {
                    FrameError::InvalidTiming => INVALID_ARGUMENT,
                    FrameError::MeshRelease => FAILED,
                })
        }),
    );
    if session.cleanup_uncertain() {
        return CLEANUP_INCOMPLETE;
    }
    result.err().unwrap_or(OK)
}

/// # Safety
/// The Host supplies the live session token and exclusive output storage
/// under `RenderViewFn`'s contract. Calls are serialized without reentry.
unsafe extern "C" fn render_view(state: *const c_void, out_view: *mut RenderViewOutput) -> Status {
    let session = state.cast::<ModuleSession>();
    if session.is_null() || !session.is_aligned() {
        return CLEANUP_INCOMPLETE;
    }
    if out_view.is_null() || !out_view.is_aligned() {
        return INVALID_ARGUMENT;
    }

    // SAFETY: The original live token is borrowed for this serialized call.
    let session = unsafe { &*session };
    if session.cleanup_uncertain() {
        return CLEANUP_INCOMPLETE;
    }
    let result = contain_unwind(
        PANICKED,
        AssertUnwindSafe(|| {
            Ok(session
                .render_view()
                .map_or(RenderViewOutput::NONE, encode_view))
        }),
    );
    match result {
        Ok(view) => {
            // SAFETY: The output is aligned and exclusively writable for this call.
            unsafe { out_view.write(view) };
            OK
        }
        Err(status) => status,
    }
}

/// # Safety
/// The Host supplies the live session token and a synchronous frame sink
/// under `CollectDrawsFn`'s contract. Calls are serialized without reentry.
unsafe extern "C" fn collect_draws(
    state: *const c_void,
    sink_context: *mut c_void,
    sink: Option<CollectMeshFn>,
) -> Status {
    let session = state.cast::<ModuleSession>();
    if session.is_null() || !session.is_aligned() {
        return CLEANUP_INCOMPLETE;
    }
    let Some(sink) = sink.filter(|_| !sink_context.is_null()) else {
        return INVALID_ARGUMENT;
    };

    // SAFETY: The Host lends the original live token for this serialized call.
    let session = unsafe { &*session };
    if session.cleanup_uncertain() {
        return CLEANUP_INCOMPLETE;
    }
    contain_unwind(
        PANICKED,
        AssertUnwindSafe(|| {
            session.collect_draws(&mut |draw| {
                // SAFETY: The Host lends the sink and context synchronously
                // for this call. The mesh instance crosses the ABI by value.
                unsafe { sink(sink_context, draw) }
            });
            Ok(())
        }),
    )
    .err()
    .unwrap_or(OK)
}

fn encode_view(view: RenderView) -> RenderViewOutput {
    let (projection_kind, vertical, near, far) = match view.projection {
        Projection::Perspective {
            vertical_fov,
            near,
            far,
        } => (VIEW_PERSPECTIVE, vertical_fov, near, far),
        Projection::Orthographic {
            vertical_size,
            near,
            far,
        } => (VIEW_ORTHOGRAPHIC, vertical_size, near, far),
    };
    RenderViewOutput {
        projection_kind,
        origin: view.origin.to_array(),
        orientation_xyzw: view.orientation.to_array(),
        vertical,
        near,
        far,
    }
}

/// # Safety
/// The Host supplies the unchanged live session token and valid service
/// arguments. All frame dispatch has stopped and this is the only shutdown
/// call for the token.
unsafe extern "C" fn shutdown(
    services: *const EngineServices,
    context: *mut c_void,
    state: *mut c_void,
) -> Status {
    contain_unwind(CLEANUP_INCOMPLETE, || {
        let session = state.cast::<ModuleSession>();
        if session.is_null() || !session.is_aligned() {
            return Err(CLEANUP_INCOMPLETE);
        }

        // SAFETY: Initialization produced this token with Box::into_raw. The
        // Host has stopped dispatch and calls shutdown exactly once.
        let session = unsafe { Box::from_raw(session) };
        // SAFETY: The Host keeps the table and context available for shutdown.
        let validation = unsafe { with_services(services, context, |_| ()) };
        drop_session(*session)?;
        validation.map_err(|_| FAILED)
    })
    .err()
    .unwrap_or(OK)
}

fn drop_session(session: ModuleSession) -> Result<(), Status> {
    let (world, game_rules) = session.into_gameplay();
    // Drop entities before GameRules. Keep their panic boundaries separate so
    // a GameRules destructor cannot run while an entity panic is unwinding.
    let world_result = contain_unwind(
        CLEANUP_INCOMPLETE,
        AssertUnwindSafe(move || {
            drop(world);
            Ok(())
        }),
    );
    let rules_result = contain_unwind(
        CLEANUP_INCOMPLETE,
        AssertUnwindSafe(move || {
            drop(game_rules);
            Ok(())
        }),
    );
    world_result.and(rules_result)
}

enum ServiceArgumentsError {
    Invalid,
    Incompatible,
}

/// # Safety
/// The Host lends a readable table with an initialized fixed header and
/// accurately advertised bytes, and a valid context for the duration of this
/// call. It supplies valid nullable C function pointers in populated slots.
/// Service access is on the main thread and prohibits reentry.
unsafe fn with_services<R>(
    services: *const EngineServices,
    context: *mut c_void,
    use_services: impl for<'call> FnOnce(Services<'call>) -> R,
) -> Result<R, ServiceArgumentsError> {
    let context = NonNull::new(context).ok_or(ServiceArgumentsError::Invalid)?;
    let header = services.cast::<TableHeader>();
    if header.is_null() || !header.is_aligned() {
        return Err(ServiceArgumentsError::Invalid);
    }

    // SAFETY: The provider guarantees a readable fixed header. This reference
    // covers only that header, whose alignment was checked above.
    let header = unsafe { &*header };
    let byte_size = header.byte_size as usize;
    if header.version != LIFECYCLE.header.version || byte_size < size_of::<EngineServices>() {
        return Err(ServiceArgumentsError::Incompatible);
    }

    // SAFETY: The Host guarantees the advertised bytes, and the offset and
    // type identify the required diagnostic callback field.
    let report = unsafe {
        read_service_slot::<ReportDiagnosticFn>(
            services,
            byte_size,
            offset_of!(EngineServices, report_diagnostic),
        )
    }?;
    let mesh = if header.capabilities & CAPABILITY_MESH_SERVICES != 0 {
        // SAFETY: The Host advertises both mesh fields.
        // Each read checks the advertised bounds, alignment, and pointer.
        Some(unsafe {
            MeshCallbacks {
                load_mesh: read_service_slot(
                    services,
                    byte_size,
                    offset_of!(EngineServicesV3_0, load_mesh),
                )?,
                release_mesh: read_service_slot(
                    services,
                    byte_size,
                    offset_of!(EngineServicesV3_0, release_mesh),
                )?,
            }
        })
    } else {
        None
    };
    // SAFETY: The validated callbacks and context are lent by the Host. The
    // higher-ranked closure keeps the lifetime local to this invocation.
    let services = unsafe { Services::new(context, report, mesh) };
    Ok(use_services(services))
}

/// # Safety
/// The table covers at least `byte_size` readable bytes. When in bounds and
/// aligned, `offset` identifies an initialized ABI field of type `Option<F>`.
unsafe fn read_service_slot<F: Copy>(
    table: *const EngineServices,
    byte_size: usize,
    offset: usize,
) -> Result<F, ServiceArgumentsError> {
    if offset + size_of::<Option<F>>() > byte_size {
        return Err(ServiceArgumentsError::Incompatible);
    }
    // SAFETY: The field fits in the advertised allocation. Use the original
    // pointer so the appended slots retain its provenance.
    let slot = unsafe { table.cast::<u8>().add(offset) }.cast::<Option<F>>();
    if !slot.is_aligned() {
        return Err(ServiceArgumentsError::Incompatible);
    }
    // SAFETY: The slot is in bounds and aligned with the declared ABI type.
    unsafe { slot.read() }.ok_or(ServiceArgumentsError::Incompatible)
}

fn contain_unwind<T>(
    panic_status: Status,
    operation: impl FnOnce() -> Result<T, Status> + UnwindSafe,
) -> Result<T, Status> {
    match catch_unwind(operation) {
        Ok(result) => result,
        Err(payload) => {
            // Dropping a custom panic payload can itself panic. If that drop
            // fails, keep the second payload and report uncertified cleanup.
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                mem::forget(payload);
                return Err(CLEANUP_INCOMPLETE);
            }
            Err(panic_status)
        }
    }
}
