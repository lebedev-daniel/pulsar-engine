//! Versioned C ABI between the Engine Host and a dynamically loaded Game Module.
//!
//! The Host and module are trusted native code in one process. They must use
//! compatible platform C ABIs, including the operating system, architecture,
//! pointer width, and byte order. The library must also satisfy the platform
//! loader's dependency requirements. Package versions are independent of ABI
//! versions. Only the types defined for the ABI cross this boundary.
//!
//! # Negotiation and table access
//!
//! The Host looks up the entry point named by [`GAME_MODULE_ENTRY_SYMBOL`].
//! [`GameModuleEntryFn`] negotiates the highest shared minor version within
//! major 1 and returns a [`GameModuleDescriptor`]. The Host validates the
//! descriptor and lifecycle table before initialization. The module validates
//! [`EngineServices`] for the same version before creating an instance.
//!
//! Each consumer first checks the table pointer for null and header alignment
//! and reads only the fixed [`TableHeader`] through the raw pointer. The header
//! must advertise the negotiated version and enough bytes to cover the required
//! prefix, including its padding. Before reading a slot, verify that its
//! complete field fits within `byte_size` and that the field is aligned. Read
//! the slot as its declared nullable function pointer type. Every required
//! slot must be non-null.
//!
//! Raw-pointer field access allows a consumer to read a table that contains
//! only an older prefix. A Rust reference may cover only a concrete prefix
//! whose full size, alignment, initialized fields, and lifetime are valid.
//! Keep accesses within the provider's table allocation. These checks rely
//! on the provider to supply readable memory, an accurate size, and callbacks
//! with the declared signatures.
//!
//! Minor versions may append optional function table slots. A consumer checks
//! the capability bit, slot bounds, and alignment before reading an optional
//! slot, then checks the slot for null before calling it. All existing
//! prefixes, types, field offsets, values, and callback signatures retain
//! their layout and semantics. Records passed by value, the descriptor, and
//! the table header have fixed layouts within the major version. An
//! incompatible change requires a new major and entry symbol.
//!
//! # Gameplay catalog
//!
//! From ABI 1.1, a module may advertise [`CAPABILITY_DESCRIBE_GAMEPLAY`] and
//! supply [`GameModuleApiV1_1::describe_gameplay`]. The slot returns a copy of
//! linked registration metadata. It uses no lifecycle token or Host services.
//! A consumer may call it before initialization or after certified shutdown
//! while the module is loaded. Consumers serialize boundary calls on the main
//! thread and prohibit reentry. They drain calls and discard the table and
//! function pointers before unload. The copied bytes belong to the consumer
//! and can outlive the module.
//!
//! An uncertified lifecycle result also prohibits catalog calls and retains
//! the library under the lifecycle rules below. A catalog
//! [`CLEANUP_INCOMPLETE`] or a result outside that operation's contract
//! likewise requires the consumer to stop module calls and retain the library
//! and any state the module can still reach.
//!
//! # Lifecycle and ownership
//!
//! Each provider owns its immutable table and keeps it valid for the session
//! through shutdown. The Host owns its services context and output storage.
//! The module borrows the services table and context during each lifecycle
//! call. The module may call the Host's diagnostic callback synchronously
//! during that call. The Host serializes boundary calls on the main thread.
//! Reentry into the module and deferred service calls are prohibited.
//!
//! The module owns its state and gives the Host an opaque token on successful
//! initialization. The Host passes the token back unchanged. The module
//! chooses the state's layout and allocation strategy. Each side releases
//! its own allocations and acquisitions.
//!
//! | Operation | Status | State and cleanup contract |
//! | --- | --- | --- |
//! | Discover | [`OK`] | The descriptor is initialized and no instance exists. The Host may unload after rejection without calling shutdown. |
//! | Discover | [`INVALID_ARGUMENT`], [`INCOMPATIBLE_ABI`], [`PANICKED`] | The output is untouched and discovery leaves no live session state. The Host may unload without calling shutdown. |
//! | Initialize | [`OK`] | The module publishes a live, non-null token. Shutdown is required before unload, even if no frames run. |
//! | Initialize | [`INVALID_ARGUMENT`], [`INCOMPATIBLE_ABI`], [`FAILED`], [`PANICKED`] | Partial module state has been released and the output remains null. The Host rolls back its acquisitions and may unload without calling shutdown. |
//! | Run frame | [`OK`] | The token remains valid for subsequent frames and shutdown. |
//! | Run frame | [`INVALID_ARGUMENT`], [`FAILED`], [`PANICKED`] | The same token remains safe to destroy. The Host stops scheduling frames and must call shutdown once before unloading. |
//! | Shut down | [`OK`], [`FAILED`], [`PANICKED`] | The token is consumed and module cleanup is complete. The Host may unload after completing its own cleanup. |
//! | Any lifecycle operation | [`CLEANUP_INCOMPLETE`] | Cleanup or continued token validity cannot be established. The Host makes no further module calls and retains the library and state. A shutdown call still consumes the token. |
//!
//! A frame failure that permits shutdown certifies that the original token
//! still identifies state the module can destroy exactly once. The module
//! preserves ownership of its state across the frame and accounts for any
//! work or resources that shutdown must release. Gameplay changes already
//! made during the frame may remain.
//!
//! The Host treats unknown statuses, statuses outside the operation's
//! listed results, and contradictory results as cleanup-unverified. For
//! example, this applies if initialization reports success with a null token.
//! The Host stops dispatching, revokes service access, and makes no further
//! calls into the module. It retains the library, session and context backing
//! storage, and any Runtime state, acquisitions, or objects that the module
//! might still reach or that need its code for cleanup. If the Host cannot
//! establish a smaller set, it retains the entire session and its Runtime
//! until process exit.
//!
//! On a certified cleanup path, the Host completes outstanding calls, revokes
//! service access, releases its acquisitions, and discards module pointers
//! and callbacks before unloading. A future reload negotiates a fresh session.
//!
//! # Panic containment
//!
//! Each Rust adapter catches unwinding panics with `std::panic::catch_unwind`
//! inside its own binary. It reports [`PANICKED`] only if it can meet the
//! operation's postconditions. Otherwise, a lifecycle adapter reports
//! [`CLEANUP_INCOMPLETE`]. Foreign exceptions and other nonlocal exits must
//! also stay within their originating binary. Panic-abort builds and panics
//! during unwinding can terminate the process.

