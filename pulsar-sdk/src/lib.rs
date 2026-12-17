//! Rust SDK for developing a Pulsar Engine Game Module.
//!
//! The Game Module's Cargo library target uses `crate-type = ["cdylib"]`.
//! Declare its ABI entry point once at the crate root.
//!
//! ```ignore
//! pulsar_sdk::export_game_module!();
//! ```
//!
//! The SDK owns the module session and borrows the Host's [`Services`] during
//! initialization, simulation, and shutdown. Derive [`Entity`](derive@Entity)
//! for module-scope structs to register their type. Implement [`EntityBehavior`]
//! to provide initialization and customize frame extraction. A module can
//! register default [`GameRules`](derive@GameRules) to run World-wide behavior,
//! including creating the first entities.

mod abi;
mod camera;
mod catalog;
mod gameplay;
mod services;
mod session;

pub use camera::Camera;
pub use gameplay::{
    CommandError, DrawContext, Entity, EntityBehavior, EntityId, EntityTypeId, GameRules,
    GameRulesBehavior, GameRulesTypeId, InitContext, InitError, MapEntityId, MapId, Quat,
    TickContext, TickEntity, TickGameRules, Transform, Vec3, ViewContext, World,
};
pub use pulsar_api::view::{Projection, RenderView};
pub use pulsar_sdk_macros::{Entity, GameRules};
pub use services::{DiagnosticLevel, MeshError, MeshHandle, ServiceError, Services};

/// Types and derives used by Game Module gameplay code.
pub mod prelude {
    pub use crate::{
        Camera, CommandError, DiagnosticLevel, DrawContext, Entity, EntityBehavior, EntityId,
        EntityTypeId, GameRules, GameRulesBehavior, GameRulesTypeId, InitContext, InitError,
        MapEntityId, MapId, MeshError, MeshHandle, Projection, Quat, RenderView, ServiceError,
        Services, TickContext, TickEntity, TickGameRules, Transform, Vec3, ViewContext, World,
    };
}

/// Exports the ABI major 3 entry point from the Game Module's `cdylib`.
///
/// Invoke once at the library crate root. The name `pulsar_game_module_v3` is
/// reserved for this entry point in the linked Game Module. Keep the symbol
/// visible in the final library when customizing linker settings.
#[macro_export]
macro_rules! export_game_module {
    () => {
        /// Engine Host entry point for Game Module ABI major 3.
        ///
        /// # Safety
        /// For a non-null, aligned output pointer with sufficient advertised
        /// capacity, the caller must provide exclusively writable storage for
        /// the advertised number of bytes.
        // SAFETY: The Game Module reserves this symbol for its single entry point.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn pulsar_game_module_v3(
            min_minor: u32,
            max_minor: u32,
            out_descriptor: *mut $crate::__private::GameModuleDescriptor,
            out_descriptor_size: u32,
        ) -> $crate::__private::Status {
            // SAFETY: The Engine Host supplies the descriptor buffer under the
            // same contract as the SDK discovery adapter.
            unsafe {
                $crate::__private::discover_v3(
                    min_minor,
                    max_minor,
                    out_descriptor,
                    out_descriptor_size,
                )
            }
        }
    };
}

#[doc(hidden)]
pub mod __private {
    pub use crate::abi::discover_v3;
    pub use crate::gameplay::properties::{
        PropertyDefault, PropertyDescriptor, PropertyError, PropertyValues, finish_properties,
    };
    pub use crate::gameplay::registry::{
        ENTITY_REGISTRATIONS, EntityRegistration, GAME_RULES_REGISTRATIONS, GameRulesRegistration,
        construct_game_rules, draw_entity, init_entity, init_game_rules, render_view, tick_entity,
        tick_game_rules,
    };
    pub use crate::gameplay::{entity_type_id, game_rules_type_id};
    pub use linkme;
    pub use pulsar_api::{GameModuleDescriptor, Status};
}
