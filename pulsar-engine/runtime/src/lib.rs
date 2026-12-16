//! Engine subsystem lifecycle for hosts and standalone tools.

pub mod logging;
pub mod resources;
pub mod vfs;

use std::collections::{HashMap, hash_map::Entry};
use std::error::Error;
use std::fmt::Debug;
use std::io;
use std::path::Path;
use std::sync::Arc;

pub use pulsar_renderer::{DrawCommand, Mat4, MeshHandle};
use pulsar_renderer::{HasDisplayHandle, HasWindowHandle, Renderer};

use crate::resources::{MeshResource, ResourceHandle, ResourceManager, ShaderSource};
use crate::vfs::Vfs;

type RuntimeError = Box<dyn Error + Send + Sync>;

// Preserve the historical log target for existing filters.
const LOG_TARGET: &str = "engine_runtime";

/// Owns the subsystems for an active application window.
pub struct EngineRuntime {
    resources: ResourceManager,
    renderer: Renderer,
    mesh_claims: HashMap<MeshHandle, MeshClaims>,
}

struct MeshClaims {
    resource: ResourceHandle<MeshResource>,
    count: usize,
}

impl EngineRuntime {
    /// Mounts `content/` under `application_root` before initializing the Renderer.
    pub fn new(
        window: Arc<impl HasWindowHandle + Send + Sync + 'static>,
        display: impl HasDisplayHandle + Debug + Send + Sync + 'static,
        application_root: &Path,
    ) -> Result<Self, RuntimeError> {
        let content_root = application_root.join("content");
        let mut resources = ResourceManager::new();
        resources
            .vfs_mut()
            .mount_directory(&content_root)
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("Could not mount content directory {content_root:?}: {error}"),
                )
            })?;
        log::info!(target: LOG_TARGET, "Mounted content directory {}", content_root.display());

        let renderer = Renderer::new(window, display, |path| {
            let handle = resources.load::<ShaderSource>(path)?;
            let source = resources
                .get(handle)
                .ok_or_else(|| format!("Loaded shader {path:?} is unavailable"))?;
            Ok(source.as_str().to_owned())
        })?;

        Ok(Self {
            resources,
            renderer,
            mesh_claims: HashMap::new(),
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

    /// Loads a mesh by logical asset path and acquires one claim on it.
    ///
    /// Calls for the same exact path share a handle and its geometry. Match
    /// each successful load with one release. Copying a handle adds no claim.
    /// A read, decode, or upload failure leaves the path available for retry.
    pub fn load_mesh(&mut self, path: &str) -> Result<MeshHandle, RuntimeError> {
        let asset = self.resources.load::<MeshResource>(path)?;
        let resource = self
            .resources
            .get_mut(asset)
            .expect("A loaded mesh resource must resolve");
        let (vertices, indices) = match resource {
            MeshResource::Decoded { vertices, indices } => (vertices, indices),
            MeshResource::Resident(mesh) => {
                let claims = self
                    .mesh_claims
                    .get_mut(mesh)
                    .ok_or("Cached mesh has no claims in this Runtime")?;
                claims.count = claims
                    .count
                    .checked_add(1)
                    .ok_or("Mesh claim count exhausted")?;
                return Ok(*mesh);
            }
        };

        let mesh = match self
            .mesh_claims
            .try_reserve(1)
            .map_err(RuntimeError::from)
            .and_then(|()| self.renderer.create_mesh(vertices, indices))
        {
            Ok(mesh) => mesh,
            Err(error) => {
                self.resources.unload(asset);
                return Err(format!("Could not load mesh {path:?}: {error}").into());
            }
        };
        *resource = MeshResource::Resident(mesh);
        self.mesh_claims.insert(
            mesh,
            MeshClaims {
                resource: asset,
                count: 1,
            },
        );
        Ok(mesh)
    }

    /// Releases one claim between frames and returns whether the handle was live.
    ///
    /// The last release unloads the cached resource and invalidates the handle.
    pub fn release_mesh(&mut self, mesh: MeshHandle) -> bool {
        let Entry::Occupied(mut entry) = self.mesh_claims.entry(mesh) else {
            return false;
        };
        let claims = entry.get_mut();
        claims.count -= 1;
        if claims.count == 0 {
            let claims = entry.remove();
            self.resources.unload(claims.resource);
            self.renderer.release_mesh(mesh);
        }
        true
    }

    /// Updates the window extent in physical pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    /// Renders a frame and calls the host's notification immediately before presentation.
    pub fn render_frame(&mut self, before_present: impl FnMut()) -> Result<(), RuntimeError> {
        self.renderer.render_frame(before_present)
    }

    /// Renders the supplied draws and calls the notification just before presentation.
    pub fn render_frame_with_draws(
        &mut self,
        draws: &[DrawCommand],
        before_present: impl FnMut(),
    ) -> Result<(), RuntimeError> {
        self.renderer.render_frame_with_draws(draws, before_present)
    }
}

#[cfg(test)]
mod test_support {
    use std::fs;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIRECTORY_ID: AtomicU64 = AtomicU64::new(0);

    pub(crate) struct TestDirectory(PathBuf);

    impl TestDirectory {
        pub(crate) fn new() -> Self {
            let temp_dir = std::env::temp_dir();
            let process_id = std::process::id();

            loop {
                let id = NEXT_DIRECTORY_ID.fetch_add(1, Ordering::Relaxed);
                let path = temp_dir.join(format!("pulsar-engine-tests-{process_id}-{id}"));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("Could not create {}: {error}", path.display()),
                }
            }
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
