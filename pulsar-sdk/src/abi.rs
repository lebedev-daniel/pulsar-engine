use std::ffi::c_void;
use std::mem::{self, offset_of, size_of};
use std::panic::{AssertUnwindSafe, UnwindSafe, catch_unwind};
use std::ptr::NonNull;

use pulsar_api::{
    ABI_MAJOR, AbiVersion, CLEANUP_INCOMPLETE, EngineServices, FAILED, FrameInfo, GameModuleApi,
    GameModuleDescriptor, INCOMPATIBLE_ABI, INVALID_ARGUMENT, OK, PANICKED, ReportDiagnosticFn,
    Status, TableHeader,
};

use crate::services::Services;
use crate::session::ModuleSession;

const VERSION: AbiVersion = AbiVersion {
    major: ABI_MAJOR,
    minor: 0,
};

static LIFECYCLE: GameModuleApi = GameModuleApi {
    header: TableHeader {
        byte_size: size_of::<GameModuleApi>() as u32,
        version: VERSION,
        capabilities: 0,
    },
    initialize: Some(initialize),
    run_frame: Some(run_frame),
    shutdown: Some(shutdown),
};

/// Negotiates and writes the descriptor for a Game Module ABI major 1 export.
///
/// # Safety
/// If the output pointer is non-null and aligned and its advertised capacity
/// covers the descriptor, it must point to an exclusively writable buffer with
/// that capacity.
pub unsafe fn discover_v1(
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
        if !(min_minor..=max_minor).contains(&VERSION.minor) {
            return Err(INCOMPATIBLE_ABI);
        }

        Ok(GameModuleDescriptor {
            version: VERSION,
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
/// The Host supplies service arguments under the ABI contract and an aligned,
/// exclusively writable, null-initialized token slot.
unsafe extern "C" fn initialize(
    services: *const EngineServices,
    context: *mut c_void,
    out_state: *mut *mut c_void,
) -> Status {
    // The candidate owns only Rust values with infallible destruction. Until
    // publication, a failure leaves the output untouched and no live session.
    let candidate = contain_unwind(PANICKED, || {
        if out_state.is_null() || !out_state.is_aligned() {
            return Err(INVALID_ARGUMENT);
        }
        // SAFETY: The aligned slot contains an initialized pointer according to
        // the Host's contract, and the Host grants access for this call.
        if !unsafe { out_state.read() }.is_null() {
            return Err(INVALID_ARGUMENT);
        }

        // SAFETY: The Host lends the table and context for this call. The
        // scoped service validation precedes creation of any instance state.
        let session = unsafe {
            with_services(services, context, |mut services| {
                ModuleSession::new(&mut services)
            })
        };
        let session = session.map_err(|error| match error {
            ServiceArgumentsError::Invalid => INVALID_ARGUMENT,
            ServiceArgumentsError::Incompatible => INCOMPATIBLE_ABI,
        })?;
        session.map(Box::new).map_err(|()| FAILED)
    });

    match candidate {
        Ok(session) => {
            // SAFETY: The Host's checked slot is still exclusively writable.
            // The token carries the module's allocation until consuming shutdown.
            unsafe { out_state.write(Box::into_raw(session).cast()) };
            OK
        }
        Err(status) => status,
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
                .map_err(|_| INVALID_ARGUMENT)
        }),
    );
    if session.cleanup_uncertain() {
        return CLEANUP_INCOMPLETE;
    }
    result.err().unwrap_or(OK)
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
        drop(session);
        validation.map_err(|_| FAILED)
    })
    .err()
    .unwrap_or(OK)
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
    let slot_offset = offset_of!(EngineServices, report_diagnostic);
    let slot_end = slot_offset + size_of::<Option<ReportDiagnosticFn>>();
    if header.version != VERSION || byte_size < size_of::<EngineServices>() || byte_size < slot_end
    {
        return Err(ServiceArgumentsError::Incompatible);
    }

    // SAFETY: The advertised allocation covers the full required prefix and
    // callback field. The pointer retains the original table's provenance.
    let slot =
        unsafe { services.cast::<u8>().add(slot_offset) }.cast::<Option<ReportDiagnosticFn>>();
    if !slot.is_aligned() {
        return Err(ServiceArgumentsError::Incompatible);
    }

    // SAFETY: The validated slot is in bounds and aligned. The Host provides
    // the slot with the ABI's nullable function pointer type.
    let report = unsafe { slot.read() }.ok_or(ServiceArgumentsError::Incompatible)?;
    // SAFETY: The validated callback and context are lent by the Host. The
    // higher-ranked closure keeps the lifetime local to this invocation.
    let services = unsafe { Services::new(context, report) };
    Ok(use_services(services))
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
