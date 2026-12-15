//! GameRules and entity lifecycle example alongside the renderer's triangle.

use pulsar_sdk::prelude::*;

pulsar_sdk::export_game_module!();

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
        if ctx.tick_index() == 0
            && let Err(error) = ctx.create(Spinner::default(), Transform::IDENTITY)
        {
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
    has_ticked: bool,
}

impl EntityBehavior for Spinner {
    fn init(&mut self, ctx: &mut InitContext<'_>) -> Result<(), InitError> {
        let _ = ctx
            .services()
            .report(DiagnosticLevel::Info, module_path!(), "Spinner initialized");
        Ok(())
    }
}

impl TickEntity for Spinner {
    fn tick(&mut self, ctx: &mut TickContext<'_>) {
        let delta = ctx.delta().as_secs_f32();
        if let Some(id) = ctx.entity_id()
            && let Some(transform) = ctx.world_mut().transform_mut(id)
        {
            transform.rotation *= Quat::from_rotation_y(delta);
        }

        if !self.has_ticked {
            let _ = ctx
                .services()
                .report(DiagnosticLevel::Info, module_path!(), "Spinner ticked");
            self.has_ticked = true;
        }
    }
}
