# Pulsar Engine system design

This document records the current engine structure and the intended
architecture for later subsystems.

## Design principles

Pulsar Engine serves the Pulsar RPG. Base new capabilities on concrete game
and content creation needs. Keep ownership explicit, give each subsystem a
clear responsibility, and keep implementation details local to that subsystem.
The [Rust coding standards](../code-standards/rust.md) describe how these
principles apply to resource lifetimes and access.

The game lives in a separate repository that consumes the engine as a
dependency.

## Host, Runtime, and Game Module

### Current application lifecycle

The consuming executable acts as the Launcher. It configures startup and
calls the Engine Host through its native Rust API. The Host runs the
application, coordinates the Engine Runtime, and loads the Game Module.

```text
Launcher ──► Engine Host ──► Engine Runtime
                         └─► Game Module (bin/game.dll or bin/game.so)
```

Games use a dynamically loaded Game Module to implement their rules. Game
code uses the Rust SDK and reaches Runtime services exclusively through the
Engine API. The Host provides the adapter from the Engine API to the native
Runtime interfaces.

```text
Game Module ──► Engine SDK ──► Engine API ──► Host adapter
                                               └── Engine Runtime
                                                     ├── Rendering
                                                     ├── Physics
                                                     ├── Audio
                                                     ├── Input
                                                     └── Resource management
                                                           └── Virtual File System (VFS)
                                                                 ├── Loose assets
                                                                 └── Asset packages
```

### Engine Host

The Host is a native Rust library. The consuming executable handles startup
inputs such as command-line arguments, resolves the application root, and
chooses the window title and initial logical size. It passes these values in
`StartupConfig` to `pulsar_host::run` on the main thread. The Host owns the
window, event loop, and application lifecycle. It passes the application root
to the Runtime, coordinates Runtime initialization, and drives resize, redraw,
and shutdown. The Runtime resolves and mounts `content/` beneath the supplied
root. The Host loads the Game Module from `bin/` beneath the same root. The
Host and Runtime work from that root independently of Cargo or the CLI.

### Engine Runtime

The Runtime owns the infrastructure shared by the game and development tools.
It has no dependency on concrete game entities, gameplay rules, narrative
systems, or specific content. Each subsystem owns its implementation state and
exposes only the operations and results its consumers need.

| Subsystem | Owns | Interface responsibilities |
| --- | --- | --- |
| Rendering | Graphics device state and rendering resources | Accept scene draw data and render frames. |
| Physics | Simulation state, physical objects, and collision data | Accept physical interactions and report simulation results. |
| Audio | Playback state and audio backend resources | Control playback and report its state. |
| Input | Input state derived from platform events | Expose input changes and current state to the game. |
| Resource management | Loaded asset lifetimes and the VFS | Resolve logical asset requests, load resources, and provide handles. |

Subsystems exchange data through their interfaces. For example, audio can
request a sound asset through resource management without knowing its physical
location. The Game Module decides which in-game event should play that sound.

### Engine logging

The Host, Runtime, and Renderer emit diagnostics through the `log` crate.
The Runtime supplies `pulsar_runtime::logging::EngineLogger`, which writes
the level, target, and message to standard error. During startup, the Host
installs the logger at `Info` before creating the event loop. If the
application has already registered a logger, the Host uses that logger and its
existing filter. Standalone tools can call `EngineLogger::init` before using
the Runtime directly.

### Current Cargo workspace

| Package | Directory | Responsibility |
| --- | --- | --- |
| `pulsar-api` | `pulsar-engine/api` | Defines the versioned C ABI and owns native view values shared by the SDK and Renderer. |
| `pulsar-host` | `pulsar-engine/host` | Owns the window and event loop, manages the Runtime and Game Module lifecycle, and adapts ABI services and view acquisition to the Runtime. |
| `pulsar-runtime` | `pulsar-engine/runtime` | Owns active subsystems and coordinates initialization, resource loading, mesh claims, frame execution, and shutdown. |
| `pulsar-renderer` | `pulsar-engine/renderer` | Owns graphics device and surface state, mesh data, and GPU geometry. Accepts mesh draws and records, submits, and presents frames. |
| `pulsar-sdk` | `pulsar-sdk/` | Provides the Game Module side of ABI 2.0, including session ownership and gameplay dispatch. |
| `pulsar-cli` | `pulsar-cli/` | Builds, stages, and launches applications as a Cargo subcommand. |
| `triangle-example` | `examples/triangle` | Contains the Launcher and a Game Module that draws a rotating mesh from a GameRules-selected view. |

The root workspace shares package metadata, dependency versions, a lockfile,
and the `target/` directory. Engine library dependencies flow from
`pulsar-host` through `pulsar-runtime` to `pulsar-renderer`. The Host uses
`winit` for the event loop and `libloading` to open the Game Module. Both the
Host and SDK depend on `pulsar-api` for the ABI contract. The SDK and
Renderer also consume its optional native view types, which depend only on
`glam`. Rendering uses `wgpu` and `raw-window-handle` and takes `glam` model
matrices in its native Rust interface. It uses `pollster` to wait for adapter
and device requests during native initialization.

