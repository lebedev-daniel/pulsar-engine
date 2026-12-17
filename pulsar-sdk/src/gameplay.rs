use std::fmt;

use crate::RenderView;

pub(crate) mod properties;
pub(crate) mod registry;
mod world;

pub use glam::{Quat, Vec3};
pub use world::{CommandError, DrawContext, EntityId, InitContext, TickContext, World};

/// Persistent identity of a registered entity type.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntityTypeId(pub u64);

/// Persistent identity of a registered GameRules type, stored in UUID byte order.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct GameRulesTypeId(pub [u8; 16]);

impl fmt::Display for GameRulesTypeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let uuid = u128::from_be_bytes(self.0);
        write!(
            formatter,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            (uuid >> 96) as u32,
            (uuid >> 80) as u16,
            (uuid >> 64) as u16,
            (uuid >> 48) as u16,
            uuid & 0x0000_ffff_ffff_ffff
        )
    }
}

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

/// Type identity supplied by `#[derive(GameRules)]`.
pub trait GameRules: 'static {
    const TYPE_ID: GameRulesTypeId;
}

/// Initialization and rendering behavior for an entity.
pub trait EntityBehavior: Entity {
    fn init(&mut self, _ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        Ok(())
    }

    /// Collects render instances from committed state for the current frame.
    ///
    /// The default collects the assigned mesh, if present, with the entity's
    /// world transform and skips invalid instances. An override may call
    /// `ctx.draw_assigned_mesh()` and collect additional instances. Draw
    /// callbacks must leave simulation state intact, including state accessible
    /// through interior mutability.
    fn draw(&self, ctx: &mut DrawContext<'_>) {
        let _ = ctx.draw_assigned_mesh();
    }
}

/// Per-step behavior selected by `#[entity(tick)]`.
pub trait TickEntity: EntityBehavior {
    fn tick(&mut self, ctx: &mut TickContext<'_>);
}

/// Initialization and view selection behavior for a World's GameRules.
pub trait GameRulesBehavior: GameRules {
    fn init(&mut self, _ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        Ok(())
    }

    /// Selects the game's view from the World state for the current render frame.
    fn render_view(&self, _ctx: &ViewContext<'_>) -> Option<RenderView> {
        None
    }
}

/// Read-only access to the World after simulation updates for a render frame.
pub struct ViewContext<'a> {
    pub(crate) world: &'a World,
}

impl ViewContext<'_> {
    pub fn world(&self) -> &World {
        self.world
    }
}

/// Per-step behavior selected by `#[game_rules(tick)]`.
pub trait TickGameRules: GameRulesBehavior {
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

#[doc(hidden)]
pub const fn game_rules_type_id(path: &str) -> GameRulesTypeId {
    let bytes = path.as_bytes();
    let mut hash = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128;
    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u128;
        hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        index += 1;
    }

    let mut id = hash.to_be_bytes();
    id[6] = (id[6] & 0x0f) | 0x80; // UUID version 8.
    id[8] = (id[8] & 0x3f) | 0x80; // RFC 9562 variant.
    GameRulesTypeId(id)
}
