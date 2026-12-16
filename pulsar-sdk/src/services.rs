use std::ffi::c_void;
use std::fmt;
use std::marker::PhantomData;
use std::ptr::NonNull;

use glam::{Mat4, Quat, Vec4};
use pulsar_api::{self as abi, ReportDiagnosticFn, Utf8View};

use crate::Transform;

/// Severity of a diagnostic reported to the Engine Host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticLevel {
    /// An error.
    Error,
    /// A warning.
    Warn,
    /// General information.
    Info,
    /// Debug information.
    Debug,
    /// Detailed tracing information.
    Trace,
}

impl DiagnosticLevel {
    fn into_abi(self) -> abi::DiagnosticLevel {
        match self {
            Self::Error => abi::DIAGNOSTIC_ERROR,
            Self::Warn => abi::DIAGNOSTIC_WARN,
            Self::Info => abi::DIAGNOSTIC_INFO,
            Self::Debug => abi::DIAGNOSTIC_DEBUG,
            Self::Trace => abi::DIAGNOSTIC_TRACE,
        }
    }
}

/// A diagnostic reporting failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceError {
    /// The UTF-8 target or message exceeds the ABI byte-length limit.
    TextTooLong,
    /// The Host rejected a diagnostic argument.
    InvalidArgument,
    /// The Host contained a panic in its diagnostic callback.
    HostPanicked,
    /// The diagnostic callback returned an unexpected status code.
    UnexpectedStatus(u32),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TextTooLong => formatter.write_str("diagnostic target or message is too long"),
            Self::InvalidArgument => formatter.write_str("the Host rejected a diagnostic argument"),
            Self::HostPanicked => formatter.write_str("the Host diagnostic callback panicked"),
            Self::UnexpectedStatus(status) => {
                write!(
                    formatter,
                    "the Host returned unexpected diagnostic status {status}"
                )
            }
        }
    }
}

impl std::error::Error for ServiceError {}

/// A claim on a mesh held by this Game Module instance.
///
/// Copies identify the same claim. Releasing it invalidates all copies.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MeshHandle(abi::MeshHandle);

impl fmt::Debug for MeshHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MeshHandle")
            .field("owner", &self.0.owner)
            .field("slot", &self.0.slot)
            .field("generation", &self.0.generation)
            .finish()
    }
}

/// Failure to load, release, or draw a mesh through the Engine Host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MeshError {
    /// The Host did not supply mesh services for the negotiated ABI.
    Unavailable,
    /// The logical asset path exceeds the ABI byte-length limit.
    PathTooLong,
    /// The transform cannot be converted to a finite model matrix.
    InvalidTransform,
    /// The Host rejected an argument or the operation for this lifecycle call.
    InvalidArgument,
    /// The Host could not complete the operation.
    HostFailed,
    /// The Host contained a panic in a mesh callback.
    HostPanicked,
    /// The Host reported a successful load with an invalid handle record.
    InvalidHostHandle,
    /// The Host returned a status outside the mesh callback contract.
    UnexpectedStatus(u32),
}

impl fmt::Display for MeshError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("the Host did not provide mesh services"),
            Self::PathTooLong => formatter.write_str("mesh path is too long"),
            Self::InvalidTransform => formatter.write_str("invalid mesh model transform"),
            Self::InvalidArgument => formatter.write_str("the Host rejected the mesh request"),
            Self::HostFailed => formatter.write_str("the Host could not complete the mesh request"),
            Self::HostPanicked => formatter.write_str("the Host mesh callback panicked"),
            Self::InvalidHostHandle => {
                formatter.write_str("the Host returned an invalid mesh handle")
            }
            Self::UnexpectedStatus(status) => {
                write!(
                    formatter,
                    "the Host returned unexpected mesh status {status}"
                )
            }
        }
    }
}

impl std::error::Error for MeshError {}

#[derive(Clone, Copy)]
pub(crate) struct MeshCallbacks {
    pub(crate) load_mesh: abi::LoadMeshFn,
    pub(crate) release_mesh: abi::ReleaseMeshFn,
    pub(crate) submit_draw: abi::SubmitDrawFn,
}

/// Exclusive access to Engine Host services for the active lifecycle call.
///
/// The SDK supplies this borrow on the main thread. The borrow expires when
/// the call returns, and service access stays on that thread.
pub struct Services<'call> {
    // NonNull keeps the service view neither Send nor Sync.
    context: NonNull<c_void>,
    report_diagnostic: ReportDiagnosticFn,
    mesh: Option<MeshCallbacks>,
    _borrow: PhantomData<&'call mut c_void>,
}

impl<'call> Services<'call> {
    /// # Safety
    /// The Host context must be valid and exclusively lent to this service
    /// value for `'call`. The callbacks must obey their ABI contracts and
    /// be callable on this thread for that lifetime.
    pub(crate) unsafe fn new(
        context: NonNull<c_void>,
        report_diagnostic: ReportDiagnosticFn,
        mesh: Option<MeshCallbacks>,
    ) -> Self {
        Self {
            context,
            report_diagnostic,
            mesh,
            _borrow: PhantomData,
        }
    }

