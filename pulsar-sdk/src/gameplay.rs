use std::fmt;

pub(crate) mod properties;
pub(crate) mod registry;
mod world;

pub use glam::{Quat, Vec3};
pub use world::{CommandError, EntityId, InitContext, TickContext, World};

/// Persistent identity of a registered entity type.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntityTypeId(pub u64);

/// Persistent identity of a map asset.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MapId(u64);

/// Persistent identity of an authored entity within its map.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MapEntityId(u64);

/// Position, orientation, and scale of a live entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
}

/// Type identity supplied by `#[derive(Entity)]`.
pub trait Entity: 'static {
    const TYPE_ID: EntityTypeId;
}

/// Initialization behavior for an entity.
pub trait EntityBehavior: Entity {
    fn init(&mut self, _ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        Ok(())
    }
}

/// Per-step behavior selected by `#[entity(tick)]`.
pub trait TickEntity: EntityBehavior {
    fn tick(&mut self, ctx: &mut TickContext<'_>);
}

/// A gameplay value could not be initialized.
#[derive(Debug)]
pub struct InitError(String);

impl InitError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for InitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for InitError {}

#[doc(hidden)]
pub const fn entity_type_id(path: &str) -> EntityTypeId {
    let bytes = path.as_bytes();
    let mut hash = 0xcbf29ce484222325_u64;
    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u64;
        hash = hash.wrapping_mul(0x100000001b3);
        index += 1;
    }
    EntityTypeId(hash)
}
