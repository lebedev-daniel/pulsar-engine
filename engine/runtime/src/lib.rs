//! Engine subsystem lifecycle for hosts and standalone tools.

pub mod resources;
pub mod vfs;

use std::error::Error;
use std::fmt::Debug;
use std::sync::Arc;

use engine_renderer::{HasDisplayHandle, HasWindowHandle, Renderer};

use crate::resources::ResourceManager;
use crate::vfs::Vfs;

type RuntimeError = Box<dyn Error + Send + Sync>;

/// Owns the subsystems for an active application window.
pub struct EngineRuntime {
    resources: ResourceManager,
    renderer: Renderer,
}

impl EngineRuntime {
    pub fn new(
        window: Arc<impl HasWindowHandle + Send + Sync + 'static>,
        display: impl HasDisplayHandle + Debug + Send + Sync + 'static,
    ) -> Result<Self, RuntimeError> {
        Ok(Self {
            renderer: Renderer::new(window, display)?,
            resources: ResourceManager::new(),
        })
    }

    /// Provides read access to loaded resources.
    pub fn resources(&self) -> &ResourceManager {
        &self.resources
    }

    /// Provides exclusive access to load and unload resources.
    pub fn resources_mut(&mut self) -> &mut ResourceManager {
        &mut self.resources
    }

    /// Provides read access to the Runtime's asset namespace.
    pub fn vfs(&self) -> &Vfs {
        self.resources.vfs()
    }

    /// Provides exclusive access to configure the Runtime's asset mounts.
    pub fn vfs_mut(&mut self) -> &mut Vfs {
        self.resources.vfs_mut()
    }

    /// Updates the window extent in physical pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    /// Renders a frame and calls the host's notification immediately before presentation.
    pub fn render_frame(&mut self, before_present: impl FnMut()) -> Result<(), RuntimeError> {
        self.renderer.render_frame(before_present)
    }
}
