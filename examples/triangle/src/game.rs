//! GameRules selects the view of a rotating mesh from a Player's Camera.

use std::f32::consts::FRAC_PI_2;

use pulsar_sdk::prelude::*;

pulsar_sdk::export_game_module!();

const TRIANGLE_MESH: &str = "meshes/triangle.json";

#[derive(Default, GameRules)]
#[game_rules(default, tick)]
struct TriangleRules {
    player: Option<EntityId>,
}

impl GameRulesBehavior for TriangleRules {
    fn init(&mut self, ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        let _ = ctx.services().report(
            DiagnosticLevel::Info,
            module_path!(),
            "TriangleRules initialized",
        );
        Ok(())
    }

    fn render_view(&self, ctx: &ViewContext<'_>) -> Option<RenderView> {
        let player_id = self.player?;
        let world = ctx.world();
        let player = world.get::<Player>(player_id)?;
        Some(player.camera.render_view(world.transform(player_id)?))
    }
}

impl TickGameRules for TriangleRules {
    fn tick(&mut self, ctx: &mut TickContext<'_>) {
        if ctx.tick_index() != 0 {
            if self.player.is_none() {
                // Creation assigns the Player's handle at the end of the first step.
                let world = ctx.world();
                self.player = world
                    .entities()
                    .find(|&id| world.entity_type(id) == Some(Player::TYPE_ID));
            }
            return;
        }

        // Stand the mesh upright with its front facing the Player's view.
        let spinner_transform = Transform {
            rotation: Quat::from_rotation_z(-FRAC_PI_2) * Quat::from_rotation_x(FRAC_PI_2),
            ..Transform::IDENTITY
        };
        let queued = ctx
            .create(Player::default(), Transform::IDENTITY)
            .and_then(|()| ctx.create(Spinner::default(), spinner_transform));
        if let Err(error) = queued {
            let message = error.to_string();
            let _ = ctx
                .services()
                .report(DiagnosticLevel::Error, module_path!(), &message);
        }
    }
}

#[derive(Entity)]
struct Player {
    camera: Camera,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            camera: Camera {
                local_offset: Vec3::new(-2.5, 0.0, 0.0),
                local_rotation: Quat::IDENTITY,
                projection: Projection::Perspective {
                    vertical_fov: 60.0_f32.to_radians(),
                    near: 0.1,
                    far: 100.0,
                },
            },
        }
    }
}

impl EntityBehavior for Player {}

#[derive(Default, Entity)]
#[entity(tick)]
struct Spinner {
    mesh: Option<MeshHandle>,
    has_ticked: bool,
}

impl EntityBehavior for Spinner {
    fn init(&mut self, ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        let services = ctx.services();
        let mesh = services.load_mesh(TRIANGLE_MESH).map_err(|error| {
            InitError::new(format!("Could not load mesh {TRIANGLE_MESH:?} ({error})"))
        })?;
        self.mesh = Some(mesh);
        let message = format!("Spinner loaded mesh {TRIANGLE_MESH:?}");
        let _ = services.report(DiagnosticLevel::Info, module_path!(), &message);
        Ok(())
    }
}

impl TickEntity for Spinner {
    fn tick(&mut self, ctx: &mut TickContext<'_>) {
        let (Some(mesh), Some(id)) = (self.mesh, ctx.entity_id()) else {
            return;
        };
        let delta = ctx.delta().as_secs_f32();
        let Some(transform) = ctx.world_mut().transform_mut(id) else {
            return;
        };
        transform.rotation = Quat::from_rotation_z(delta) * transform.rotation;
        let transform = *transform;

        let services = ctx.services();
        if let Err(error) = services.draw_mesh(mesh, transform) {
            let message = format!("Could not draw mesh {TRIANGLE_MESH:?} ({error})");
            let _ = services.report(DiagnosticLevel::Error, module_path!(), &message);
        } else if !self.has_ticked {
            let _ = services.report(DiagnosticLevel::Info, module_path!(), "Spinner ticked");
            self.has_ticked = true;
        }
    }
}
