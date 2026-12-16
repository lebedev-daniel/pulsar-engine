//! GameRules and entity lifecycle example that draws a rotating mesh asset.

use pulsar_sdk::prelude::*;

pulsar_sdk::export_game_module!();

const TRIANGLE_MESH: &str = "meshes/triangle.json";

#[derive(Default, GameRules)]
#[game_rules(default, tick)]
struct TriangleRules;

impl GameRulesBehavior for TriangleRules {
    fn init(&mut self, ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        let _ = ctx.services().report(
            DiagnosticLevel::Info,
            module_path!(),
            "TriangleRules initialized",
        );
        Ok(())
    }
}

impl TickGameRules for TriangleRules {
    fn tick(&mut self, ctx: &mut TickContext<'_>) {
        if ctx.tick_index() != 0 {
            return;
        }

        // Center the rotation in the clip depth range with the current identity projection.
        let transform = Transform {
            translation: Vec3::new(0.0, 0.0, 0.5),
            ..Transform::IDENTITY
        };
        if let Err(error) = ctx.create(Spinner::default(), transform) {
            let message = error.to_string();
            let _ = ctx
                .services()
                .report(DiagnosticLevel::Error, module_path!(), &message);
        }
    }
}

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
        transform.rotation *= Quat::from_rotation_y(delta);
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
