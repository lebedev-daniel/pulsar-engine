//! Engine subsystem lifecycle for hosts and standalone tools.

pub mod vfs;

use std::error::Error;
use std::fmt::Debug;
use std::sync::Arc;

use engine_renderer::{HasDisplayHandle, HasWindowHandle, Renderer};

use crate::vfs::Vfs;

type RuntimeError = Box<dyn Error + Send + Sync>;

/// Owns the subsystems for an active application window.
pub struct EngineRuntime {
    renderer: Renderer,
    vfs: Vfs,
}

impl EngineRuntime {
    pub fn new(
        window: Arc<impl HasWindowHandle + Send + Sync + 'static>,
        display: impl HasDisplayHandle + Debug + Send + Sync + 'static,
    ) -> Result<Self, RuntimeError> {
        Ok(Self {
            renderer: Renderer::new(window, display)?,
            vfs: Vfs::new(),
        })
    }

    /// Provides read access to the Runtime's asset namespace.
    pub fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// Provides exclusive access to configure the Runtime's asset mounts.
    pub fn vfs_mut(&mut self) -> &mut Vfs {
        &mut self.vfs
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
