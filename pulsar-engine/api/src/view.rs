//! Native scene view values shared by the Engine and the SDK.
//!
//! The `render-view` feature exposes these values with Rust layout. The
//! Game Module boundary uses the C-compatible types of the negotiated ABI.

use glam::{Quat, Vec3};

/// A world-space scene view in the engine's right-handed Z-up coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderView {
    /// Camera position in world units.
    pub origin: Vec3,
    /// Rotation from the engine's identity pose, facing +X with +Z up.
    pub orientation: Quat,
    pub projection: Projection,
}

/// Projection parameters for a view. The renderer derives the aspect ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    Perspective {
        /// Vertical field of view in radians, in the range (0, π).
        vertical_fov: f32,
        /// Positive distance to the near plane in world units.
        near: f32,
        /// Distance to the far plane in world units, greater than `near`.
        far: f32,
    },
    Orthographic {
        /// Full vertical extent of the view in world units.
        vertical_size: f32,
        /// Signed distance along the viewing direction to the near plane.
        near: f32,
        /// Signed distance along the viewing direction, greater than `near`.
        far: f32,
    },
}
