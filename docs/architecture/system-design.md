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
               └── loads and manages ─► Game Module (game.dll / libgame.so)
```

The Game Module implements the rules of Pulsar. The service diagram traces
its requests through the Engine API to Runtime services and game content.

```text
Game Module ──► Engine API ──► Engine Runtime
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
`StartupConfig` to `engine_host::run` on the main thread. The Host owns the
window, event loop, and application lifecycle. It passes the application root
to the Runtime, coordinates Runtime initialization, and drives resize, redraw,
and shutdown. The Runtime resolves and mounts `content/` beneath the supplied
root. The root comes from the caller, so this startup path works with any
repository or deployment layout that provides the required content at that
location.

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
The Runtime supplies `engine_runtime::logging::EngineLogger`, which writes
the level, target, and message to standard error. During startup, the Host
installs the logger at `Info` before creating the event loop. If the
application has already registered a logger, the Host uses that logger and its
existing filter. Standalone tools can call `EngineLogger::init` before using
the Runtime directly.

### Cargo workspace

| Package | Directory | Responsibility |
| --- | --- | --- |
| `engine-host` | `engine/host` | Library that creates the window, runs the `winit` event loop, and starts and stops the Runtime. |
| `engine-runtime` | `engine/runtime` | Owns active subsystems and coordinates initialization, resizing, frame execution, and shutdown. |
| `engine-renderer` | `engine/renderer` | Owns the graphics instance, adapter, device, queue, surface, and surface configuration. Records, submits, and presents frames. |
| `triangle-example` | `examples/triangle` | Contains the `triangle` Launcher example and the `game` dynamic library placeholder. |

The root workspace shares package metadata, dependency versions, a lockfile,
and the `target/` directory. Engine library dependencies flow from
`engine-host` through `engine-runtime` to `engine-renderer`. The Host depends
on `winit`. Rendering uses `wgpu` and `raw-window-handle`. It uses `pollster`
to wait for adapter and device requests during native initialization.

The `triangle-example` package is the default workspace member. From the
repository root, `cargo run --example triangle` launches the demonstration.
The Launcher uses `engine-host` as a development dependency through its native
Rust API. It resolves the repository root from its Cargo manifest directory
and passes that path as the application root for the shared `content/`
directory. The current executable runs the Renderer's internal triangle path
through the Host and Runtime.

The dependency-free Game Module placeholder builds as a separate `game`
`cdylib` target. Build it with `cargo build -p triangle-example --lib`.
Cargo writes the development artifacts under `target/`. The deployed filenames
used by the planned Host are specified under [Game Module](#game-module).
External game projects choose their own Cargo package layout.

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

### Engine API and module compatibility

The Launcher uses the native Rust Host API to configure and run the
application. The planned Engine API is the Game Module's only route to
Runtime services.

Keep Runtime internals and third-party types behind that boundary. Prefer
lightweight handles for engine-owned objects. Each operation must specify
who owns its inputs and results, how long borrowed data and handles remain
valid, and who releases resources. Avoid shared ownership and interior
mutability unless the access requirements justify them.

The API defines the available operations. The application binary interface
(ABI) determines how separately built binaries exchange calls and data.
Rust has no stable native ABI, so the design cannot assume that Rust trait
objects or native Rust data layouts are compatible across the module boundary.
Allow for API versioning and compatibility checks before the Host starts
the game. The details of version negotiation and validation remain open.

The Engine API has two layers. Both must preserve each operation's
ownership, lifetime, and behavioral contracts.

- The C-compatible ABI defines the binary interoperability boundary between
  the Engine Runtime and the Game Module. Calls across the dynamic library
  boundary must use versioned function tables and types with explicitly
  defined, C-compatible binary representations. Use opaque or generational
  handles for engine-owned objects.
- The Engine SDK provides a safe, idiomatic, strongly typed Rust API on top
  of the C ABI. Game code should normally use the Rust SDK and leave direct
  ABI calls to the SDK. Both paths go through the Engine API.

Rust trait objects, owned strings, collections, and other Rust types without
a stable binary representation must never cross the boundary directly.
Keep C ABI requirements local to that boundary. Runtime subsystems continue
to use idiomatic Rust internally.

The interface must support version checks when loading a Game Module,
including on a future reload.

### Game Module

In the planned architecture, the Engine Host dynamically loads `game.dll` on
Windows or `libgame.so` on Linux. The Host manages the module's lifetime and
coordinates initialization and shutdown of the game, module, and Runtime.
The Host controls when the game runs. The Game Module decides what happens
in the game.

The module defines game entities and their behavior, character logic,
gameplay mechanics and rules, world simulation, quests, dialogue, narrative
systems, interactions, and events. It accesses engine functionality through
the Engine API and requests game content by logical name.

The dynamic Game Module architecture must support future hot reload of
gameplay code and dynamic integration with standalone tools such as the Map
Editor. Keep module lifetimes explicit. Before unloading a module, callers
must finish calls into it and release objects that require its code for
cleanup. Callbacks and references into the module must cease to be usable when
it unloads. The hot reload mechanism and state transfer remain future work.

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

- **Module boundary** — Review concrete C ABI and Rust SDK designs.
  Specify how the Host and module validate versions, exchange data, and
  release resources across the boundary.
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
