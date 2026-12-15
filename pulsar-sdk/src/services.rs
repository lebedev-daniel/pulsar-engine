use std::ffi::c_void;
use std::fmt;
use std::marker::PhantomData;
use std::ptr::NonNull;

use pulsar_api::{self as abi, ReportDiagnosticFn, Utf8View};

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

/// Exclusive access to Engine Host services for the active lifecycle call.
///
/// The SDK supplies this borrow on the main thread. The borrow expires when
/// the call returns, and service access stays on that thread.
pub struct Services<'call> {
    // NonNull keeps the service view neither Send nor Sync.
    context: NonNull<c_void>,
    report_diagnostic: ReportDiagnosticFn,
    _borrow: PhantomData<&'call mut c_void>,
}

impl<'call> Services<'call> {
    /// # Safety
    /// The Host context must be valid and exclusively lent to this service
    /// value for `'call`. The callback must obey the ABI diagnostic contract
    /// and be callable on this thread for that lifetime.
    pub(crate) unsafe fn new(
        context: NonNull<c_void>,
        report_diagnostic: ReportDiagnosticFn,
    ) -> Self {
        Self {
            context,
            report_diagnostic,
            _borrow: PhantomData,
        }
    }

    pub(crate) fn reborrow(&mut self) -> Services<'_> {
        Services {
            context: self.context,
            report_diagnostic: self.report_diagnostic,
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
        let target_view = utf8_view(target)?;
        let message_view = utf8_view(message)?;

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
}

fn utf8_view(text: &str) -> Result<Utf8View, ServiceError> {
    Ok(Utf8View {
        data: text.as_ptr(),
        len: u32::try_from(text.len()).map_err(|_| ServiceError::TextTooLong)?,
    })
}