The `triangle-example` package is the default workspace member and the sole
Pulsar application in the workspace. Its Cargo package metadata points to
the shared `content/` directory at the repository root. The CLI stages that
content with the Launcher and Game Module. The Launcher passes its own
executable directory to the Host as the application root. The Game Module
links the SDK and exports the ABI entry point from a separate `game` `cdylib`
target. The module starts with an empty World and default GameRules. The
rules create a `Player` and `Spinner` on the first step. The Spinner logs the
mesh load and submits its rotated World transform on each subsequent step.
GameRules selects the view from the Player's camera. See the
[build and staging instructions](../../README.md#getting-started).

The Host creates and keeps an `Arc<Window>` for platform events and redraws.
It supplies the Runtime with an owned display handle and a shared
window-handle provider through the standard window-handle traits. Rendering
passes an owned reference to safe surface creation and keeps a provider
available to recreate a lost surface after releasing the old one. The
Runtime is released before the Host drops its window reference. Standalone
tools can supply handles from their own windowing code and use the Runtime
directly.

Workspace crates communicate through native Rust interfaces. The
C-compatible ABI is reserved for the dynamic Game Module boundary.

### Planned Cargo workspace

| Component | Planned package | Planned directory |
| --- | --- | --- |
| SDK derives | `pulsar-sdk-macros` | `pulsar-sdk/macros/` |
| Map Editor | `pulsar-map-editor` | `pulsar-map-editor` |
| Material Editor | `pulsar-material-editor` | `pulsar-material-editor` |

These packages will join the single workspace defined by the root
`Cargo.toml`. All members share workspace dependency declarations,
`Cargo.lock`, and the target directory. `examples/`, `content/`, and
`docs/` stay at the repository root. The SDK is a standalone product at
the repository root, with its procedural macro package nested under
`pulsar-sdk/macros/`. Add each new directory and package when its component
is implemented. The CLI and editors are standalone applications at the
repository root.

In the planned workspace, the Launcher links `pulsar-host`, which depends on
`pulsar-api` and `pulsar-runtime`. The Runtime depends on `pulsar-renderer`.
The Game Module links `pulsar-sdk`, which uses the ABI contract from
`pulsar-api` in `pulsar-engine/api`. The API crate has no Runtime or
third-party subsystem dependencies. The SDK works independently of the
Host, Runtime, and Renderer implementations. `pulsar-sdk` re-exports its
gameplay-facing derives from `pulsar-sdk-macros`. The macro crate generates
paths into the SDK without depending on it. The CLI invokes Cargo as a
separate process and interacts with the application through its staged files
and Launcher.
Standalone editors can consume engine libraries through native Rust
interfaces and communicate with the Game Module through `pulsar-api`.

### Engine API and module compatibility

The Engine API is the low-level binary interoperability contract in
`pulsar-api`. ABI 2.0 defines C-compatible layouts and calling conventions,
versioned function tables, status codes, and an opaque module state token.
The Host supplies the services table for reporting diagnostics with a severity,
target, and message. The module supplies the lifecycle table for initialization,
frame execution, view acquisition, and consuming shutdown. The module can
advertise gameplay catalog discovery and the Host can advertise mesh services.
Runtime subsystems expose native Rust
interfaces to the Host and keep their implementation types private. The
ABI declarations are internal to the boundary adapters. The
[ABI declarations and contracts](../../pulsar-engine/api/src/lib.rs) specify
the signatures, ownership rules, and status values.

The Host and module negotiate compatibility for every load. For major 2,
the Host calls `pulsar_game_module_v2` and passes its supported minor
version range and the size of a caller-owned descriptor buffer. The module
selects the highest mutually supported minor version within that major and
reports the agreed version and its lifecycle table. The Host validates the
version, table size, and required entries. The module performs the same
checks on the Host services table before initializing game state.
Compatible minor revisions may append function table entries while preserving
the layouts and semantics of existing types, including records passed by
value, and existing callback signatures. A consumer reads and validates the
fixed table header before accessing the available prefix through raw pointers.
It checks the advertised capability, slot bounds, alignment, and pointer
before calling an optional entry. Incompatible revisions require a new major
version and entry point. The current Host and SDK use ABI 2.0. Updating from
major 1 requires rebuilding and staging both the Launcher and the Game Module.

ABI 2.0 groups `load_mesh`, `release_mesh`, and `submit_draw` under one
Host capability. The Host advertises the capability and supplies the full
services extension. The SDK validates all three mesh slots when the capability
is present. Without the capability, mesh calls return `MeshError::Unavailable`.

The mesh contract allows loading and releasing during initialization and
frame execution, and draw submission during frame execution. Each
successful load produces a separate claim for its instance. The handle
carries a kind, instance identity, slot, and generation. The Host
validates those fields on release and submission. A draw carries a handle
and a finite column-major mesh-local-to-world model matrix by value. The
Host clears its draw buffer before each frame call, copies accepted draws in
submission order, and passes the buffer to the Runtime after a
successful frame call. Release invalidates the module's handle immediately.
The Host defers the Runtime release until initialization succeeds, the
Runtime finishes the frame, or certified cleanup discards the frame data.
On unverified cleanup the Host revokes service access and retains its claims
and draw data.

View acquisition borrows the live module token and copies the result into
Host-owned storage. The C record carries a projection tag, pose, and
projection parameters. An explicit tag represents an absent view. The
callback has access to committed gameplay state through the SDK and runs
without an Engine service context. The Host converts the record into a native
view for the Runtime and keeps the snapshot for the current render frame.

Each side keeps its function table valid for the duration of the module
session, including shutdown. The module borrows the Host services and context
during initialization, frame execution, and shutdown. The Host may use the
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

The Host validates handle kind, owner, and generation before resolving a
resource. A copied handle does not keep a resource alive. Each module
instance has its own identity so the Host can reject handles issued to a
previous instance. Initially, the Host serializes boundary calls on the main
thread and prohibits reentry. This makes exclusive Runtime access and the
lifetime of service borrows explicit.

### Engine SDK

The Engine SDK in `pulsar-sdk` is the public Rust interface for Game Module
development. Its ABI major 2 adapter negotiates discovery, owns the private
module session, receives Host frame timing, and consumes the token at
shutdown. A Game Module declares `pulsar_sdk::export_game_module!()` once
in its `cdylib` crate root. The declaration defines the ABI export in that
library. The SDK lends `Services` only for the active lifecycle call and
translates synchronous diagnostic and mesh results into Rust errors. The
prelude exports `MeshHandle` and `MeshError` for gameplay code. Catalog
discovery reads the linked registrations before initialization or after
certified shutdown.

`Camera` is an SDK value that gameplay objects can own through composition.
It combines a local offset and rotation with an owner's world translation
and rotation, and carries its projection into the resulting `RenderView`.
Owner scale has no effect on the view. Invalid rotations produce an invalid
view for the Renderer to diagnose. GameRules selects the game's view, which
it can obtain from a camera or construct directly.

The SDK provides the module-side registry, World construction, entity
storage, and lifecycle dispatch for entities and default GameRules. The
Game Module defines the concrete game types. The Host validates and calls
the ABI, and the Runtime owns engine subsystem state. The standalone Map
Editor is planned.
See [Gameplay World](#gameplay-world) and
[Map Editor discovery](#map-editor-discovery).

### Game Module

The module defines game entities and their behavior, character logic,
gameplay mechanics and rules, world simulation, quests, dialogue, narrative
systems, interactions, and events. It accesses engine functionality through
the Engine API and requests game content by logical name.

The Host owns the lifecycle of the library and module instance.

1. **Discover and validate.** Resolve `bin/game.dll` on Windows or
   `bin/game.so` on Linux beneath the caller's application root. Open the
   library by absolute path and negotiate the ABI before initialization.
   Report missing files, symbols, and incompatible versions as startup
   errors. The Game Module is trusted native code. Opening the library can
   execute its initializers before ABI negotiation.
2. **Initialize.** Once Runtime services are ready, initialize one module
   instance. The module keeps ownership of its state and gives the Host an
   opaque instance token. On failure, the module drops its partial state
   and the Host rolls back the instance's Runtime acquisitions.
3. **Run frames.** The Host processes platform events and calls the module
   once per scheduled gameplay frame with a frame index, monotonic elapsed
   time since initialization, and time since the previous frame call. The
   first frame's delta is zero. After simulation work, the Host pulls the
   game's view once and drives Runtime rendering when presentation is
   available. The current Host schedules a gameplay frame
   for each redraw of a visible, nonzero-sized window and requests another
   redraw after the frame. The Host controls scheduling and the module decides
   what happens in the game. Fixed simulation steps and background ticking
   are separate design decisions.
4. **Shut down.** Stop new frame calls and drain in-flight work. Call
   shutdown once for a live instance while its library and the Runtime are
   available. After a frame failure, call shutdown only if the result
   certifies that the instance is safe to destroy. Shutdown consumes the
   token and reports whether the module completed cleanup. The Host revokes
   service access, invalidates the instance's handles, and releases its
   acquisitions once module cleanup is established. When releasing a module's
   claim on a shared asset, the Runtime remains responsible for the cached
   value and its other consumers.
5. **Unload.** Close the library once all calls have finished and callers
   have removed every callback, reference, and object that needs module code
   for cleanup. If the Host cannot establish that these conditions hold,
   keep the library and state it can still reach alive until process exit.

This lifecycle must support future hot reload and dynamic integration with
standalone tools such as the Map Editor. A future reload negotiates a fresh
ABI and uses a distinct instance identity. Module replacement, rollback,
and state transfer require a separate design. The metadata discovery model
is described under [Map Editor discovery](#map-editor-discovery).

## Pulsar CLI and application layout

### Application layout

Development and deployment use the same tree. Each platform has one
Launcher and one deployed Game Module.

```text
application/
    launcher[.exe]
    bin/
        game.dll or game.so
    content/
```

The staged filenames are part of the application layout. For example, Cargo
currently builds the triangle example's `game` target as `libgame.so` on
Linux. The CLI copies a Linux Game Module artifact to `bin/game.so` and a
Windows module artifact to `bin/game.dll`. The standard Launcher derives
the application root from its own executable directory and passes it to the
native Host API. Applications using the native Host API can prepare the tree
independently and supply their own resolved root. CLI use is optional.

### Standard developer workflow

The `pulsar-cli` package provides a `cargo-pulsar` executable. Cargo
invokes it as `cargo pulsar`. The standard project declares a `launcher`
binary target and a `game` `cdylib` target in one application package, with
loose assets in `content/` beside its manifest. This workflow requires only
ordinary Cargo target declarations, with no custom build scripts, mandatory
environment variables, project-specific Cargo configuration, or manual
artifact copying.
[Cargo external subcommands](https://doc.rust-lang.org/cargo/reference/external-tools.html#custom-subcommands)

| Command | Behavior |
| --- | --- |
| `cargo pulsar run` | Build and stage the development application, run its Launcher, and propagate the exit status. |
| `cargo pulsar run --release` | Use Cargo's release profile for the development run. |
| `cargo pulsar build` | Build and stage the development application and print its application root. |
| `cargo pulsar build --release` | Build with Cargo's release profile, stage a deployment tree, and print its application root. |

Arguments after `run --` go directly to the Launcher. The Launcher runs
from the staged application root with the calling environment and terminal
streams. Use `--profile` for a named Cargo profile and Cargo's feature and
lockfile options to control the build.

### Application discovery

The CLI starts with the nearest Cargo manifest or an explicit
`--manifest-path`. It reads versioned Cargo metadata and selects the package
owning the manifest or the sole eligible package at a virtual workspace
root. Use `--package <NAME>` to choose a workspace member. At a virtual root
with several candidates, the CLI reports their package names.

The Launcher package declares a normal `pulsar-host` dependency. The Game
Module package declares a normal `pulsar-sdk` dependency. Projects with
nonstandard names, shared content, or separate packages can use the
Launcher package's Cargo metadata.

```toml
[package.metadata.pulsar]
launcher = "orbit-desktop"
game-package = "orbit-game-module"
content = "../shared-content"
```

Each key is optional. `launcher` names a binary target and defaults to
`launcher`. `game-package` names a member of the same workspace and defaults
to the Launcher package. With a Pulsar metadata table, the library in the
selected Game Module package must be a `cdylib`. The conventional layout
uses the name `game`. The two packages must give the Launcher binary a unique
name across the selected packages. `content` is relative to the Launcher
manifest and defaults to `content`.

### Cargo targets and artifacts

Cargo builds the selected binary and library in one invocation. The CLI
reads `compiler-artifact` messages for the selected package IDs and targets.
It uses the reported executable path for the Launcher and the reported
dynamic library with the matching platform extension for the Game Module.
The CLI stages after a successful Cargo exit and reports missing, shared, or
ambiguous artifacts. Cargo owns build profiles, features, incremental
compilation, and artifact paths.
[Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) ·
[Cargo JSON messages](https://doc.rust-lang.org/cargo/reference/external-tools.html#json-messages)

The CLI selects one built-in Windows or Linux target from `--target`,
`CARGO_BUILD_TARGET`, Cargo's hierarchical `build.target`, or the compiler
host. Pass an explicit `--target` when using configuration extensions beyond
the CLI resolver's coverage. Cargo receives the validated target explicitly
and uses its target-specific cache. `run` requires the compiler host triple.
`build` can stage a cross-target compilation with an existing toolchain and
linker. Linux staging requires a Linux host to preserve executable permissions
when the alternative host is Windows.

### Staging and retention

The default parent is `<cargo-target-dir>/pulsar/dev/` for development
and `<cargo-target-dir>/pulsar/dist/` for `build --release` or
`build --profile release`. The Cargo target directory comes from
`--target-dir` or Cargo workspace metadata. `build --out-dir` overrides the
staging parent. Relative command-line paths are based on the directory
where the command is invoked.

Every invocation gets a fresh directory. The CLI copies both binaries into
a pending tree and publishes the completed tree as `<id>/application/`.
`build` copies loose content, including empty directories, and reports
links and special entries in source content as errors. `run` links the
source content directory when links are available and copies on unsupported
filesystems or insufficient privilege. `run --copy-content` always copies.
A link-backed tree depends on its source directory, and writes through the
link affect source files. The Runtime mounts the resolved directory through
the existing VFS.

The CLI owns its lock file and the staging directories it creates. It
serializes Pulsar builds sharing the same Cargo target directory until
both binaries are copied, then completes content staging independently.
Concurrent plain Cargo commands can still replace the same build artifacts.
The CLI cleans up ordinary failures where possible. Process interruption
can leave a pending tree, and completed trees are retained for the caller.
Running Launchers keep their own copies of the executable and library.

### Implementation sequence

1. Record the architecture and migrate the engine packages to the
   product-oriented workspace layout.
2. Define the Game Module ABI, then implement the minimal SDK adapter and
   Host lifecycle against one small Game Module.
3. Implement the CLI after the Launcher and module can start from a manually
   prepared application tree.

## Game content and the Virtual File System

Game content is data, separate from the Game Module's executable logic.
All game content access by the game, Runtime subsystems, and standalone tools
goes through the engine's Virtual File System (VFS). Resource management
uses the VFS to resolve a single logical asset namespace across storage
backends. The VFS knows where the bytes reside. Resource loaders know how
to interpret them.

| Backend | Storage | Intended use |
| --- | --- | --- |
| Loose assets | Individual files on the filesystem | Development, authoring, debugging, and rapid iteration |
| Asset packages | Archived collections of assets | Future distribution and production builds |

Both backends can coexist. For example, a map can refer to
`audio/doors/open.ogg` throughout development and distribution. Moving the
sound into a package leaves the map, game code, audio subsystem, and sound
loader unchanged. Additional backends should fit behind the same VFS interface.

The Runtime's resource manager owns a read-only VFS that starts with no
mounts. Standalone tools can create their own resource manager or VFS
without creating a Runtime. Each loose asset mount maps an existing directory
to the root of the same logical namespace. The VFS
searches the most recently mounted directory first and uses the first match.
Only a filesystem `NotFound` error allows the search to continue. Other
errors, including a match for a directory or a special file, stop the lookup.

Logical asset paths use `/` between nonempty relative components. Dot and
parent components, backslashes, colons, and null characters are invalid.
Filename matching follows the filesystem's case rules. The VFS checks that
the resolved file is inside its mount before reading it into an owned byte
buffer. Mounts are intended for trusted local content because resolution and
reading are separate filesystem operations.

### Loaded resources

The resource manager reads assets synchronously through the VFS. Each
resource type defines how to decode the owned byte buffer. Raw bytes can
also be loaded directly. The manager stores one loaded value per exact
logical path and resource type. A repeated load returns the same typed
handle while that value is loaded. A read or decode failure leaves the
cache unchanged and can be retried.

Callers resolve a handle through its manager to borrow the resource.
Handles can be copied without extending the resource's lifetime. Explicit
unload releases the resource and invalidates its handles. Dropping the
manager releases all of its resources. A new mount or file edit affects
the next cache miss. To reread a cached asset, unload it and load it again.

#### Mesh assets

The Runtime loads meshes synchronously by logical asset path. The initial
format is JSON with `schema_version` set to the integer `1`. A `vertices`
array contains vertex records with `position` and `color`, each an array of
three finite numbers represented as `f32`. Colors use linear RGB. An
`indices` array contains zero-based `u32` vertex indices in triangle-list
order. Each mesh contains at least one vertex and one complete triangle.
The decoder checks index bounds and enforces limits of 8 MiB of JSON,
65,536 vertices, and 196,608 indices per mesh. The byte limit applies to
the owned buffer returned by the VFS, before JSON decoding.

A successful `EngineRuntime::load_mesh` acquires one claim. Loads for the
same exact path share a cached resource and a Renderer mesh handle.
After the first upload the cache keeps the handle, and the Renderer keeps
the geometry for device recovery. A read, decode, or upload failure leaves
the path available for retry. The caller releases one claim for each
successful load. Copying a handle adds no claim. The last release unloads
the cached value and releases the Renderer mesh between frames.

The triangle example loads `meshes/triangle.json` from the staged `content/`
mount through `Services::load_mesh`. The Runtime resolves and decodes that
asset through the same resource path used by native callers.

## Gameplay World

Each Game Module session owns a registry and one active World at a time.
The World owns live entity records. The private SDK state for that World
also owns its optional GameRules, tick schedule, and pending commands. The
Host holds the opaque session token. All game-specific Rust values are
allocated, borrowed, and destroyed inside the Game Module.

Each entity is an ordinary Rust object with its own state and behavior.
Traits define lifecycle callbacks. Entities compose smaller values and
delegate behavior to them, such as a door and chest each owning a lock.
The World stores common data in its own records, including the transform,
activation state, type registration, and authored identity when present.
Engine subsystems own their resources. Entities can store typed engine
service handles as those interfaces become available. Subsystems can
organize their data for batch processing. The renderer's internal scene
representation is independent of the gameplay World.

### Identity and storage

| Identifier | Scope and purpose |
| --- | --- |
| `EntityTypeId` | Persistent identity of a registered entity type. The derive generates this `u64` newtype from the defining Rust path. |
| `GameRulesTypeId` | UUID for a registered GameRules type. The derive generates it from the defining Rust path unless `id` supplies a UUID. |
| `MapId` | Persistent identity of a map asset, independent of its VFS path. |
| `MapEntityId` | Persistent identity of an authored entity within its map. |
| `EntityId` | Opaque generational handle for one live entity in one World. |

For a module-scope entity struct, `#[derive(Entity)]` sets `Entity::TYPE_ID`
at compile time. The derive combines `module_path!()` at the declaration
site with `::` and the struct's identifier. For example, `Door` in the
`props` module of the `game` crate uses `game::props::Door`. An SDK
`const fn` hashes the path's UTF-8 bytes using 64-bit FNV-1a. The
accumulator starts at `0xcbf29ce484222325`. For each byte, XOR it into the
accumulator, then multiply by `0x100000001b3` with wrapping `u64` arithmetic.

An entity type keeps its persistent identity across rebuilds that preserve
its defining Rust path. Renaming or relocating the type, including changing
its defining crate name, changes its `EntityTypeId`. The ID is independent
of editor display names and re-exports. Authored records that refer to an
old ID become unresolved if that ID is absent from the registry. Entity type
migration mechanisms are deferred until needed.

The GameRules derive uses the same defining path as the entity derive. It
hashes the path's UTF-8 bytes at compile time with [128-bit FNV-1a]. The SDK
stores the hash in big-endian byte order and sets the version and variant
bits for [UUIDv8]. Changing the defining path changes the generated ID.
Authors can pin a published ID with `#[game_rules(id = "…")]` before renaming
or moving the type. The derive parses that UUID literal into 16 bytes.
Persistent data uses the registered type ID. Rust `TypeId` can check concrete
types inside the module.

[128-bit FNV-1a]: https://www.rfc-editor.org/rfc/rfc9923.html#section-5
[UUIDv8]: https://www.rfc-editor.org/rfc/rfc9562.html#section-5.8

The World stores records in a `slotmap::SlotMap` with one boxed game value
per entry. Each `EntityId` contains a World identity, a private slot key,
and a monotonic insertion serial. Lookup validates the World, slot
generation, and serial before returning a temporary borrow of the requested
type. The serial prevents a match even after slot generation wraparound.
Counters fail on exhaustion. An old handle stops resolving at removal, and
an unloaded World has no resolver. Runtime handles and raw slot keys stay
inside the module. A future ABI that exposes live entities would need its
own session identity.

In a callback the SDK temporarily takes the current entity's boxed value
out of its record. A guard restores it on normal return and unwind.
The entity has `&mut self`, and the context provides short borrows of the
World. Typed lookup of the checked-out value returns `None`. Its transform
and identity remain available through the context. A switch can resolve a
door handle, update the door, then end the borrow before accessing another
entity. If the door has been removed, the stale handle resolves to `None`.
GameRules are stored separately and borrow the World directly.

### Registration and public Rust interfaces

`pulsar_sdk::prelude` exposes the gameplay traits, derives, contexts,
identifiers, `Transform`, and its `glam` math types. `Entity` and `GameRules`
are `'static` traits with a `TYPE_ID` constant of their respective ID type.
`EntityBehavior: Entity` provides a default successful
`init(&mut self, &mut InitContext<'_>) -> Result<(), InitError>`.
`TickEntity: EntityBehavior` requires `tick(&mut self, &mut TickContext<'_>)`.
`GameRulesBehavior: GameRules` and
`TickGameRules: GameRulesBehavior` use the corresponding signatures.

| Derive or helper attribute | Contract |
| --- | --- |
| `#[derive(Entity)]` with `#[entity(name = "…", tick, crate = path)]` | Generates the ID from the defining Rust path. The name defaults to the Rust type name. `tick` selects a checked `TickEntity` adapter. `crate` can override the SDK path for a renamed dependency. |
| `#[derive(GameRules)]` with `#[game_rules(id = "…", name = "…", default, tick, crate = path)]` | Generates a UUID from the defining Rust path. An optional hyphenated `id` overrides the generated UUID. `name` and `crate` follow the entity derive conventions. `default` marks the module fallback. `tick` selects a checked `TickGameRules` adapter. |
| `#[property]` or `#[property(key = "…", default = literal)]` | Registers an editable entity field. The key defaults to the Rust field name. An explicit key preserves a published key after a field rename. |

The derives support concrete module-scope structs and generate the identity
trait implementation and one static registration. The entity derive also
generates a factory using the type's `Default` implementation, property
descriptors, typed field assignments, and typed dispatch adapters. The
developer implements entity behavior separately. A registered GameRules type
implements `Default` and `GameRulesBehavior`. The GameRules registration
carries a factory and lifecycle adapters alongside its ID, defining path,
display name, and default flag. Each derive's `tick` flag selects the tick
adapter and lets the compiler check the trait bound. Generated items use
scoped names and SDK-qualified paths. A hidden SDK re-export and `linkme`'s
crate-path override let the developer depend on `pulsar-sdk` alone.

The Game Module uses `pulsar_sdk::export_game_module!()` once to export the
ABI entry point without supplying a type list. The SDK declares separate
`linkme` slices for entities and GameRules. Each linked derive contributes
one entry. Slices belong to their linked image. The module validates and
indexes its entries at initialization, and uses the same validation for
editor discovery. Invalid attributes, duplicate property keys, and
unsupported property kinds produce compile-time diagnostics. Each entity
registration carries its generated ID and its defining Rust path. Registry
construction rejects repeated entity IDs, including registrations that
claim the same path, and reports the ID and both paths. Duplicate GameRules
IDs and multiple default rules also fail validation. The SDK publishes the
registry only after validation succeeds. The exported catalog orders entries
by type ID, independent of linker order.

The initial property kinds are `bool`, `i32`, finite `f32`, `String`, and
`Option<EntityId>` for an optional same-map reference. The descriptor
records the property key, kind, and required or default status. Optional
references default to empty. Other properties require an authored value
or a declared literal default. A map factory constructs a `Default` value
and assigns each marked field from validated data or its schema default.
Map references use `MapEntityId` on disk and resolve to `EntityId` during
loading. Unmarked fields hold private game state. Changing a GameRules type
ID or making an incompatible property change requires a content migration.

```rust,ignore
use pulsar_sdk::prelude::*;

pulsar_sdk::export_game_module!();

#[derive(Default, Entity)]
#[entity(name = "Security Door", tick)]
struct Door {
    #[property(default = false)]
    locked: bool,
    #[property(default = 1.5)]
    open_speed: f32,
    is_open: bool,
    lift: f32,
}

impl EntityBehavior for Door {
    fn init(&mut self, _: &mut InitContext<'_>) -> Result<(), InitError> {
        if !self.open_speed.is_finite() || self.open_speed <= 0.0 {
            return Err(InitError::new("Door opening speed must be finite and positive"));
        }
        Ok(())
    }
}

impl TickEntity for Door {
    fn tick(&mut self, ctx: &mut TickContext<'_>) {
        if self.locked || !self.is_open {
            return;
        }
        let Some(id) = ctx.entity_id() else {
            return;
        };
        let next_lift = (self.lift + self.open_speed * ctx.delta().as_secs_f32()).min(2.0);
        if let Some(transform) = ctx.world_mut().transform_mut(id) {
            transform.translation.y += next_lift - self.lift;
            self.lift = next_lift;
        }
    }
}
```

`World` exposes `map_id`, `resolve_map_entity`, `entities`, `entity_type`,
`is_active`, `get<T: Entity>`, `get_mut<T: Entity>`, `transform`, and
`transform_mut`. Lookup by handle is fallible. `Transform` uses
`translation: Vec3`, `rotation: Quat`, and `scale: Vec3` and provides
`Transform::IDENTITY`. The SDK constructs `World` and its contexts.

`InitContext` exposes `entity_id`, `map_id`, `resolve_map_entity`,
`transform_mut` for the current entity, and `services`. `TickContext`
exposes `entity_id`, `tick_index`, `delta`, `world`, `world_mut`, and
`services`. In GameRules callbacks, `entity_id` and `InitContext::transform_mut`
return `None`. `Services::report` borrows diagnostic text and translates ABI
results into `ServiceError`. `Services::load_mesh` and `Services::release_mesh`
manage a mesh claim during initialization or frame execution. Gameplay code
can copy a `MeshHandle` to refer to the same claim. During a frame,
`Services::draw_mesh` submits the handle with a `Transform`. The SDK normalizes
the rotation and converts scale, rotation, and translation to a finite
column-major model matrix. Mesh calls return `MeshError` on failure.
`InitError::new` takes a message and owns it.

The tick context exposes three structural operations.

```rust,ignore
pub fn create<T: EntityBehavior>(
    &mut self,
    entity: T,
    transform: Transform,
) -> Result<(), CommandError>;
pub fn remove(&mut self, id: EntityId) -> Result<(), CommandError>;
pub fn set_active(&mut self, id: EntityId, active: bool) -> Result<(), CommandError>;
```

`CommandError` reports `InvalidEntity(EntityId)` or
`UnregisteredEntityType(EntityTypeId)`. A successful call queues the
command. A queued creation has its first handle assigned at commit, and
the new entity can read it in `init`.

### Map, GameRules, and lifecycle

A Map is authored data accessed through the VFS. Each authored record has a
map-local identity, type ID, transform, and property values. A World owns
the decoded state and an index from authored IDs to runtime IDs. Gameplay
mutations and runtime-created entities stay in that World. Unloading the
map destroys its World, including entities created at runtime. The file
format and streaming model are separate design work.

The SDK constructs at most one GameRules value per World. The startup World
uses the module's declared default when present and runs without rules when
the module declares no default. Future map loading selects the map's explicit
rules ID when present, with an unknown ID reported as a load error. Rules use
the same scoped access to World state and engine services as entities.
World-wide policy belongs in rules, and entity behavior belongs with the
concrete game objects.

| Phase | Contract |
| --- | --- |
| Prepare | The startup adapter creates an empty World and constructs its default GameRules if present. Future map loading will validate records, reserve authored identities, construct entity values, and resolve references in a candidate World. |
| Initialize | Run GameRules `init`, then entity `init` in `MapEntityId` order. Initialization can resolve authored references and change the current entity's transform. Peer gameplay state is available during `tick`. Publish only after all initialization succeeds. An ordinary failure drops the candidate. A failed replacement leaves the active World in place. |
| Tick | Run tick-enabled GameRules first, then active tick-enabled entities in insertion order. The schedule contains only eligible entities. Reactivation appends the entity. The adapter submits one simulation step per ABI `run_frame`, including the first zero delta. Tick timing and index are simulation values. The Host controls scheduling independently of render presentation. Fixed steps and catch-up remain open. |
| Commit | Apply structural commands in submission order after the step. An entity queued for removal can still resolve and tick during that step. Removal invalidates the handle at commit. A later command for a just-removed entity has no effect. Newly initialized entities can tick in the next step. An ordinary runtime creation failure drops the candidate entity and reports a diagnostic. Other queued commands can continue. |
| View selection | GameRules reads the committed World through `ViewContext` and determines the game's optional view. View selection runs once per render frame after simulation updates and before renderer preparation. The view query runs independently of tick count. |
| Unload | Stop dispatch, dispose of pending values, invalidate World lookups, drop entities, then drop GameRules. A replacement gets a fresh World identity. Owned Rust state uses `Drop`. Any future service-dependent cleanup needs a contract while services remain available. |

In the triangle example, `Spinner::init` acquires its mesh claim during the
first frame's commit. On later steps, `Spinner::tick` rotates its World
transform and submits the draw. `TriangleRules` resolves the Player and its
World transform to compute the frame's view. The Host releases the remaining
mesh claim on certified shutdown.

The ABI adapter contains unwinding panics and follows the existing
operation-specific cleanup guarantees. A frame failure permits shutdown
only when the original token remains safe to destroy. Shutdown consumes
that token once. When cleanup cannot be certified, the Host stops dispatch
and retains the library and state under the ABI rules.

### Gameplay implementation sequence

The SDK implements ABI major 2 negotiation, scoped diagnostics and mesh
services, view acquisition, token ownership, and cleanup. It includes World
storage, typed borrows, entity scheduling, and entity registration with property descriptors
and map-record construction adapters. It initializes and runs the registered
default GameRules and supports catalog discovery for entity and GameRules
registrations. The Host loads the module and drives its lifecycle.
Startup content operations and the standalone Map Editor are separate
implementation steps.

## Subsystem boundaries

Keep third-party APIs behind engine interfaces where doing so isolates a
subsystem's implementation. The following stack describes the planned
responsibilities of each technology.

| Technology | Responsibility |
| --- | --- |
| Rust | Primary implementation language for the engine and tools |
| Rapier | Physics simulation and collision detection inside the physics subsystem |
| wgpu | Graphics API and rendering infrastructure |
| winit | Window management and platform events |
| Kira | Audio playback and management |
| egui | User interfaces for development tools |
| linkme | Distributed registration of entities and GameRules inside the Game Module |
| slotmap | Generational entity storage inside a gameplay World |
| glam | Mathematical primitives and operations |
| serde | Serialization and deserialization |

### Rendering

The Runtime supplies an optional `RenderView` and a borrowed slice of scene
draws to the Renderer. Standalone tools can supply views from their own
viewports. `RenderView` and `Projection` are shared native Rust values.
View data crossing the Game Module boundary requires a representation in the
versioned C ABI. A `RenderView` contains a world-space origin, quaternion
orientation, and perspective or orthographic projection. Perspective uses a
vertical field of view in radians. Orthographic uses a vertical extent in
world units. Both specify near and far planes. The engine uses right-handed
Z-up coordinates with +X forward, -Y right, and +Z up. Identity orientation
looks along +X with +Z up.

The Renderer validates the view, derives the aspect ratio from the actual
viewport, and converts the pose to view space and the projection to wgpu's
[0, 1] depth range. Each scene draw identifies an indexed mesh by its Renderer
handle and supplies a finite, column-major mesh-local-to-world model
matrix. The forward pass draws meshes from the Paged Mega Buffer, using model
matrices from an instance-rate vertex buffer and a separate view-projection
uniform. The mesh pipeline owns the uniform and bind group and recreates
them with its other device resources. The Renderer creates meshes from
borrowed positions, linear RGB colors, and mesh-local indices.

The Renderer skips scene draws when the view is absent or invalid. Invalid
views produce a diagnostic. When presentation is available, the Renderer
still clears the surface and presents the frame. The Host discards consumed
or skipped draws and completes deferred mesh releases. GameRules is the
source of the game view. Standalone tools supply their own views through
the native Runtime interface.

The Runtime mounts `content/` under the application root and loads
`shaders/triangle.wgsl` as a `ShaderSource` through the resource manager when
the Renderer requests it. The Renderer retains the validated WGSL text for
device recovery. The graphics pipeline is reused while the device and surface
format stay the same.

A size change invalidates the surface configuration. Zero-sized and occluded
windows skip drawing. Rendering reconfigures an outdated surface and recreates
a lost surface, replacing the device and its resources when the device is lost
or its adapter cannot present to the new surface. The Renderer retains one
CPU copy of each live mesh and uploads those meshes to the candidate device
before switching their allocations to the replacement. The Renderer handles
remain valid throughout recovery.

The rendering subsystem must use Forward+ Rendering as its primary pipeline.
The initial implementation may use conventional Forward Rendering as a
temporary step toward Forward+.

Deferred Rendering must not serve as the primary pipeline. Do not introduce
traditional deferred shading or require a full G-buffer. Auxiliary passes
and intermediate buffers are permitted when they have a technical
justification and remain compatible with Forward+.

#### GPU geometry storage

The rendering subsystem must use a Paged Mega Buffer architecture as its
primary approach to GPU geometry storage and keep it compatible with Forward+.
The renderer manages expandable pools of independently allocated GPU buffer
pages. Each page supports suballocation and reuse of memory regions for
compatible geometry. The design may use independent vertex and index buffer
pages or paired geometry pages. Separate pools may serve different vertex
layouts, index formats, usage requirements, or update frequencies when
technically justified.

The renderer must be able to add pages while existing geometry retains its
physical location. It must support reclaiming unused pages once their
resources are no longer referenced and the GPU has finished using them. The
design must account for GPU buffer size limits, alignment, fragmentation,
oversized allocations, resource lifetimes, and GPU synchronization.

Meshes use stable generational handles independent of their physical GPU
memory locations. A Renderer handle identifies a live slot in its owning
Renderer. The slot resolves to a private allocation handle for the current
device. The Geometry Store tracks page identifiers, offsets, ranges, and
allocation sizes. Callers release meshes between frame calls. Release
invalidates the Renderer handle immediately and retires its GPU regions
after submitted work completes. The Renderer exclusively owns and manages
these allocations and keeps allocation details and `wgpu` types internal.
Resource management owns loaded asset lifetimes and provides asset handles.

GPU buffer pages are independent of spatial world partitions and streaming
chunks. Multiple world regions can reuse the same geometry allocations. The
renderer must support grouping draw commands by compatible buffer pages,
pipelines, and materials. The architecture must accommodate future resource
streaming, instancing, batching, indirect drawing, and GPU-driven rendering.

### Physics

The physics subsystem owns the Rapier simulation and exposes engine-defined
interfaces for physical objects and interactions. Entities use those interfaces
to describe physical objects, request changes, and receive collision results.

For example, when a door moves, game code passes the door's physics handle
to the Engine API. The physics subsystem resolves the handle, updates Rapier,
and translates any resulting collision information into engine terms.
Rapier body and collider handles, simulation data, and event
types stay inside the physics integration. Game entities, tools, and unrelated
subsystems must be able to use physics without importing Rapier.

## Development tools

Build standalone applications with `egui`. Follow the workflow conventions of
professional digital content creation (DCC) and computer-aided design (CAD)
tools. Each application should organize its views, selection controls, and
property editing around one authoring task.

| Application | Authoring workflow |
| --- | --- |
| Map Editor | Create and edit maps, place entities, and configure their properties. |
| Material editor | Create, configure, edit, and preview materials. |
| Model editor (optional) | Inspect, configure, or edit model assets if future workflows justify a dedicated application. |

Tools can share engine libraries, rendering infrastructure, and common UI
controls. Each must run independently. Keep tool-specific behavior in the
application that needs it and avoid a monolithic engine editor.

### Map Editor discovery

The standalone Map Editor loads an independently compiled, trusted Game
Module and negotiates the Engine API. Before gameplay initialization, it
queries a metadata catalog from the module's linked registrations. The
editor owns its copy of the metadata and edits authored records using
property descriptors and defaults. Placing an entity creates a map record
with a `MapEntityId`. Gameplay loading invokes the registered constructor
and gives the resulting instance an `EntityId`. Metadata discovery and
record editing require no gameplay session, game source, or editor rebuild.

When a map is opened against a different Game Module build, the editor
resolves authored entities by `EntityTypeId` and GameRules by
`GameRulesTypeId`. It marks unknown types and fields as unresolved and
preserves their data when saving. Gameplay loading diagnoses incompatible
records before publishing a World. The editor writes authored values when
it places a record so a later change to a type's default leaves existing
placements intact.

`describe_gameplay` is an optional module-table entry.
The consumer queries the required size and fills a caller-owned buffer with
exactly that many UTF-8 bytes. The SDK publishes full payloads after registry
validation and serialization succeed. Insufficient capacity leaves the
buffer untouched and reports the required size. Errors can report UTF-8
diagnostics in separate caller-owned storage. Sizes count bytes with no NUL
terminator. See the [API contract](../../pulsar-engine/api/src/lib.rs) for
buffer shapes, output postconditions, and cleanup. A table with the catalog
capability clear has no discovery operation available.

The JSON schema is versioned independently of the ABI and map format.
Schema 1 has a top-level `schema_version` of `1`, `entities` and `game_rules`
arrays, and `default_game_rules_type_id`. Both arrays are empty when there
are no registrations. The default is either a listed GameRules ID or
`null`. Each entity or GameRules record contains `type_id`, `rust_path`, and
`display_name`. Entity IDs are sixteen lowercase hex digits without a
prefix. GameRules IDs are lowercase hyphenated UUIDs. Entities are ordered
by their numeric ID and rules by their UUID bytes.

Each entity has a `properties` array ordered by the UTF-8 bytes of its
keys. Each property contains `key`, `kind`, and the boolean `required`.
Required properties omit `default`. Other properties include `default`,
with `null` representing the empty `entity_reference` default. The other
kinds are `bool`, `i32`, finite `f32`, and `string`, with corresponding JSON
boolean, number, or string defaults. Catalog readers ignore unknown object
fields, report unsupported schema versions, and preserve unknown or
unsupported property kinds and existing authored values as unresolved.
The SDK emits compact JSON with a fixed field order for a linked image.

The editor validates the version, table prefix, capability, slot bounds,
alignment, and function pointer before querying. Callers serialize dispatch
on the main thread, complete all in-flight calls, and discard the module
table and pointers before unloading. Uncertified cleanup prohibits further
module calls and retains the library under the lifecycle contract.
The copied catalog is editor-owned data and needs no module code to release
it. A future module reload negotiates a fresh session and obtains a fresh
catalog. State transfer would resolve persistent IDs against the new World.
Behavior-driven previews, if needed, require a separate lifetime and
execution contract.

## Decisions requiring human approval

Evaluate the following choices under the [project approval workflow](../../AGENTS.md)
before implementation.

- **Module boundary** — Review the Host and SDK adapters and the SDK types.
  Define any worker-thread, retained callback, or reload contracts when
  their operations are proposed.
- **CLI workflow** — Review changes to project discovery, staging, and
  retention under the project approval workflow.
- **Startup content API** — Review startup map selection and VFS-backed
  content services as separate Engine API changes.
- **Asset storage** — Choose the package format, compression strategy,
  indexing mechanism, and how package mounts interact with loose asset mounts,
  including precedence across backends.
- **Rendering architecture** — Replacing or fundamentally changing the
  [Forward+ pipeline](#rendering) requires explicit human approval. The
  proposal must provide a detailed technical rationale, describe the
  alternatives, and compare their trade-offs.
- **GPU geometry allocation** — Review the
  [Paged Mega Buffer design](#gpu-geometry-storage), including page sizes,
  allocation algorithms, growth policies, reclamation strategies,
  defragmentation, and concrete memory layouts. These choices require
  explicit human approval before implementation.
