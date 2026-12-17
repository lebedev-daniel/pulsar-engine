# Gameplay registration

The SDK registry defines the Game Module's gameplay types, property
descriptors, factories, and linked registration adapters. The
[Gameplay World](gameplay-world.md) owns live instances and authored entity
lookups. The [gameplay catalog](development-tools.md#gameplay-catalog-json-schema)
exposes registration metadata to tools.

## Type identity

| Identifier | Scope and purpose |
| --- | --- |
| `EntityTypeId` | Persistent identity of a registered entity type. The derive generates this `u64` newtype from the defining Rust path. |
| `GameRulesTypeId` | UUID for a registered GameRules type. The derive generates it from the defining Rust path unless `id` supplies a UUID. |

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

## Registration and public Rust interfaces

`pulsar_sdk::prelude` exposes the gameplay traits, derives, contexts,
identifiers, `Transform`, and its `glam` math types. `Entity` and `GameRules`
are `'static` traits with a `TYPE_ID` constant of their respective ID type.
`EntityBehavior: Entity` provides a default successful initialization and
an overridable draw callback. The standard draw collects the assigned mesh
with the entity's authoritative world transform when a mesh is present.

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

The `pulsar-sdk-macros` package lives under `pulsar-sdk/macros/`.
`pulsar-sdk` re-exports its gameplay-facing derives. The macro crate
generates paths into the SDK without depending on it.

The Game Module uses the SDK's
[ABI export](host-and-game-module.md#engine-sdk) without supplying a type
list. The SDK declares separate `linkme` slices for entities and GameRules.
Each linked derive contributes one entry. Slices belong to their linked
image. The module validates and indexes its entries at initialization, and
uses the same validation for editor discovery. Invalid attributes, duplicate
property keys, and unsupported property kinds produce compile-time
diagnostics. Each entity registration carries its generated ID and its
defining Rust path. Registry construction rejects repeated entity IDs,
including registrations that claim the same path, and reports the ID and
both paths. Duplicate GameRules IDs and multiple default rules also fail
validation. The SDK publishes the registry only after validation succeeds.
The [catalog schema](development-tools.md#gameplay-catalog-json-schema)
defines the order of exported entries independently of linker order.

## Properties and authored records

The initial property kinds are `bool`, `i32`, finite `f32`, `String`, and
`Option<EntityId>` for an optional same-map reference. The descriptor
records the property key, kind, and required or default status. Optional
references default to empty. Other properties require an authored value
or a declared literal default. A map factory constructs a `Default` value
and assigns each marked field from validated data or its schema default.
Map references use `MapEntityId` on disk and resolve to `EntityId` during
loading. Unmarked fields hold private game state. Changing a GameRules type
ID or making an incompatible property change requires a content migration.

See [Map, GameRules, and lifecycle](gameplay-world.md#map-gamerules-and-lifecycle)
for construction and publication of a World from authored records, and
[Map Editor discovery](development-tools.md#map-editor-discovery) for
preservation of unresolved authored data.

## Entity example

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
