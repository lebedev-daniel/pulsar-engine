use glam::{DQuat, Quat, Vec3};

use crate::{Projection, RenderView, Transform};

/// A composable camera pose and projection relative to an owner's rigid pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Positional offset in the owner's local coordinates, in world units.
    pub local_offset: Vec3,
    /// Rotation relative to the owner's orientation.
    pub local_rotation: Quat,
    pub projection: Projection,
}

impl Camera {
    /// Composes this camera with the owner's translation and rotation to produce a world-space view.
    ///
    /// The owner's scale has no effect. A zero or non-finite quaternion
    /// produces an invalid view orientation for the Renderer to reject.
    pub fn render_view(&self, owner: &Transform) -> RenderView {
        let (origin, orientation) = match unit_rotation(owner.rotation) {
            Some(owner_rotation) => {
                // Compose in f64 so intermediate values stay in range for f32 positions.
                let origin =
                    owner.translation.as_dvec3() + owner_rotation * self.local_offset.as_dvec3();
                let orientation = unit_rotation(self.local_rotation)
                    .map_or(Quat::NAN, |local| (owner_rotation * local).as_quat());
                (origin.as_vec3(), orientation)
            }
            None => (owner.translation, Quat::NAN),
        };
        RenderView {
            origin,
            orientation,
            projection: self.projection,
        }
    }
}

fn unit_rotation(rotation: Quat) -> Option<DQuat> {
    // Squaring finite f32 components in f64 keeps their magnitudes in range.
    let rotation = rotation.as_dquat();
    let length = rotation.length();
    if length.is_finite() && length > 0.0 {
        Some(rotation / length)
    } else {
        None
    }
}