    pub(crate) fn reborrow(&mut self) -> Services<'_> {
        Services {
            context: self.context,
            report_diagnostic: self.report_diagnostic,
            mesh: self.mesh,
            _borrow: PhantomData,
        }
    }

    /// Reports a diagnostic under `target`, such as the caller's `module_path!()`.
    ///
    /// The UTF-8 target and message are borrowed for the synchronous callback.
    /// A diagnostic suppressed by the Host's filter still counts as accepted.
    pub fn report(
        &mut self,
        level: DiagnosticLevel,
        target: &str,
        message: &str,
    ) -> Result<(), ServiceError> {
        let target_view = utf8_view(target).ok_or(ServiceError::TextTooLong)?;
        let message_view = utf8_view(message).ok_or(ServiceError::TextTooLong)?;

        // SAFETY: The Host lent the context and callback for this lifecycle
        // call. Both views borrow valid UTF-8 for the duration of the callback.
        let status = unsafe {
            (self.report_diagnostic)(
                self.context.as_ptr(),
                level.into_abi(),
                target_view,
                message_view,
            )
        };
        match status {
            abi::OK => Ok(()),
            abi::INVALID_ARGUMENT => Err(ServiceError::InvalidArgument),
            abi::PANICKED => Err(ServiceError::HostPanicked),
            abi::Status(code) => Err(ServiceError::UnexpectedStatus(code)),
        }
    }

    /// Acquires a mesh claim by logical asset path during initialization or a frame.
    ///
    /// Each successful load acquires a claim, including repeated loads of the
    /// same path. Release it explicitly when finished or leave it for the Host
    /// to release during certified instance cleanup.
    pub fn load_mesh(&mut self, path: &str) -> Result<MeshHandle, MeshError> {
        let mesh = self.mesh.ok_or(MeshError::Unavailable)?;
        let path = utf8_view(path).ok_or(MeshError::PathTooLong)?;
        let mut handle = abi::MeshHandle::INVALID;
        // SAFETY: The Host lent the context and callback for this lifecycle
        // call. The path is readable and the output is disjoint and writable.
        let status = unsafe { (mesh.load_mesh)(self.context.as_ptr(), path, &mut handle) };
        mesh_result(status)?;
        if handle.kind != abi::MESH_HANDLE_KIND || handle.owner == 0 || handle.generation == 0 {
            return Err(MeshError::InvalidHostHandle);
        }
        Ok(MeshHandle(handle))
    }

    /// Releases a mesh claim during initialization or a frame.
    ///
    /// Success invalidates all copies of the handle. Draws already accepted
    /// for the current frame stay valid through rendering.
    pub fn release_mesh(&mut self, handle: MeshHandle) -> Result<(), MeshError> {
        let mesh = self.mesh.ok_or(MeshError::Unavailable)?;
        // SAFETY: The Host lent the context and callback for this lifecycle
        // call. The Host validates the returned handle before resolving it.
        mesh_result(unsafe { (mesh.release_mesh)(self.context.as_ptr(), handle.0) })
    }

    /// Submits one draw with the supplied model transform during a frame.
    ///
    /// The SDK normalizes the quaternion and sends a finite column-major
    /// matrix to the Host. The Host copies the draw for the current frame.
    pub fn draw_mesh(&mut self, handle: MeshHandle, transform: Transform) -> Result<(), MeshError> {
        let mesh = self.mesh.ok_or(MeshError::Unavailable)?;
        let rotation = Vec4::from(transform.rotation)
            .try_normalize()
            .filter(|rotation| rotation.is_normalized())
            .ok_or(MeshError::InvalidTransform)?;
        let model = Mat4::from_scale_rotation_translation(
            transform.scale,
            Quat::from_vec4(rotation),
            transform.translation,
        );
        if !model.is_finite() {
            return Err(MeshError::InvalidTransform);
        }
        let draw = abi::MeshDraw {
            mesh: handle.0,
            model: model.to_cols_array(),
        };
        // SAFETY: The Host lent the context and callback for this lifecycle
        // call. The draw is passed by value and contains a finite matrix.
        mesh_result(unsafe { (mesh.submit_draw)(self.context.as_ptr(), draw) })
    }
}

fn utf8_view(text: &str) -> Option<Utf8View> {
    Some(Utf8View {
        data: text.as_ptr(),
        len: u32::try_from(text.len()).ok()?,
    })
}

fn mesh_result(status: abi::Status) -> Result<(), MeshError> {
    match status {
        abi::OK => Ok(()),
        abi::INVALID_ARGUMENT => Err(MeshError::InvalidArgument),
        abi::FAILED => Err(MeshError::HostFailed),
        abi::PANICKED => Err(MeshError::HostPanicked),
        abi::Status(code) => Err(MeshError::UnexpectedStatus(code)),
    }
}
