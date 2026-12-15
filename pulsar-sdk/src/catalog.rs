use std::borrow::Cow;
use std::fmt;
use std::io::{self, Write};

use serde::{Serialize, Serializer};

use crate::gameplay::properties::{PropertyDefault, PropertyDescriptor, PropertyKind};
use crate::gameplay::registry::{EntityRegistration, GameRulesRegistration, Registry};
use crate::{EntityTypeId, GameRulesTypeId};

const SCHEMA_VERSION: u32 = 1;
pub(crate) const MAX_BUFFER_SIZE: usize = if usize::BITS > 32 {
    u32::MAX as usize
} else {
    isize::MAX as usize
};

pub(crate) fn build() -> Result<Vec<u8>, Cow<'static, [u8]>> {
    let registry = Registry::from_linked_registrations()
        .map_err(|error| diagnostic(format_args!("{error}")))?;
    let catalog = Catalog {
        schema_version: SCHEMA_VERSION,
        entities: registry.entities(),
        game_rules: registry.game_rules(),
        default_game_rules_type_id: registry.default_game_rules().map(CatalogGameRulesId),
    };
    let mut buffer = BoundedBuffer::default();
    serde_json::to_writer(&mut buffer, &catalog).map_err(|error| {
        diagnostic(format_args!(
            "could not serialize gameplay catalog: {error}"
        ))
    })?;
    Ok(buffer.0)
}

fn diagnostic(message: fmt::Arguments<'_>) -> Cow<'static, [u8]> {
    let mut buffer = BoundedBuffer::default();
    match buffer.write_fmt(message) {
        Ok(()) => Cow::Owned(buffer.0),
        Err(_) => Cow::Borrowed(b"gameplay catalog diagnostic could not be formatted"),
    }
}

#[derive(Default)]
struct BoundedBuffer(Vec<u8>);

impl Write for BoundedBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BUFFER_SIZE - self.0.len() {
            return Err(io::Error::other("output exceeds the ABI byte limit"));
        }
        self.0
            .try_reserve(bytes.len())
            .map_err(|_| io::Error::other("could not reserve catalog output storage"))?;
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Serialize)]
struct Catalog<'a> {
    schema_version: u32,
    #[serde(serialize_with = "serialize_entities")]
    entities: &'a [&'static EntityRegistration],
    #[serde(serialize_with = "serialize_game_rules")]
    game_rules: &'a [&'static GameRulesRegistration],
    default_game_rules_type_id: Option<CatalogGameRulesId>,
}

#[derive(Serialize)]
struct CatalogEntity {
    type_id: CatalogEntityId,
    rust_path: &'static str,
    display_name: &'static str,
    #[serde(serialize_with = "serialize_properties")]
    properties: &'static [PropertyDescriptor],
}

#[derive(Serialize)]
struct CatalogGameRules {
    type_id: CatalogGameRulesId,
    rust_path: &'static str,
    display_name: &'static str,
}

#[derive(Serialize)]
struct CatalogProperty {
    key: &'static str,
    kind: &'static str,
    required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    default: Option<CatalogPropertyDefault>,
}

fn serialize_entities<S: Serializer>(
    entities: &[&EntityRegistration],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(entities.iter().map(|entity| CatalogEntity {
        type_id: CatalogEntityId(entity.id),
        rust_path: entity.path,
        display_name: entity.name,
        properties: entity.properties,
    }))
}

fn serialize_game_rules<S: Serializer>(
    game_rules: &[&GameRulesRegistration],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(game_rules.iter().map(|rules| CatalogGameRules {
        type_id: CatalogGameRulesId(rules.id),
        rust_path: rules.path,
        display_name: rules.name,
    }))
}

fn serialize_properties<S: Serializer>(
    properties: &[PropertyDescriptor],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut sorted: Vec<_> = properties.iter().collect();
    sorted.sort_unstable_by_key(|property| property.key);
    serializer.collect_seq(sorted.into_iter().map(|property| CatalogProperty {
        key: property.key,
        kind: match property.kind {
            PropertyKind::Bool => "bool",
            PropertyKind::I32 => "i32",
            PropertyKind::F32 => "f32",
            PropertyKind::String => "string",
            PropertyKind::EntityReference => "entity_reference",
        },
        required: property.default.is_none(),
        default: property.default.map(CatalogPropertyDefault),
    }))
}

struct CatalogEntityId(EntityTypeId);

impl Serialize for CatalogEntityId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{:016x}", self.0.0))
    }
}

struct CatalogGameRulesId(GameRulesTypeId);

impl Serialize for CatalogGameRulesId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

struct CatalogPropertyDefault(PropertyDefault);

impl Serialize for CatalogPropertyDefault {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            PropertyDefault::Bool(value) => serializer.serialize_bool(value),
            PropertyDefault::I32(value) => serializer.serialize_i32(value),
            PropertyDefault::F32(value) if value.is_finite() => serializer.serialize_f32(value),
            PropertyDefault::F32(_) => Err(serde::ser::Error::custom("f32 default must be finite")),
            PropertyDefault::String(value) => serializer.serialize_str(value),
            PropertyDefault::EmptyEntityReference => serializer.serialize_none(),
        }
    }
}
