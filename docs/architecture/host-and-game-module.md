# Host, Runtime, and Game Module

The Launcher and standalone tools use native Rust engine interfaces. The
versioned C ABI governs calls between the Game Module and its consumers.
See [System design](system-design.md) for the workspace and subsystem
boundaries.

## Native application lifecycle

The consuming executable acts as the Launcher. It handles startup inputs
such as command-line arguments, resolves the application root, and chooses
the window title and initial logical size. It passes these values in
`StartupConfig` to `pulsar_host::run` on the main thread.

The Engine Host is a native Rust library. It owns the window, event loop,
and application lifecycle. It uses `winit` for platform events and
`libloading` to open the Game Module. It passes the application root to
the Engine Runtime, coordinates initialization, and drives resize, redraw,
and shutdown. The Host loads the deployed Game Module and the Runtime
mounts the content from the same root. Both work independently of Cargo or
the CLI. See the [application layout](application-layout-and-cli.md#application-layout)
and [VFS initialization](resources-and-vfs.md#virtual-file-system).

The Runtime coordinates resource loading, mesh claims, frame execution,
and shutdown. It owns the active subsystems and keeps their implementation
types private behind native Rust interfaces.

The Host creates and keeps an `Arc<Window>` for platform events and redraws.
It supplies the Runtime with an owned display handle and a shared
window-handle provider through the standard window-handle traits. The
Runtime is released before the Host drops its window reference. Standalone
tools can supply handles from their own windowing code and use the Runtime
directly. The [Renderer](rendering.md#surface-and-device-recovery) owns the
surface and its recovery. The Host handles window occlusion and minimization
before dispatching a redraw.

## Engine logging

The Host, Runtime, and Renderer emit diagnostics through the `log` crate.
The Runtime supplies `pulsar_runtime::logging::EngineLogger`, which writes
the level, target, and message to standard error. During startup, the Host
installs the logger at `Info` before creating the event loop. If the
application has already registered a logger, the Host uses that logger and its
existing filter. Standalone tools can call `EngineLogger::init` before using
the Runtime directly.

## Engine API and module compatibility

The Engine API is the low-level binary interoperability contract in
`pulsar-api`. It defines C-compatible layouts and calling conventions,
versioned function tables, status codes, and an opaque module state token.
The Host and SDK both depend on this crate. The Host adapts ABI services to
native Runtime interfaces and converts the module's frame view for the
Runtime. Only the boundary adapters use the ABI declarations. The
[ABI declarations and contracts](../../pulsar-engine/api/src/lib.rs) specify
the signatures, ownership rules, status values, and operation-specific
postconditions.

The Host supplies the services table for reporting diagnostics with a
severity, target, and message. The module supplies the lifecycle table for
initialization, simulation, view acquisition, render extraction, and
consuming shutdown. The Host can advertise mesh lifetime services and the
module can advertise gameplay catalog discovery.

The Host and module negotiate compatibility for every load. They validate
the required table entries and verify optional capabilities before using
them. Compatible minor revisions may extend a table while preserving the
layouts and semantics of existing types and callbacks. Incompatible revisions
require a new major version and entry point. The current Host and SDK use
ABI 3.0. An upgrade from a previous major requires rebuilding and staging
both the Launcher and the Game Module.

Each side keeps its function table valid for the duration of the module
session, including shutdown. The module borrows the Host services and context
during initialization, simulation, and shutdown. The Host may use the
opaque instance token from successful initialization until shutdown consumes
it. The module owns that state, including the SDK session, registry, and active
gameplay World.

Use explicitly laid-out C records, fixed-width scalars and status codes,
opaque contexts, and pointer-and-length views across the boundary. Keep Rust
trait objects, owned strings, collections, and types without a stable binary
representation inside their originating binary. Document who owns each
input and output, how long each view and handle remains valid, and who releases
it. Borrowed views expire on return unless the operation specifies a
different lifetime. The side that allocates memory releases it. Use status
codes for failure and caller-owned buffers for diagnostic text. Exported
adapters contain unwinding panics on their originating side. Builds that
abort on panic can still terminate the process.

The current Host serializes boundary calls on the main thread and prohibits
reentry. This makes exclusive Runtime access and the lifetime of service
borrows explicit. Each module instance has its own identity so the Host can
reject handles issued to a previous instance. The Host validates a resource
handle's kind, owner, and generation before resolving it. Copying an ABI
handle leaves the lifetime of its resource unchanged.

## Engine SDK

The Engine SDK in `pulsar-sdk` is the public Rust interface for Game Module
development. It works independently of the Host, Runtime, and Renderer
implementations. Its ABI adapter negotiates discovery, owns the private
module session, receives gameplay dispatch timing, and consumes the token at
shutdown. A Game Module declares `pulsar_sdk::export_game_module!()` once in
its `cdylib` crate root to define the ABI entry point in that library. The
SDK lends `Services` only for the active lifecycle call and translates
synchronous diagnostic and mesh results into Rust errors. The prelude
exports `MeshHandle` and `MeshError` for gameplay code.

The SDK supplies the [registry](gameplay-registration.md) and
[World construction, storage, and dispatch](gameplay-world.md). The Game
Module defines the concrete game types. The Host validates and calls the ABI,
and the Runtime owns engine subsystem state.

## Game Module lifecycle

The module defines game entities and their behavior, character logic,
gameplay mechanics and rules, world simulation, quests, dialogue, narrative
systems, interactions, and events. It accesses engine functionality through
the Engine API and requests game content by logical name.

The Host owns the lifecycle of the library and module instance.

1. **Discover and validate.** Resolve the platform's deployed Game Module
   beneath the caller's
   [application root](application-layout-and-cli.md#application-layout).
   Open the library by absolute path and negotiate the ABI before
   initialization. Report missing files, symbols, and incompatible versions
   as startup errors. The Game Module is trusted native code. Opening the
   library can execute its initializers before ABI negotiation.
2. **Initialize.** Once Runtime services are ready, initialize one module
   instance. The module keeps ownership of its state and gives the Host an
   opaque instance token. On certified initialization failure, the module
   drops its partial state and the Host rolls back the instance's Runtime
   acquisitions. Uncertified results follow the retention rule below.
3. **Run frames.** The Host controls scheduling and supplies timing for
   simulation dispatch. A render frame can follow zero or more simulation
   steps. After those steps commit, the Host acquires the game's view and
   collects render instances from the same committed World. It passes both
   to the Runtime and completes or discards the frame before resuming
   simulation. The current Host dispatches one simulation step per eligible
   redraw. Fixed simulation steps and background ticking are separate design
   decisions. See [frame handoff](#frame-handoff).
4. **Shut down.** Stop new frame calls and drain in-flight work. Call
   shutdown once for a live instance while its library and the Runtime are
   available. After a frame failure, call shutdown only if the result
   certifies that the original token remains safe to destroy. Shutdown
   consumes the token once and reports whether the module completed cleanup.
   The Host revokes service access, invalidates the instance's handles, and
   releases its acquisitions once module cleanup is established. The Runtime
   remains responsible for shared cached assets and their other consumers.
5. **Unload.** Close the library once all calls have finished and callers
   have removed every callback, reference, and object that needs module code
   for cleanup. If the Host cannot establish the conditions for unloading,
   it retains the library and state the module can still reach until process
   exit. Uncertified cleanup or token validity also stops dispatch, revokes
   service access, and prohibits further calls into the module. See the
   [operation-specific cleanup rules](../../pulsar-engine/api/src/lib.rs)
   for the status and output combinations that certify cleanup.

This lifecycle must support future hot reload and dynamic integration with
standalone tools such as the Map Editor. A future reload negotiates a fresh
ABI and uses a distinct instance identity. Module replacement, rollback,
and state transfer require a separate design. See
[Map Editor discovery](development-tools.md#map-editor-discovery).

### Module mesh claims

Each successful mesh load gives the module instance a separate claim. The
Host owns the claim records and validates instance identity and liveness
when resolving or releasing a claim. Load and release are initialization
and simulation operations. Release invalidates the module's claim
immediately. On unverified cleanup the Host revokes access and retains the
claims and frame data. See
[native mesh claims](resources-and-vfs.md#mesh-assets-and-runtime-claims) for
the underlying Runtime lifetime and
[World mesh ownership](gameplay-world.md#entity-mesh-ownership) for the SDK
side.

### Frame handoff

View acquisition borrows the live module token and copies the result into
Host-owned storage. The C record carries a projection tag, pose, and
projection parameters. An explicit tag represents an absent view. The
callback has access to committed gameplay state through the SDK and runs
without an Engine service context. The Host converts the record into a native
view for the Runtime and keeps the snapshot for the current render frame.

Render extraction uses a scoped collection interface that resolves module
claims for the frame. Accepted frame data belongs to the Host. The Host
keeps its mesh references valid until the Runtime consumes or skips the
draws, including across rendering retries, or the Host discards the frame.
See [World view selection and extraction](gameplay-world.md#map-gamerules-and-lifecycle)
and the [native draw interface](rendering.md#views-and-scene-draws).

### Gameplay catalog transport

`describe_gameplay` is an optional module-table entry. A consumer validates
the version, table prefix, capability, slot bounds, alignment, and function
pointer before querying. A table with the catalog capability clear has no
discovery operation available. The operation reads the linked registrations
before gameplay initialization or after certified shutdown and uses no
lifecycle token or Host services.

The consumer queries the required size, then fills a caller-owned buffer.
The SDK publishes a full payload after registry validation and serialization
succeed. A successful fill writes exactly the payload size in UTF-8 bytes,
with no NUL terminator, and leaves any extra capacity untouched.
Insufficient capacity leaves the buffer untouched and reports the required
size. Errors can report UTF-8 diagnostics in separate caller-owned storage.
See the [ABI contract](../../pulsar-engine/api/src/lib.rs) for buffer shapes,
output postconditions, and cleanup, and the
[catalog JSON schema](development-tools.md#gameplay-catalog-json-schema)
for the payload.

Consumers follow the main-thread and unload rules above, completing
in-flight calls and discarding the module table and pointers before
unloading. Uncertified cleanup prohibits further module calls, including
catalog calls, and requires retaining the library under the lifecycle
contract. The copied catalog can outlive the module and needs no module code
to release it.

## Decisions requiring human approval

- **Module boundary** — Review the Host and SDK adapters and the SDK types.
  Define any worker-thread, retained callback, or reload contracts when
  their operations are proposed.
- **Startup content API** — Review startup map selection and VFS-backed
  content services as separate Engine API changes.

Follow the [project approval workflow](../../AGENTS.md#obtain-explicit-approval).
