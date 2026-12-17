# Pulsar Engine system design

Pulsar Engine serves the Pulsar RPG, which consumes it from a separate
repository. Base new capabilities on concrete game and content creation
needs. Make ownership and subsystem responsibilities explicit. Keep
implementation details local and use engine interfaces to isolate
third-party APIs.

## Engine boundaries

```text
Launcher ──► Engine Host ──► Engine Runtime ──► Rendering, resources, and VFS
                  │
                  └─ loads Game Module

Game Module ──► Engine SDK ──C ABI──► Host adapter ──► Engine Runtime
```

The Host owns the window, event loop, and application and module lifecycles.
The Runtime owns engine subsystems and stays independent of concrete
entities, game rules, narrative systems, and content. The Game Module owns
game behavior and the SDK session and World. Game code reaches Runtime
services exclusively through the Rust SDK and Engine API. Engine libraries
use native Rust interfaces. The versioned C ABI is reserved for the dynamic
Game Module boundary. See [module lifecycle](host-and-game-module.md#game-module-lifecycle)
for ownership, cleanup guarantees, and future reload.

| Runtime subsystem | Responsibility |
| --- | --- |
| Rendering | Own graphics state and resources, accept draws, and render frames. |
| Resource management | Own asset lifetimes and the VFS, resolve requests, and provide handles. |
| Physics (planned) | Own the simulation, physical objects, and collision data. Accept interactions and report results. |
| Audio (planned) | Own Kira resources and playback state. Control playback and report its state. |
| Input (planned) | Derive input state from platform events and expose changes and current state. |

Subsystems expose only the operations and results their consumers need.
Audio can request an asset by logical name. The Game Module decides when to
play it.

### Planned physics boundary

Physics owns the Rapier simulation. Entities describe physical objects,
request changes, and receive collision results through engine interfaces.
For example, the Engine API accepts a door's physics handle. Physics
resolves it, updates Rapier, and translates collision results. Rapier
handles, simulation data, and event types stay inside the integration.
Entities, tools, and other subsystems use physics without importing Rapier.

## Architectural requirements

- The game, Runtime subsystems, and tools access all game content by logical
  name through the [VFS](resources-and-vfs.md#virtual-file-system).
- Rendering must use [Forward+](rendering.md#primary-pipeline) as its primary
  pipeline and a compatible [Paged Mega Buffer](rendering.md#gpu-geometry-storage)
  as its primary GPU geometry storage. Conventional Forward Rendering is
  the current interim implementation.
- [Development tools](development-tools.md#standalone-applications) run
  independently and serve a single authoring task. The planned Map Editor
  uses Engine API metadata discovery.
- Follow the [project approval workflow](../../AGENTS.md#obtain-explicit-approval)
  and the approval requirements in the documents below. Planned architecture
  requires approval before implementation.

## Workspace

The workspace places `pulsar-api`, `pulsar-host`, `pulsar-runtime`, and
`pulsar-renderer` under `pulsar-engine/`. Dependencies flow Host → Runtime →
Renderer. The API has no Runtime or third-party subsystem dependencies.
`pulsar-sdk` is a standalone root-level product with a nested macro crate.
The CLI and planned editors are standalone root-level applications.

The root `Cargo.toml` defines a single workspace with shared package metadata,
dependency declarations, `Cargo.lock`, and `target/`. Keep `examples/`,
`content/`, and `docs/` at the root. Add packages as components are implemented.
Rust is the primary engine and tools language. Use `glam` for math and `serde`
for serialization.

## Documentation index

Use the entries relevant to the task. Follow cross-subsystem references and
apply the relevant [coding standards](../code-standards/).

| Area of work | Read |
| --- | --- |
| Startup, windows, logging, ABI, SDK adapter, cleanup, frame handoff | [Host, Runtime, and Game Module](host-and-game-module.md) |
| Application layout, project discovery, Cargo builds, staging | [Pulsar CLI](application-layout-and-cli.md) |
| Paths, mounts, caches, mesh assets, Runtime claims | [Resources and VFS](resources-and-vfs.md) |
| Live entities, GameRules, simulation, cameras, map loading | [Gameplay World](gameplay-world.md) |
| Type IDs, derives, registry, authored properties | [Gameplay registration](gameplay-registration.md) |
| Views, draws, recovery, Forward+, GPU geometry | [Rendering](rendering.md) |
| Standalone tools, Map Editor, catalog schema | [Development tools](development-tools.md) |
| Physics, Audio, Input | [Engine boundaries](#engine-boundaries) |
