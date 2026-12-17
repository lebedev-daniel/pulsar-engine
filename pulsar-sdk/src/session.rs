use std::time::Duration;

use pulsar_api::{FrameInfo, MeshDraw, Status};

use crate::gameplay::registry::{GameRulesInstance, Registry};
use crate::{DiagnosticLevel, RenderView, Services, ViewContext, World};

pub(crate) struct FrameTiming {
    frame_index: u64,
    elapsed: Duration,
    delta: Duration,
}

impl From<FrameInfo> for FrameTiming {
    fn from(frame: FrameInfo) -> Self {
        Self {
            frame_index: frame.frame_index,
            elapsed: Duration::from_nanos(frame.elapsed_ns),
            delta: Duration::from_nanos(frame.delta_ns),
        }
    }
}

pub(crate) enum FrameError {
    InvalidTiming,
    MeshRelease,
}

pub(crate) struct ModuleSession {
    world: World,
    game_rules: Option<GameRulesInstance>,
    registry: Registry,
    last_frame: Option<FrameTiming>,
}

impl ModuleSession {
    pub(crate) fn new(services: &mut Services<'_>) -> Result<Self, ()> {
        let registry = Registry::from_linked_registrations().map_err(|error| {
            let _ = services.report(DiagnosticLevel::Error, module_path!(), &error.to_string());
        })?;
        let world = World::new().ok_or_else(|| {
            let _ = services.report(
                DiagnosticLevel::Error,
                module_path!(),
                "World identities exhausted",
            );
        })?;
        Ok(Self {
            world,
            game_rules: None,
            registry,
            last_frame: None,
        })
    }

    pub(crate) fn initialize_game_rules(&mut self, services: &mut Services<'_>) -> Result<(), ()> {
        let Some(registration) = self.registry.default_game_rules_registration() else {
            return Ok(());
        };
        let game_rules = self.game_rules.insert(GameRulesInstance {
            registration,
            value: (registration.construct)(),
        });
        self.world
            .initialize_game_rules(game_rules, services)
            .map_err(|error| {
                let _ = services.report(
                    DiagnosticLevel::Error,
                    registration.path,
                    &error.to_string(),
                );
            })
    }

    pub(crate) fn run_frame(
        &mut self,
        frame: FrameTiming,
        services: &mut Services<'_>,
    ) -> Result<(), FrameError> {
        let valid = match &self.last_frame {
            None => frame.frame_index == 0 && frame.delta.is_zero(),
            Some(previous) => {
                previous.frame_index.checked_add(1) == Some(frame.frame_index)
                    && frame.elapsed.checked_sub(previous.elapsed) == Some(frame.delta)
            }
        };
        if !valid {
            return Err(FrameError::InvalidTiming);
        }

        let step = self.world.step(
            &self.registry,
            self.game_rules.as_mut(),
            frame.frame_index,
            frame.delta,
            services,
        );
        if let Err(error) = step {
            let _ = services.report(
                DiagnosticLevel::Error,
                module_path!(),
                &format!("Could not release an entity mesh claim: {error}"),
            );
            return Err(FrameError::MeshRelease);
        }
        self.last_frame = Some(frame);
        Ok(())
    }

    pub(crate) fn render_view(&self) -> Option<RenderView> {
        let game_rules = self.game_rules.as_ref()?;
        let context = ViewContext { world: &self.world };
        (game_rules.registration.render_view)(game_rules.value.as_ref(), &context)
    }

    pub(crate) fn collect_draws(&self, submit: &mut dyn FnMut(MeshDraw) -> Status) {
        self.world.collect_draws(submit);
    }

    pub(crate) fn cleanup_uncertain(&self) -> bool {
        self.world.cleanup_uncertain()
    }

    pub(crate) fn into_gameplay(self) -> (World, Option<GameRulesInstance>) {
        (self.world, self.game_rules)
    }
}