#![no_std]

use core::ffi::c_void;

/// Major version selected by the Game Module entry point.
pub const ABI_MAJOR: u32 = 1;
/// Lowest ABI minor version defined by this crate.
pub const ABI_MIN_MINOR: u32 = 0;
/// Highest ABI minor version defined by this crate.
pub const ABI_MAX_MINOR: u32 = 1;
/// NUL-terminated export name for the major-1 [`GameModuleEntryFn`].
pub const GAME_MODULE_ENTRY_SYMBOL: &[u8] = b"pulsar_game_module_v1\0";

/// The module table supplies the optional gameplay catalog slot in ABI 1.1.
pub const CAPABILITY_DESCRIBE_GAMEPLAY: u32 = 1 << 0;

/// Integer result of an ABI call. Each operation defines its permitted values.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status(pub u32);

/// The operation completed successfully.
pub const OK: Status = Status(0);
/// An argument failed validation.
pub const INVALID_ARGUMENT: Status = Status(1);
/// The peer's ABI version or required table prefix is incompatible.
pub const INCOMPATIBLE_ABI: Status = Status(2);
/// The operation failed and met its failure cleanup contract.
pub const FAILED: Status = Status(3);
/// A panic was contained and the operation met its cleanup contract.
pub const PANICKED: Status = Status(4);
/// The operation cannot certify cleanup or continued state validity.
pub const CLEANUP_INCOMPLETE: Status = Status(5);
/// The catalog buffer is too small. The operation reports the required size.
pub const BUFFER_TOO_SMALL: Status = Status(6);

/// Integer severity of a diagnostic sent through [`ReportDiagnosticFn`].
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticLevel(pub u32);

/// Error diagnostic.
pub const DIAGNOSTIC_ERROR: DiagnosticLevel = DiagnosticLevel(1);
/// Warning diagnostic.
pub const DIAGNOSTIC_WARN: DiagnosticLevel = DiagnosticLevel(2);
/// Informational diagnostic.
pub const DIAGNOSTIC_INFO: DiagnosticLevel = DiagnosticLevel(3);
/// Debug diagnostic.
pub const DIAGNOSTIC_DEBUG: DiagnosticLevel = DiagnosticLevel(4);
/// Trace diagnostic.
pub const DIAGNOSTIC_TRACE: DiagnosticLevel = DiagnosticLevel(5);

/// Version negotiated for a Game Module session.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AbiVersion {
    /// Major selected by the entry symbol.
    pub major: u32,
    /// Minor selected within that major.
    pub minor: u32,
}

