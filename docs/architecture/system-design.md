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
application and coordinates the Engine Runtime.

```text
Launcher ──► Engine Host ──► Engine Runtime
```

### Planned Game Module architecture

```text
Launcher
  └── calls ─► Engine Host
               ├── starts and stops ──► Engine Runtime
               └── loads and manages ─► Game Module (bin/game.dll or bin/game.so)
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
`StartupConfig` to `pulsar_host::run` on the main thread in the current
implementation. The Host owns the window, event loop, and application
lifecycle. It passes the application root to the Runtime, coordinates Runtime
initialization, and drives resize, redraw, and shutdown. The Runtime resolves
and mounts `content/` beneath the supplied root. The caller will continue to
set the application root explicitly for games that use the dynamic Game
Module. The Host and Runtime work from that root independently of Cargo or
the CLI.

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
| `pulsar-api` | `pulsar-engine/api` | Defines the versioned C ABI between the Engine Host and a Game Module. |
| `pulsar-host` | `pulsar-engine/host` | Library that creates the window, runs the `winit` event loop, and starts and stops the Runtime. |
| `pulsar-runtime` | `pulsar-engine/runtime` | Owns active subsystems and coordinates initialization, resizing, frame execution, and shutdown. |
| `pulsar-renderer` | `pulsar-engine/renderer` | Owns the graphics instance, adapter, device, queue, surface, and surface configuration. Records, submits, and presents frames. |
| `triangle-example` | `examples/triangle` | Contains the `triangle` Launcher example and the `game` dynamic library placeholder. |

The root workspace shares package metadata, dependency versions, a lockfile,
and the `target/` directory. Engine library dependencies flow from
`pulsar-host` through `pulsar-runtime` to `pulsar-renderer`. The Host depends
on `winit`. Rendering uses `wgpu` and `raw-window-handle`. It uses `pollster`
to wait for adapter and device requests during native initialization.

The `triangle-example` package is the default workspace member. From the
repository root, `cargo run --example triangle` launches the demonstration.
The Launcher uses `pulsar-host` as a development dependency through its native
Rust API. It resolves the repository root from its Cargo manifest directory
and passes that path as the application root for the shared `content/`
directory. The current executable runs the Renderer's internal triangle path
through the Host and Runtime.

The dependency-free Game Module placeholder builds as a separate `game`
`cdylib` target. Build it with `cargo build -p triangle-example --lib`.
Cargo writes the development artifacts under `target/`. The deployed filenames
used by the planned Host are specified under
[Application layout](#application-layout).

The Host creates and keeps an `Arc<Window>` for platform events and redraws.
It supplies the Runtime with an owned display handle and a shared
window-handle provider through the standard window-handle traits. Rendering
passes an owned reference to safe surface creation and keeps a provider
available to recreate a lost surface after releasing the old one. The
Runtime is released before the Host drops its window reference. Standalone
tools can supply handles from their own windowing code and use the Runtime
directly.

Workspace crates communicate through native Rust interfaces. The
C-compatible ABI is reserved for the planned dynamic Game Module boundary.

### Planned Cargo workspace

| Component | Planned package | Planned directory |
| --- | --- | --- |
| Engine SDK | `pulsar-sdk` | `pulsar-engine/sdk` |
| Pulsar CLI | `pulsar-cli` | `pulsar-cli` |
| Map Editor | `pulsar-map-editor` | `pulsar-map-editor` |
| Material Editor | `pulsar-material-editor` | `pulsar-material-editor` |

These packages will join the single workspace defined by the root
`Cargo.toml`. All members share workspace dependency declarations,
`Cargo.lock`, and the target directory. `examples/`, `content/`, and
`docs/` stay at the repository root. Add each new directory and package
when its component is implemented. The CLI and editors are standalone
applications at the repository root.

In the planned workspace, the Launcher links `pulsar-host`, which depends on
`pulsar-api` and `pulsar-runtime`. The Runtime depends on `pulsar-renderer`.
The Game Module links `pulsar-sdk`, which depends on `pulsar-api`. The API
crate has no Runtime or third-party subsystem dependencies. The SDK works
independently of the Runtime implementation. The CLI invokes Cargo as a
separate process and interacts with the application through its staged files
and Launcher. Standalone editors can consume engine libraries through their
native Rust interfaces.

### Engine API and module compatibility

The Engine API is the low-level binary interoperability contract in
`pulsar-api`. ABI 1.0 defines C-compatible layouts and calling conventions,
versioned function tables, status codes, and an opaque module state token.
The Host supplies the services table for reporting diagnostics with a severity,
target, and message. The module supplies the lifecycle table for initialization,
frame execution, and consuming shutdown. Runtime subsystems expose native Rust
interfaces to the Host and keep their implementation types private. The API
crate is an internal dependency of the boundary adapters. The
[ABI declarations and contracts](../../pulsar-engine/api/src/lib.rs) specify
the signatures, ownership rules, and status values.

The Host and module negotiate compatibility for every load. For major 1,
the Host calls `pulsar_game_module_v1` and passes its supported minor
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
version and entry point.

Each side keeps its function table valid for the duration of the module
session, including shutdown. The module borrows the Host services and context
during each lifecycle call. The Host may use the opaque instance token from
successful initialization until shutdown consumes it. The module owns that
state and can use it to hold its game-specific root object.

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
development. It provides the module-side adapter and keeps unsafe ABI calls
behind safe, typed interfaces. It binds service access to the lifecycle call
that provides it, wraps handles in engine-defined Rust types, and translates
ABI status codes into Rust errors. Gameplay, scene, entity, and registration
interfaces can build on these contracts once their operations are defined.

### Game Module

The module defines game entities and their behavior, character logic,
gameplay mechanics and rules, world simulation, quests, dialogue, narrative
systems, interactions, and events. It accesses engine functionality through
the Engine API and requests game content by logical name.

The Host owns the planned lifecycle of the library and module instance.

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
   first frame's delta is zero. The Host then drives Runtime rendering when
   presentation is available. The Host controls scheduling and the module
   decides what happens in the game. Fixed simulation steps and background
   ticking are separate design decisions.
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
state transfer, and editor registration across the boundary require separate
designs.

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
Linux. The CLI will copy a Linux Game Module artifact to `bin/game.so` and a
Windows module artifact to `bin/game.dll`. The standard Launcher derives
the application root from its own executable directory and passes it to the
native Host API. Applications using the native Host API can prepare the tree
independently and supply their own resolved root. CLI use is optional.

### Standard developer workflow

The planned `pulsar-cli` package provides a `cargo-pulsar` executable. Cargo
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
| `cargo pulsar build` | Build and stage the development application and print its application root. |
| `cargo pulsar build --release` | Build with Cargo's release profile, stage a deployment tree, and print its application root. |

The CLI uses versioned `cargo metadata` output to find the application
package and its targets. It selects the package containing the invocation
directory, or the sole eligible package at a virtual workspace root. If
several packages are eligible at the virtual root, it reports the candidates.
Cargo builds both targets. The CLI reads `compiler-artifact` messages for
the selected package and targets, using the executable path for the Launcher
and the platform dynamic library filename for the Game Module. It reports
missing or ambiguous artifacts and reports the staged path only after a
successful build and copy.
[Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) ·
[Cargo JSON messages](https://doc.rust-lang.org/cargo/reference/external-tools.html#json-messages)

Each invocation stages the pair of binaries and a copy of the loose content
in a fresh tree beneath Cargo's target directory. This avoids overwriting a
running application and leaves a complete tree for the caller at the
reported path. It also incurs the time and space costs of copying content.
The CLI prepares the tree. The Host discovers the module and the Runtime
mounts the content from the application root supplied by the Launcher.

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

## Scene entities

The scene owns its entities. The Game Module defines their concrete types.
Each entity is a self-contained game object with its own state and behavior.
Three mechanisms support this object-oriented model in Rust.

- **Traits** define behavioral contracts. Code that works with different kinds
  of entities can invoke common behavior through a trait.
- **Composition** lets an entity reuse state and behavior by owning smaller
  values and delegating work to them. A door and a chest might each own a
  lock. Neither needs to inherit from a common lockable base class.
- **Generational handles** identify individual entities and represent
  persistent relationships between them. A handle does not keep its target
  alive.

A conventional entity component system (ECS) is outside the primary scene
model. Subsystems can still organize their own data for efficient batch
processing. For example, the renderer can group draw data by material without
dictating how game entities store their state.

### Resolving a relationship

A generational handle identifies a storage slot and the generation of its
occupant. The scene checks both when resolving a handle. A successful lookup
provides a temporary borrow. A vacant slot or a generation mismatch means the
target is gone.

For example, a switch stores a handle to a door. When the door is removed,
the scene invalidates that generation. If a chest later occupies the same slot,
the switch's old handle fails to resolve. The switch can then treat its target
as missing without retaining a reference to the removed door or activating
the chest.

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
| linkme | Distributed registration of game entity types for the map editor |
| glam | Mathematical primitives and operations |
| serde | Serialization and deserialization |

### Rendering

The current Renderer clears the window surface to a constant color, draws a
colored triangle from indexed geometry in the Paged Mega Buffer in a single
forward pass, and presents the frame on demand. The Runtime mounts `content/`
under the application root and loads `shaders/triangle.wgsl` as a `ShaderSource`
through the resource manager when the Renderer requests it. The Renderer owns
the GPU resources and retains the validated WGSL text for device recovery. It
reuses the graphics pipeline while the device and surface format stay the same.

A size change invalidates the surface configuration. Zero-sized and occluded
windows skip drawing. Rendering reconfigures an outdated surface and recreates
a lost surface, replacing the device and its resources when the device is lost
or its adapter cannot present to the new surface.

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
memory locations. The renderer tracks page identifiers, offsets, ranges,
and allocation sizes for each mesh. The rendering subsystem exclusively
owns and manages GPU geometry allocations and keeps allocation details and
`wgpu` types internal. Resource management owns loaded asset lifetimes and
provides asset handles.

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
| Map editor | Create and edit maps and scenes, place entities, and configure their properties. |
| Material editor | Create, configure, edit, and preview materials. |
| Model editor (optional) | Inspect, configure, or edit model assets if future workflows justify a dedicated application. |

Tools can share engine libraries, rendering infrastructure, and common UI
controls. Each must run independently. Keep tool-specific behavior in the
application that needs it and avoid a monolithic engine editor.

### Game entity registration in the map editor

The map editor needs to discover which entity types the game provides. A
type registration describes what the editor can construct. A generational
handle identifies one instance after it enters a scene.

The standalone Map Editor must support dynamic Game Module integration. The
discovery and construction interface remains a design decision.

1. The engine defines a registration contract for entity metadata and a
   constructor compatible with the entity trait.
2. Each game-defined entity type contributes a registration alongside its
   implementation using a `linkme` distributed slice.
3. The editor discovers the registrations and uses their metadata to list
   placeable entity types. The editor needs no hand-maintained list of types.
4. When the author places an entity, the editor requests construction with
   the chosen configuration. The scene takes ownership of the entity and
   assigns a generational handle.

Treat each `linkme` slice as local to the binary that links the registrations.
Loading the Game Module does not guarantee that its entries appear in the
editor's slice. Two integration options remain open for the standalone editor.

| Option | Discovery and construction | Trade-off |
| --- | --- | --- |
| Link game registrations into the editor | The editor enumerates its own slice and invokes the linked constructors. | Direct access is simple, but changing the linked types requires rebuilding the editor and keeping it in sync with the game. |
| Load the Game Module in the editor | The module enumerates its slice and exposes metadata and construction operations through an explicit, compatible interface. | The editor can use a separate game build, but must validate compatibility and respect module lifetimes. |

In the dynamic option, the editor must stop using module-owned metadata,
constructors, and instances before unloading the module. The entity trait
defines behavior within Rust code. How the editor requests that behavior
across the module boundary remains an open question.

## Decisions requiring human approval

Evaluate the following choices under the [project approval workflow](../../AGENTS.md)
before implementation.

- **Module boundary** — Review the Host and SDK adapters and the SDK types.
  Define any worker-thread, retained callback, or reload contracts when
  their operations are proposed.
- **CLI workflow** — Review the staging path and retention policy. Define
  target selection for split-package layouts when that workflow is needed.
- **Map editor integration** — Choose how the standalone editor discovers
  registrations and requests construction. Check that the design preserves
  scene ownership and permits safe module teardown.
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
