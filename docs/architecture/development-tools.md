# Development tools

## Standalone applications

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

The planned Map Editor and Material Editor packages are `pulsar-map-editor`
and `pulsar-material-editor`, with matching directories at the repository
root. Add each directory and package to the root workspace when its
component is implemented. Standalone editors can consume engine libraries
through native Rust interfaces and communicate with the Game Module through
`pulsar-api`. See [System design](system-design.md#workspace) for workspace
boundaries.

## Map Editor discovery

The standalone Map Editor is planned. The SDK already provides
[gameplay catalog discovery](host-and-game-module.md#gameplay-catalog-transport).
The editor loads an independently compiled, trusted Game Module,
negotiates the Engine API, and queries its linked registration metadata
before gameplay initialization. It owns its copy of the metadata and edits
authored records using property descriptors and defaults. Placing an entity
creates a map record with a `MapEntityId`. During gameplay loading the
[World](gameplay-world.md#map-gamerules-and-lifecycle) uses the registered
constructor and gives the resulting instance an `EntityId`. Metadata
discovery and record editing require no gameplay session, game source, or
editor rebuild.

When a map is opened against a different Game Module build, the editor
resolves authored entities by `EntityTypeId` and GameRules by
`GameRulesTypeId`. It marks unknown types and fields as unresolved and
preserves their data when saving. Gameplay loading diagnoses incompatible
records before publishing a World. The editor writes authored values when
it places a record so a later change to a type's default leaves existing
placements intact. See [type identity](gameplay-registration.md#type-identity)
and [properties and authored records](gameplay-registration.md#properties-and-authored-records)
for the registration contract.

The editor follows the
[catalog transport and module lifecycle](host-and-game-module.md#gameplay-catalog-transport)
when querying or unloading a library. A future module reload negotiates a
fresh session and obtains a fresh catalog. State transfer would resolve
persistent IDs against the new World. Behavior-driven previews, if needed,
require a separate lifetime and execution contract.

## Gameplay catalog JSON schema

The JSON schema is versioned independently of the ABI and map format.
Schema 1 has a top-level `schema_version` of `1`, `entities` and `game_rules`
arrays, and `default_game_rules_type_id`. Both arrays are empty when there
are no registrations. The default is either a listed GameRules ID or
`null`. Each entity or GameRules record contains `type_id`, `rust_path`, and
`display_name`. Entity type IDs are sixteen lowercase hex digits without a
prefix. GameRules type IDs are lowercase hyphenated UUIDs. Entities are
ordered by their numeric ID and rules by their UUID bytes.

Each entity has a `properties` array ordered by the UTF-8 bytes of its
keys. Each property contains `key`, `kind`, and the boolean `required`.
Required properties omit `default`. Other properties include `default`,
with `null` representing the empty `entity_reference` default. The other
kinds are `bool`, `i32`, finite `f32`, and `string`, with corresponding JSON
boolean, number, or string defaults. Catalog readers ignore unknown object
fields, report unsupported schema versions, and preserve unknown or
unsupported property kinds and existing authored values as unresolved.
The SDK emits compact JSON with a fixed field order for a linked image.
