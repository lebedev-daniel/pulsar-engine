use std::f32::consts::PI;

use glam::camera::rh::{proj::directx, view::look_to_mat4};
use glam::{Mat4, Quat, Vec3, Vec4};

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

pub(super) fn view_projection(
    view: &RenderView,
    viewport_width: u32,
    viewport_height: u32,
) -> Result<Mat4, &'static str> {
    if viewport_width == 0 || viewport_height == 0 {
        return Err("viewport dimensions must be positive");
    }
    let aspect_ratio = viewport_width as f32 / viewport_height as f32;
    if !aspect_ratio.is_finite() || aspect_ratio <= 0.0 {
        return Err("viewport aspect ratio must be finite and positive");
    }
    if !view.origin.is_finite() {
        return Err("origin must be finite");
    }

    let rotation = Vec4::from(view.orientation);
    let max_component = rotation.abs().max_element();
    if !rotation.is_finite() || max_component == 0.0 {
        return Err("orientation must be a finite, nonzero quaternion");
    }
    // Scale first so that computing the quaternion's length stays in range.
    let orientation = Quat::from_vec4((rotation / max_component).normalize());
    let world_to_view = look_to_mat4(view.origin, orientation * Vec3::X, orientation * Vec3::Z);
    let projection = view.projection.matrix(aspect_ratio)?;
    let view_projection = projection * world_to_view;
    if !view_projection.is_finite() {
        return Err("view-projection matrix must be finite");
    }
    Ok(view_projection)
}

impl Projection {
    fn matrix(self, aspect_ratio: f32) -> Result<Mat4, &'static str> {
        let projection = match self {
            Self::Perspective {
                vertical_fov,
                near,
                far,
            } => {
                if !(0.0 < vertical_fov && vertical_fov < PI) {
                    return Err("perspective vertical field of view must be between 0 and π");
                }
                if !(near.is_finite() && far.is_finite() && 0.0 < near && near < far) {
                    return Err(
                        "perspective planes must be finite and ordered with a positive near plane",
                    );
                }
                directx::perspective(vertical_fov, aspect_ratio, near, far)
            }
            Self::Orthographic {
                vertical_size,
                near,
                far,
            } => {
                if !(vertical_size.is_finite() && vertical_size > 0.0) {
                    return Err("orthographic vertical size must be finite and positive");
                }
                if !(near.is_finite() && far.is_finite() && near < far) {
                    return Err("orthographic planes must be finite and ordered");
                }
                let half_height = vertical_size * 0.5;
                let half_width = half_height * aspect_ratio;
                if half_height == 0.0 || half_width == 0.0 || !half_width.is_finite() {
                    return Err("orthographic viewport extents exceed the projection range");
                }
                directx::orthographic(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    near,
                    far,
                )
            }
        };
        if !projection.is_finite()
            || projection.x_axis.x <= 0.0
            || projection.y_axis.y <= 0.0
            || projection.z_axis.z >= 0.0
        {
            return Err("projection matrix must be finite and nondegenerate");
        }
        Ok(projection)
    }
}
