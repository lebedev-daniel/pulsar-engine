# Gameplay World

The SDK owns live gameplay state inside the Game Module.
[Gameplay registration](gameplay-registration.md) defines the registered
types and construction adapters that the World uses. The
[Host and Game Module lifecycle](host-and-game-module.md#game-module-lifecycle)
governs the opaque session token and the binary boundary.

Each Game Module session owns a registry and one active World at a time.
The World owns live entity records. The private SDK state for that World
also owns its optional GameRules, tick schedule, and pending commands. The
Host holds the opaque session token. All game-specific Rust values are
allocated, borrowed, and destroyed inside the Game Module.

Each entity is an ordinary Rust object with its own state and behavior.
Traits define lifecycle callbacks. Entities compose smaller values and
delegate behavior to them, such as a door and chest each owning a lock.
The World owns common entity state, including the authoritative transform,
simulation activation, type registration, and optional authored identity
and mesh association. A mesh association lasts with the entity until it is
changed or the entity is destroyed. Entities without a mesh can exist, and
entities with paused simulation remain eligible for rendering. Draw callbacks
can choose which render instances to contribute, including when the entity
has no assigned mesh.

## Entity mesh ownership

Engine subsystems own their resources. In the SDK, a `MeshHandle` represents
one owned [module claim](host-and-game-module.md#module-mesh-claims) on a
mesh. Assigning a mesh moves release responsibility to the World. A draw
borrows the claim. Removing an entity or rolling back its failed
initialization releases its assigned claim through the active services.
A failed release leaves the claim with the Host for certified cleanup.
During certified session shutdown, the module drops gameplay state and the
Host releases remaining claims. Destructors have no service access. A future
replacement acquires its own claims.

## Identity and storage

| Identifier | Scope and purpose |
| --- | --- |
| `MapId` | Persistent identity of a map asset, independent of its VFS path. |
| `MapEntityId` | Persistent identity of an authored entity within its map. |
| `EntityId` | Opaque generational handle for one live entity in one World. |

The World stores records in a `slotmap::SlotMap` with one boxed game value
per entry. Each `EntityId` contains a World identity, a private slot key,
and a monotonic insertion serial. Lookup validates the World, slot
generation, and serial before returning a temporary borrow of the requested
type. The serial prevents a match even after slot generation wraparound.
Counters fail on exhaustion. An old handle stops resolving at removal, and
an unloaded World has no resolver. Runtime handles and raw slot keys stay
inside the module. A future ABI that exposes live entities would need its
own session identity.

During initialization and ticking the SDK temporarily takes the current
entity's boxed value out of its record. A guard restores it on normal return
and unwind. The entity has `&mut self`, and the context provides short borrows
of the World. Typed lookup of the checked-out value returns `None`. Its
transform and identity remain available through the context. A switch can
resolve a door handle, update the door, then end the borrow before accessing
another entity. If the door has been removed, the stale handle resolves
to `None`.
GameRules are stored separately and borrow the World directly. During render
extraction the entity and its World are borrowed together from committed state.

## World access and structural commands

`World` exposes `map_id`, `resolve_map_entity`, `entities`, `entity_type`,
`is_active`, `get<T: Entity>`, `get_mut<T: Entity>`, `transform`, and
`transform_mut`. Lookup by handle is fallible. `Transform` uses
`translation: Vec3`, `rotation: Quat`, and `scale: Vec3` and provides
`Transform::IDENTITY`. The SDK constructs `World` and its contexts.

`InitContext` exposes current-entity initialization, including assigning an
owned mesh claim. `TickContext` exposes simulation timing, mutable World
access, structural commands, and scoped services. `DrawContext` exposes the
entity and World through shared borrows and offers frame-scoped collection of
mesh instances. Draw callbacks leave simulation state intact and issue no
GPU commands. The SDK and Host can change how they dispatch and transfer
instances while preserving those responsibilities and frame lifetimes.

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

## Map, GameRules, and lifecycle

A Map is authored data accessed through the
[VFS](resources-and-vfs.md#virtual-file-system). Each authored record has a
map-local identity, a [registered type ID](gameplay-registration.md#type-identity),
a transform, and property values. A World owns the decoded state and an
index from authored IDs to runtime IDs. Gameplay mutations and
runtime-created entities stay in that World. Unloading the map destroys its
World, including entities created at runtime. The file format and streaming
model are separate design work.

The SDK constructs at most one GameRules value per World. The startup World
uses the module's declared default when present and runs without rules when
the module declares no default. Future map loading selects the map's explicit
rules ID when present, with an unknown ID reported as a load error. Rules use
the same scoped access to World state and engine services as entities.
World-wide policy belongs in rules, and entity behavior belongs with the
concrete game objects.

The SDK implements the startup World, dispatch, and
[map-record construction adapters](gameplay-registration.md#properties-and-authored-records).
Startup content operations, including map selection and loading, are
separate implementation work.

| Phase | Contract |
| --- | --- |
| Prepare | The startup adapter creates an empty World and constructs its default GameRules if present. Future map loading will validate records, reserve authored identities, construct entity values, and resolve references in a candidate World. |
| Initialize | Run GameRules `init`. For a future authored map, then run entity `init` in `MapEntityId` order. Initialization can resolve authored references and change the current entity's transform. Peer gameplay state is available during `tick`. Publish only after all initialization succeeds. An ordinary failure drops the candidate. A failed replacement leaves the active World in place. |
| Tick | Run tick-enabled GameRules first, then active tick-enabled entities in insertion order. Reactivation appends the entity to the tick schedule. Tick timing and index are simulation values. The Host controls scheduling independently of render presentation. |
| Commit | Apply structural commands in submission order after the step. An entity queued for removal can still resolve and tick during that step. Removal invalidates the handle at commit. A later command for a just-removed entity has no effect. Newly initialized entities can tick in the next step. An ordinary runtime creation failure drops the candidate entity and reports a diagnostic. Other queued commands can continue. |
| View selection | GameRules reads the committed World through `ViewContext` and determines the game's optional view. View selection runs once per render frame after simulation updates and before renderer preparation. The view query runs independently of tick count. |
| Render extraction | Collect render instances once per frame from committed World state, independently of simulation participation. The [Host hands off the frame](host-and-game-module.md#frame-handoff) after successful extraction. |
| Unload | Stop dispatch, dispose of pending values, invalidate World lookups, drop entities, then drop GameRules. A replacement gets a fresh World identity. Release resources through the applicable lifecycle contract while their owners are available. |

For frame failure and session shutdown, follow the
[ABI cleanup guarantees](host-and-game-module.md#game-module-lifecycle).
Startup map selection and VFS-backed content services require
[separate Engine API approval](host-and-game-module.md#decisions-requiring-human-approval).

## Camera and view selection

`Camera` is an SDK value that gameplay objects can own through composition.
It combines a local offset and rotation with an owner's world translation
and rotation, and carries its projection into the resulting `RenderView`.
Owner scale has no effect on the view. Invalid rotations produce an invalid
view for the Renderer to diagnose. GameRules selects the game's view, which
it can obtain from a camera or construct directly. See the
[native view contract](rendering.md#views-and-scene-draws).

## Triangle example

The example Game Module starts with an empty World and default GameRules.
The rules queue a `Player` and `Spinner` on the first step. `Spinner::init`
acquires its mesh claim during the first frame's commit. On later steps,
`Spinner::tick` rotates its World transform. Standard rendering collects
its mesh from committed state. `TriangleRules` resolves the Player and its
World transform to compute the frame's view.