/// Fixed prefix shared by the Host services and Game Module lifecycle tables.
#[repr(C)]
pub struct TableHeader {
    /// Size of the provider's table in bytes, starting at this header.
    pub byte_size: u32,
    /// ABI version for which this table was supplied.
    pub version: AbiVersion,
    /// Optional entries advertised by the provider. ABI 1.0 uses zero bits.
    pub capabilities: u32,
}

/// Borrowed UTF-8 bytes that expire when the receiving call returns.
///
/// The caller owns the buffer. A zero length permits a null pointer. For a
/// nonzero length, the pointer must cover that many initialized, readable
/// bytes in one allocation and the length must fit within `isize::MAX`.
#[repr(C)]
pub struct Utf8View {
    /// Pointer to the first byte.
    pub data: *const u8,
    /// Number of bytes. No terminating NUL is required or counted.
    pub len: u32,
}

/// Timing sampled by the Host immediately before dispatching a gameplay frame.
///
/// The Host uses the same monotonic clock for all readings in a session. These
/// values describe Host dispatch timing. Simulation step policy belongs above
/// the ABI. If an index or time value becomes unrepresentable, the Host stops
/// dispatching and proceeds to shutdown.
#[repr(C)]
pub struct FrameInfo {
    /// Zero-based index that increases by one per frame call.
    pub frame_index: u64,
    /// Nondecreasing nanoseconds since the successful initialization returned.
    pub elapsed_ns: u64,
    /// Zero for the first frame. For later frames, the current `elapsed_ns`
    /// minus the previous frame call's `elapsed_ns`.
    pub delta_ns: u64,
}

/// Host callback that synchronously accepts a caller-owned diagnostic.
///
/// `context` is the non-null opaque context supplied for the active lifecycle
/// call. The Host validates the level and UTF-8 of both views and returns
/// [`INVALID_ARGUMENT`] for an unknown level, malformed view shape, or invalid
/// UTF-8. [`OK`] means the diagnostic was accepted, including when a filter
/// suppresses it. [`PANICKED`] means a Host panic was contained and the
/// callback's borrows were released. A diagnostic result does not certify
/// any module lifecycle cleanup. The Host may copy the views if it needs
/// their contents after return.
pub type ReportDiagnosticFn = unsafe extern "C" fn(
    context: *mut c_void,
    level: DiagnosticLevel,
    target: Utf8View,
    message: Utf8View,
) -> Status;

/// Host-owned functions callable by the Game Module.
#[repr(C)]
pub struct EngineServices {
    /// Size, version, and capabilities of the Host services table.
    pub header: TableHeader,
    /// Required in ABI 1.0.
    pub report_diagnostic: Option<ReportDiagnosticFn>,
}

/// Creates one module-owned instance after validating the Host services table.
///
/// The Host provides valid, non-null service arguments and an aligned,
/// exclusively writable, null-initialized token slot. The module writes a
/// non-null token only when initialization commits successfully. Failures
/// leave that slot untouched.
pub type InitializeFn = unsafe extern "C" fn(
    services: *const EngineServices,
    context: *mut c_void,
    out_state: *mut *mut c_void,
) -> Status;

/// Runs a frame on the live instance without consuming its token.
///
/// The Host supplies the token from successful initialization and valid
/// service arguments for this call. The module allows shutdown after a frame
/// error only by returning a status that certifies the same token is still
/// safe to destroy.
pub type RunFrameFn = unsafe extern "C" fn(
    services: *const EngineServices,
    context: *mut c_void,
    state: *mut c_void,
    frame: FrameInfo,
) -> Status;

/// Consumes the live token and destroys its state on the module side.
///
/// The Host calls shutdown once after frame dispatch stops and all in-flight
/// work has drained. The Host keeps the Runtime, library, and valid service
/// arguments available for cleanup. The token is consumed regardless of the
/// result, and shutdown cannot be retried.
pub type ShutdownFn = unsafe extern "C" fn(
    services: *const EngineServices,
    context: *mut c_void,
    state: *mut c_void,
) -> Status;

/// The ABI 1.0 prefix of the module-owned function table.
#[repr(C)]
pub struct GameModuleApi {
    /// Size, version, and capabilities of the module lifecycle table.
    pub header: TableHeader,
    /// Required in ABI 1.0.
    pub initialize: Option<InitializeFn>,
    /// Required in ABI 1.0.
    pub run_frame: Option<RunFrameFn>,
    /// Required in ABI 1.0.
    pub shutdown: Option<ShutdownFn>,
}

