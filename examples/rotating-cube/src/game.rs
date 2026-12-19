//! A colored cube that rotates around a diagonal axis in a fixed view.

use pulsar_sdk::prelude::*;

pulsar_sdk::export_game_module!();

const CUBE_MESH: &str = "meshes/cube.json";
const ROTATION_SPEED_RADIANS_PER_SECOND: f32 = 1.2;

#[derive(Default, GameRules)]
#[game_rules(default, tick)]
struct CubeRules;

impl GameRulesBehavior for CubeRules {
    fn render_view(&self, _: &ViewContext<'_>) -> Option<RenderView> {
        Some(RenderView {
            origin: Vec3::new(-3.2, 0.0, 0.0),
            orientation: Quat::IDENTITY,
            projection: Projection::Perspective {
                vertical_fov: 50.0_f32.to_radians(),
                near: 0.1,
                far: 100.0,
            },
        })
    }
}

impl TickGameRules for CubeRules {
    fn tick(&mut self, ctx: &mut TickContext<'_>) {
        if ctx.tick_index() != 0 {
            return;
        }

        // Start with three faces visible.
        let transform = Transform {
            rotation: Quat::from_rotation_z(0.4) * Quat::from_rotation_y(0.3),
            ..Transform::IDENTITY
        };
        if let Err(error) = ctx.create(RotatingCube, transform) {
            let message = error.to_string();
            let _ = ctx
                .services()
                .report(DiagnosticLevel::Error, module_path!(), &message);
        }
    }
}

#[derive(Default, Entity)]
#[entity(tick)]
struct RotatingCube;

impl EntityBehavior for RotatingCube {
    fn init(&mut self, ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        let mesh = ctx.services().load_mesh(CUBE_MESH).map_err(|error| {
            InitError::new(format!("Could not load mesh {CUBE_MESH:?} ({error})"))
        })?;
        if let Err(mesh) = ctx.assign_mesh(mesh) {
            ctx.services().release_mesh(mesh).map_err(|(_, error)| {
                InitError::new(format!("Could not release mesh {CUBE_MESH:?} ({error})"))
            })?;
            return Err(InitError::new("Could not assign the cube mesh"));
        }
        Ok(())
    }
}

impl TickEntity for RotatingCube {
    fn tick(&mut self, ctx: &mut TickContext<'_>) {
        let Some(id) = ctx.entity_id() else {
            return;
        };
        let angle = ROTATION_SPEED_RADIANS_PER_SECOND * ctx.delta().as_secs_f32();
        let Some(transform) = ctx.world_mut().transform_mut(id) else {
            return;
        };
        let axis = Vec3::ONE.normalize();
        transform.rotation = (Quat::from_axis_angle(axis, angle) * transform.rotation).normalize();
    }
}