/// Optional caller-owned diagnostic output for [`DescribeGameplayFn`].
///
/// Null `data`, zero `capacity`, and null `out_size` disable diagnostics.
/// With an aligned, non-null `out_size`, null `data` and zero `capacity`
/// request the diagnostic length only. Otherwise `data` must be non-null
/// and `capacity` positive. The size slot reports the full diagnostic
/// length. The operation copies a diagnostic only when it fits in full.
#[repr(C)]
pub struct CatalogDiagnosticBuffer {
    /// Storage for UTF-8 bytes with no terminating NUL.
    pub data: *mut u8,
    /// Byte capacity of `data`.
    pub capacity: u32,
    /// Output byte length, excluding any terminator.
    pub out_size: *mut u32,
}

/// Queries or copies a UTF-8 JSON catalog with an independent schema version.
///
/// Pass null `buffer` and zero `capacity` for a size query. For a fill,
/// supply a non-null `buffer` and positive `capacity`. `out_size` must be
/// non-null and aligned. Capacities and reported lengths cannot exceed the
/// smaller of `u32::MAX` and `isize::MAX`. Lengths count exact UTF-8 bytes
/// and exclude a terminating NUL.
///
/// | Result | Catalog output | Enabled diagnostic output |
/// | --- | --- | --- |
/// | [`OK`] | Writes the exact size. A fill writes that many bytes and leaves any remaining capacity untouched. | Writes size zero and leaves bytes untouched. |
/// | [`BUFFER_TOO_SMALL`] | Writes the required size and leaves bytes untouched. | Writes size zero and leaves bytes untouched. |
/// | [`INVALID_ARGUMENT`] | Leaves size and bytes untouched. | Leaves size and bytes untouched. |
/// | [`FAILED`], [`PANICKED`], [`CLEANUP_INCOMPLETE`] | Leaves size and bytes untouched. | Writes the full diagnostic size and copies the diagnostic only if it fits. |
///
/// [`FAILED`] covers registry validation, serialization, or an unrepresentable
/// catalog length. A size query and fill for the same linked registrations
/// return the same length. The consumer may retry with a larger diagnostic
/// buffer after a certified failure. An absent capability has no callable
/// slot.
///
/// # Safety
///
/// Every enabled size slot must be exclusively writable for one `u32`.
/// Each nonempty buffer must be exclusively writable for the advertised
/// capacity in one allocation. All output ranges must be disjoint and live
/// for the call. The module retains none of the pointers and does not read
/// from the output storage. The consumer validates the slot and keeps the
/// module loaded until the call returns.
pub type DescribeGameplayFn = unsafe extern "C" fn(
    buffer: *mut u8,
    capacity: u32,
    out_size: *mut u32,
    diagnostic: CatalogDiagnosticBuffer,
) -> Status;

/// Module table extension for the optional ABI 1.1 gameplay catalog.
#[repr(C)]
pub struct GameModuleApiV1_1 {
    /// The complete ABI 1.0 layout. Its header describes the provided table.
    pub v1_0: GameModuleApi,
    /// Optional slot guarded by [`CAPABILITY_DESCRIBE_GAMEPLAY`].
    pub describe_gameplay: Option<DescribeGameplayFn>,
}

/// Host-owned output written by successful module discovery.
#[repr(C)]
pub struct GameModuleDescriptor {
    /// Agreed version, which the lifecycle table header must match.
    pub version: AbiVersion,
    /// Non-null pointer to the module's immutable lifecycle table.
    pub lifecycle: *const GameModuleApi,
}

/// Signature of the module export named `pulsar_game_module_v1`.
///
/// The Host supplies an inclusive minor version range and the byte capacity
/// of an aligned, exclusively writable descriptor buffer. An inverted range,
/// null or misaligned output pointer, or insufficient capacity yields
/// [`INVALID_ARGUMENT`]. The module ignores extra capacity. Disjoint minor
/// ranges yield [`INCOMPATIBLE_ABI`].
///
/// On [`OK`], the module writes one descriptor holding the highest shared
/// minor and its lifecycle table. Every failure leaves the output untouched.
/// Discovery creates no instance state and calls no Host services.
pub type GameModuleEntryFn = unsafe extern "C" fn(
    min_minor: u32,
    max_minor: u32,
    out_descriptor: *mut GameModuleDescriptor,
    out_descriptor_size: u32,
) -> Status;
