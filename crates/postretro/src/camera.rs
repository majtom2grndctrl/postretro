// Camera state plus render-eye, view, and projection assembly.
// See: context/lib/rendering_pipeline.md §11

use glam::{Mat4, Vec3};

/// Horizontal field of view in radians (100 degrees).
/// Pinned by level-compiler's reflection-probe exclusion tests: a change re-keys
/// every fluid map's probe capture.
pub const HFOV: f32 = 100.0 * std::f32::consts::PI / 180.0;
/// Shared horizontal-FOV presentation band, in degrees. Capture validates its
/// authored scene FOV against the same public capability band.
pub const MIN_FOV_DEG: f32 = 60.0;
pub const MAX_FOV_DEG: f32 = 130.0;

// The renderer's fog pass duplicates these values (`RENDERER_NEAR_CLIP` /
// `RENDERER_FAR_CLIP` in the renderer crate) — keep both in sync.
pub const NEAR: f32 = 0.1;
pub const FAR: f32 = 4096.0;

/// Maximum pitch angle in degrees from horizontal. An authored look past it is
/// refused ([`validate_look`]), never clamped.
pub(crate) const PITCH_LIMIT_DEG: f32 = 89.0;
/// [`PITCH_LIMIT_DEG`] in radians.
/// Camera-route playback refuses a pose past it rather than let this clamp it.
pub(crate) const PITCH_LIMIT: f32 = PITCH_LIMIT_DEG * std::f32::consts::PI / 180.0;

/// Base movement speed in meters per second (1 unit = 1 meter).
/// Quake's 320 units/sec was in inches, which is ~8 m/s; using 7 m/s here.
pub const MOVE_SPEED: f32 = 7.0;

pub const SPRINT_MULTIPLIER: f32 = 2.0;

/// An authored look no camera can take. Each message opens with the JSON key at
/// fault; the caller adds where it stands.
#[cfg(any(feature = "observability", feature = "capture", feature = "dev-tools"))]
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub(crate) enum LookError {
    #[error("yaw_deg must be finite, got {value}")]
    NonFiniteYaw { value: f32 },
    #[error("pitch_deg must be between -{PITCH_LIMIT_DEG} and {PITCH_LIMIT_DEG}, got {value}")]
    PitchOutOfRange { value: f32 },
}

/// Holds an authored yaw and pitch, in degrees, to what a camera can take.
#[cfg(any(feature = "observability", feature = "capture", feature = "dev-tools"))]
pub(crate) fn validate_look(yaw_deg: f32, pitch_deg: f32) -> Result<(), LookError> {
    if !yaw_deg.is_finite() {
        return Err(LookError::NonFiniteYaw { value: yaw_deg });
    }
    if !(-PITCH_LIMIT_DEG..=PITCH_LIMIT_DEG).contains(&pitch_deg) {
        return Err(LookError::PitchOutOfRange { value: pitch_deg });
    }
    Ok(())
}

/// Camera values assembled from one interpolated position and one set of
/// render-only view effects. Consumers must use both fields together so
/// visibility and GPU rendering share the same eye.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RenderCamera {
    pub(crate) eye_position: Vec3,
    /// Unit look direction, including render-rate view-feel angles. The audio
    /// listener faces this way, so sound pans with what the player sees.
    pub(crate) forward: Vec3,
    /// World-to-camera transform paired with `view_projection`. Viewmodel
    /// assembly uses its inverse to keep model/shading positions in world space
    /// while the renderer applies a dedicated tight projection.
    pub(crate) view_matrix: Mat4,
    pub(crate) view_projection: Mat4,
}

impl RenderCamera {
    /// Assemble the effective eye and matrix used by the entire render stage,
    /// at the engine's base horizontal FOV ([`HFOV`]).
    pub(crate) fn new(
        position: Vec3,
        aspect: f32,
        yaw: f32,
        pitch: f32,
        roll: f32,
        eye_offset: Vec3,
        fov_offset_degrees: f32,
    ) -> Self {
        Self::with_base_hfov(
            position,
            aspect,
            yaw,
            pitch,
            roll,
            eye_offset,
            fov_offset_degrees,
            HFOV,
        )
    }

    /// [`Self::new`] at another base horizontal FOV, in radians: a camera
    /// route's projection. A view-feel FOV offset adds to it and clamps to
    /// the presentation band; the base itself is never clamped here, so a
    /// caller validates it against [`MIN_FOV_DEG`]..=[`MAX_FOV_DEG`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn with_base_hfov(
        position: Vec3,
        aspect: f32,
        yaw: f32,
        pitch: f32,
        roll: f32,
        eye_offset: Vec3,
        fov_offset_degrees: f32,
        base_hfov: f32,
    ) -> Self {
        let eye_position = effective_eye_position(position, eye_offset);
        // Aim is clamped already; view-feel pitch on top of it (impulses, a
        // held state pose) must not carry the view past vertical, where the
        // look-at basis flips. An in-range pitch passes unchanged.
        let pitch = pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
        let forward = look_direction(yaw, pitch);
        let view = render_view_matrix(position, forward, roll, eye_offset);

        // Clamp aspect to avoid degenerate projection (near-zero aspect produces
        // vfov near PI, which makes tan(vfov/2) explode).
        let safe_aspect = aspect.max(0.1);
        // Preserve the prior projection bit-for-bit when no FOV effect is active:
        // reusing the base avoids an otherwise harmless add/clamp rounding change.
        let hfov = if fov_offset_degrees == 0.0 {
            base_hfov
        } else {
            (base_hfov + fov_offset_degrees.to_radians())
                .clamp(MIN_FOV_DEG.to_radians(), MAX_FOV_DEG.to_radians())
        };
        let vfov = 2.0 * ((hfov / 2.0).tan() / safe_aspect).atan();
        let projection = glam::camera::rh::proj::directx::perspective(vfov, safe_aspect, NEAR, FAR);

        Self {
            eye_position,
            forward,
            view_matrix: view,
            view_projection: projection * view,
        }
    }
}

/// Effective camera origin for render-stage consumers. View-feel offsets must
/// move visibility, lighting, and the view matrix together.
fn effective_eye_position(position: Vec3, eye_offset: Vec3) -> Vec3 {
    if eye_offset == Vec3::ZERO {
        position
    } else {
        position + eye_offset
    }
}

/// Unit look direction for a yaw (zero faces -Z) and pitch (positive looks up).
fn look_direction(yaw: f32, pitch: f32) -> Vec3 {
    Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    )
}

/// Build a render view matrix from an interpolated position and render-rate
/// look direction, including optional roll and world-space eye translation.
fn render_view_matrix(position: Vec3, look_dir: Vec3, roll: f32, eye_offset: Vec3) -> Mat4 {
    // Keep the no-effect path bit-identical to the pre-view-feel matrix.
    if roll == 0.0 && eye_offset == Vec3::ZERO {
        return glam::camera::rh::view::look_at_mat4(position, position + look_dir, Vec3::Y);
    }

    let up = glam::Quat::from_axis_angle(look_dir, roll) * Vec3::Y;
    let eye = effective_eye_position(position, eye_offset);
    glam::camera::rh::view::look_at_mat4(eye, eye + look_dir, up)
}

/// Free-fly camera with Euler angle orientation and perspective projection.
pub struct Camera {
    pub position: Vec3,
    /// Yaw angle in radians (rotation around world Y axis). Zero faces -Z.
    pub yaw: f32,
    /// Pitch angle in radians (rotation around camera local X axis).
    /// Positive looks up, negative looks down.
    pub pitch: f32,
    /// Scene-extent aspect ratio (width / height), set each frame by
    /// `App::commit_render_extents`.
    aspect: f32,
}

impl Camera {
    /// Create a new camera at the given position with initial orientation.
    pub fn new(position: Vec3, yaw: f32, pitch: f32) -> Self {
        Self {
            position,
            yaw,
            pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
            aspect: 16.0 / 9.0,
        }
    }

    /// Update the aspect ratio from the committed scene extent, not the window
    /// or surface size. Skips zero-sized dimensions.
    pub fn update_aspect(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.aspect = width as f32 / height as f32;
        }
    }

    /// Current aspect ratio, for use by interpolation rendering.
    pub fn aspect(&self) -> f32 {
        self.aspect
    }

    /// Apply yaw and pitch deltas from mouse input. Pitch is clamped to +/- 89 degrees.
    pub fn rotate(&mut self, yaw_delta: f32, pitch_delta: f32) {
        self.yaw += yaw_delta;
        self.pitch = (self.pitch + pitch_delta).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Yaw-only forward vector in the XZ plane (no pitch component).
    /// Looking down doesn't slow forward movement.
    pub fn forward(&self) -> Vec3 {
        Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos())
    }

    pub fn right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin())
    }

    #[allow(dead_code)]
    pub(crate) fn aim_ray(&self) -> (Vec3, Vec3) {
        let direction = Vec3::new(
            -self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            -self.yaw.cos() * self.pitch.cos(),
        )
        .normalize();
        (self.position, direction)
    }

    /// Combined view-projection matrix for the free-fly camera.
    #[cfg(test)]
    pub fn view_projection(&self) -> Mat4 {
        let view = self.view_matrix();
        let projection = self.projection_matrix();
        projection * view
    }

    #[cfg(test)]
    fn view_matrix(&self) -> Mat4 {
        let (origin, direction) = self.aim_ray();
        let target = origin + direction;
        glam::camera::rh::view::look_at_mat4(origin, target, Vec3::Y)
    }

    #[cfg(test)]
    fn projection_matrix(&self) -> Mat4 {
        let vfov = 2.0 * ((HFOV / 2.0).tan() / self.aspect.max(0.001)).atan();
        glam::camera::rh::proj::directx::perspective(vfov, self.aspect, NEAR, FAR)
    }
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    const EPSILON: f32 = 1e-5;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < EPSILON
    }

    fn assert_vec3_approx(actual: Vec3, expected: Vec3) {
        assert!(
            approx_eq(actual.x, expected.x)
                && approx_eq(actual.y, expected.y)
                && approx_eq(actual.z, expected.z),
            "expected ({:.5}, {:.5}, {:.5}), got ({:.5}, {:.5}, {:.5})",
            expected.x,
            expected.y,
            expected.z,
            actual.x,
            actual.y,
            actual.z,
        );
    }

    // -- Construction --

    #[test]
    fn new_camera_has_correct_initial_state() {
        let cam = Camera::new(Vec3::new(1.0, 2.0, 3.0), 0.0, 0.0);
        assert_vec3_approx(cam.position, Vec3::new(1.0, 2.0, 3.0));
        assert!(approx_eq(cam.yaw, 0.0));
        assert!(approx_eq(cam.pitch, 0.0));
    }

    #[test]
    fn new_camera_clamps_excessive_pitch() {
        let cam = Camera::new(Vec3::ZERO, 0.0, PI); // 180 degrees, way over limit
        assert!(cam.pitch <= PITCH_LIMIT + EPSILON);

        let cam = Camera::new(Vec3::ZERO, 0.0, -PI);
        assert!(cam.pitch >= -PITCH_LIMIT - EPSILON);
    }

    // -- Forward vector --

    #[test]
    fn forward_at_zero_yaw_faces_negative_z() {
        let cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        assert_vec3_approx(cam.forward(), Vec3::new(0.0, 0.0, -1.0));
    }

    #[test]
    fn forward_at_90_degree_yaw_faces_negative_x() {
        let cam = Camera::new(Vec3::ZERO, PI / 2.0, 0.0);
        assert_vec3_approx(cam.forward(), Vec3::new(-1.0, 0.0, 0.0));
    }

    #[test]
    fn forward_has_no_y_component() {
        // Even with pitch, forward is always in the XZ plane.
        let cam = Camera::new(Vec3::ZERO, 0.5, 0.8);
        assert!(approx_eq(cam.forward().y, 0.0));
    }

    #[test]
    fn forward_is_unit_length() {
        let cam = Camera::new(Vec3::ZERO, 1.23, 0.45);
        assert!(approx_eq(cam.forward().length(), 1.0));
    }

    // -- Right vector --

    #[test]
    fn right_at_zero_yaw_faces_positive_x() {
        let cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        assert_vec3_approx(cam.right(), Vec3::new(1.0, 0.0, 0.0));
    }

    #[test]
    fn right_at_90_degree_yaw() {
        let cam = Camera::new(Vec3::ZERO, PI / 2.0, 0.0);
        assert_vec3_approx(cam.right(), Vec3::new(0.0, 0.0, -1.0));
    }

    #[test]
    fn right_is_perpendicular_to_forward() {
        let cam = Camera::new(Vec3::ZERO, 1.0, 0.3);
        let dot = cam.forward().dot(cam.right());
        assert!(approx_eq(dot, 0.0));
    }

    #[test]
    fn right_is_unit_length() {
        let cam = Camera::new(Vec3::ZERO, 2.5, -0.7);
        assert!(approx_eq(cam.right().length(), 1.0));
    }

    // -- Aim ray --

    #[test]
    fn aim_ray_origin_is_camera_position() {
        let cam = Camera::new(Vec3::new(4.0, 5.0, 6.0), 0.25, -0.4);
        let (origin, _) = cam.aim_ray();
        assert_vec3_approx(origin, cam.position);
    }

    #[test]
    fn aim_ray_direction_includes_pitch() {
        let cam = Camera::new(Vec3::ZERO, 0.0, PI / 6.0);
        let (_, direction) = cam.aim_ray();

        assert_vec3_approx(direction, Vec3::new(0.0, 0.5, -(3.0_f32).sqrt() / 2.0));
    }

    #[test]
    fn aim_ray_direction_is_normalized() {
        let cam = Camera::new(Vec3::ZERO, 1.23, -0.45);
        let (_, direction) = cam.aim_ray();
        assert!(approx_eq(direction.length(), 1.0));
    }

    // -- Rotation --

    #[test]
    fn rotate_applies_yaw_delta() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.rotate(0.5, 0.0);
        assert!(approx_eq(cam.yaw, 0.5));
    }

    #[test]
    fn rotate_applies_pitch_delta() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.rotate(0.0, 0.3);
        assert!(approx_eq(cam.pitch, 0.3));
    }

    #[test]
    fn rotate_clamps_pitch_at_positive_limit() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.rotate(0.0, PI); // Try to look past straight up
        assert!(cam.pitch <= PITCH_LIMIT + EPSILON);
    }

    #[test]
    fn rotate_clamps_pitch_at_negative_limit() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.rotate(0.0, -PI); // Try to look past straight down
        assert!(cam.pitch >= -PITCH_LIMIT - EPSILON);
    }

    #[test]
    fn yaw_is_unconstrained() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.rotate(10.0 * PI, 0.0);
        assert!(approx_eq(cam.yaw, 10.0 * PI));
    }

    // -- Aspect ratio --

    #[test]
    fn update_aspect_changes_ratio() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.update_aspect(1920, 1080);
        assert!(approx_eq(cam.aspect, 1920.0 / 1080.0));
    }

    #[test]
    fn update_aspect_ignores_zero_width() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let original_aspect = cam.aspect;
        cam.update_aspect(0, 1080);
        assert!(approx_eq(cam.aspect, original_aspect));
    }

    #[test]
    fn update_aspect_ignores_zero_height() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let original_aspect = cam.aspect;
        cam.update_aspect(1920, 0);
        assert!(approx_eq(cam.aspect, original_aspect));
    }

    // -- View-projection matrix --

    #[test]
    fn view_projection_is_finite() {
        let cam = Camera::new(Vec3::new(0.0, 200.0, 500.0), 0.0, 0.0);
        let vp = cam.view_projection();
        let cols = vp.to_cols_array();
        for (i, val) in cols.iter().enumerate() {
            assert!(val.is_finite(), "view_proj[{i}] is not finite: {val}");
        }
    }

    #[test]
    fn view_projection_changes_with_position() {
        let cam1 = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let cam2 = Camera::new(Vec3::new(100.0, 0.0, 0.0), 0.0, 0.0);
        let vp1 = cam1.view_projection();
        let vp2 = cam2.view_projection();
        assert_ne!(vp1, vp2);
    }

    #[test]
    fn view_projection_changes_with_yaw() {
        let cam1 = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let cam2 = Camera::new(Vec3::ZERO, PI / 4.0, 0.0);
        let vp1 = cam1.view_projection();
        let vp2 = cam2.view_projection();
        assert_ne!(vp1, vp2);
    }

    #[test]
    fn view_projection_changes_with_pitch() {
        let cam1 = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let cam2 = Camera::new(Vec3::ZERO, 0.0, 0.5);
        let vp1 = cam1.view_projection();
        let vp2 = cam2.view_projection();
        assert_ne!(vp1, vp2);
    }

    #[test]
    fn view_projection_changes_with_aspect() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.update_aspect(1920, 1080);
        let vp1 = cam.view_projection();
        cam.update_aspect(800, 600);
        let vp2 = cam.view_projection();
        assert_ne!(vp1, vp2);
    }

    // -- FOV conversion --

    #[test]
    fn vertical_fov_is_less_than_horizontal_for_widescreen() {
        // For 16:9, vertical FOV should be narrower than horizontal.
        let cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let vfov = 2.0 * ((HFOV / 2.0).tan() / cam.aspect).atan();
        assert!(
            vfov < HFOV,
            "vfov ({vfov}) should be less than hfov ({HFOV})"
        );
    }

    #[test]
    fn vertical_fov_equals_horizontal_for_square_aspect() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.update_aspect(100, 100);
        let vfov = 2.0 * ((HFOV / 2.0).tan() / cam.aspect).atan();
        assert!(approx_eq(vfov, HFOV));
    }

    // -- Render camera assembly --

    #[test]
    fn render_camera_produces_finite_matrix() {
        let camera = RenderCamera::new(
            Vec3::new(0.0, 200.0, 500.0),
            16.0 / 9.0,
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            0.0,
        );
        for (i, val) in camera.view_projection.to_cols_array().iter().enumerate() {
            assert!(val.is_finite(), "view_proj[{i}] is not finite: {val}");
        }
    }

    #[test]
    fn render_camera_handles_zero_aspect_without_nan() {
        let camera = RenderCamera::new(Vec3::ZERO, 0.0, 0.0, 0.0, 0.0, Vec3::ZERO, 0.0);
        for (i, val) in camera.view_projection.to_cols_array().iter().enumerate() {
            assert!(!val.is_nan(), "view_proj[{i}] with zero aspect is NaN");
        }
    }

    // Regression: head bob moved the view matrix but left portal visibility at
    // the unoffset tick position, causing transient clear-color geometry holes.
    #[test]
    fn render_camera_assembles_view_projection_and_effective_eye_from_same_offset() {
        let position = Vec3::new(3.0, 4.0, 5.0);
        let offset = Vec3::new(-0.5, 0.25, 0.75);
        let aspect = 16.0 / 9.0;
        let yaw: f32 = 0.7;
        let pitch: f32 = -0.3;
        let roll: f32 = 0.2;

        let camera = RenderCamera::new(position, aspect, yaw, pitch, roll, offset, 0.0);

        let look_dir = Vec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        );
        let up = glam::Quat::from_axis_angle(look_dir, roll) * Vec3::Y;
        let expected_eye = position + offset;
        let view = glam::camera::rh::view::look_at_mat4(expected_eye, expected_eye + look_dir, up);
        let vfov = 2.0 * ((HFOV / 2.0).tan() / aspect).atan();
        let projection = glam::camera::rh::proj::directx::perspective(vfov, aspect, NEAR, FAR);

        assert_eq!(camera.eye_position, expected_eye);
        assert_eq!(
            camera.view_projection.to_cols_array(),
            (projection * view).to_cols_array(),
        );
    }

    #[test]
    fn render_camera_zero_offset_preserves_position_bits() {
        let position = Vec3::new(-0.0, 4.0, -5.0);
        let camera = RenderCamera::new(position, 16.0 / 9.0, 0.0, 0.0, 0.0, Vec3::ZERO, 0.0);

        for (actual, expected) in camera
            .eye_position
            .to_array()
            .into_iter()
            .zip(position.to_array())
        {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn render_view_matrix_zero_effect_matches_original_path_bit_exact() {
        let position = Vec3::new(3.0, 200.0, -42.0);
        let yaw: f32 = 0.7;
        let pitch: f32 = -0.3;
        let look_dir = Vec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        );
        let expected = glam::camera::rh::view::look_at_mat4(position, position + look_dir, Vec3::Y);

        let actual = render_view_matrix(position, look_direction(yaw, pitch), 0.0, Vec3::ZERO);

        assert_eq!(actual.to_cols_array(), expected.to_cols_array());
    }

    #[test]
    fn render_camera_zero_effect_is_bit_stable() {
        let position = Vec3::new(0.0, 200.0, 500.0);
        let aspect = 16.0 / 9.0;
        let yaw = 0.4;
        let pitch = 0.1;

        let a = RenderCamera::new(position, aspect, yaw, pitch, 0.0, Vec3::ZERO, 0.0);
        let b = RenderCamera::new(position, aspect, yaw, pitch, 0.0, Vec3::ZERO, 0.0);
        assert_eq!(
            a.view_projection.to_cols_array(),
            b.view_projection.to_cols_array()
        );
    }

    #[test]
    fn zero_fov_offset_preserves_the_previous_projection_bits() {
        let position = Vec3::new(2.0, 3.0, -4.0);
        let aspect = 16.0 / 9.0;
        let yaw = 0.4;
        let pitch = -0.2;
        let camera = RenderCamera::new(position, aspect, yaw, pitch, 0.0, Vec3::ZERO, 0.0);
        let old_vfov = 2.0 * ((HFOV / 2.0).tan() / aspect.max(0.1)).atan();
        let expected =
            glam::camera::rh::proj::directx::perspective(old_vfov, aspect.max(0.1), NEAR, FAR)
                * render_view_matrix(position, look_direction(yaw, pitch), 0.0, Vec3::ZERO);
        assert_eq!(
            camera.view_projection.to_cols_array(),
            expected.to_cols_array()
        );
        let at_default_base =
            RenderCamera::with_base_hfov(position, aspect, yaw, pitch, 0.0, Vec3::ZERO, 0.0, HFOV);
        assert_eq!(
            at_default_base.view_projection.to_cols_array(),
            expected.to_cols_array(),
            "a base FOV equal to HFOV keeps today's matrix bit for bit"
        );
    }

    #[test]
    fn base_hfov_projects_at_that_fov_unclamped_by_the_offset_path() {
        let position = Vec3::new(2.0, 3.0, -4.0);
        let aspect = 16.0 / 9.0;
        let base = 75.0_f32.to_radians();
        let camera =
            RenderCamera::with_base_hfov(position, aspect, 0.4, -0.2, 0.0, Vec3::ZERO, 0.0, base);
        let vfov = 2.0 * ((base / 2.0).tan() / aspect).atan();
        let expected = glam::camera::rh::proj::directx::perspective(vfov, aspect, NEAR, FAR)
            * render_view_matrix(position, look_direction(0.4, -0.2), 0.0, Vec3::ZERO);
        assert_eq!(
            camera.view_projection.to_cols_array(),
            expected.to_cols_array()
        );
        assert_eq!(camera.eye_position.to_array(), position.to_array());
    }

    #[test]
    fn positive_fov_offset_widens_and_clamps_the_projection() {
        let base = RenderCamera::new(Vec3::ZERO, 16.0 / 9.0, 0.0, 0.0, 0.0, Vec3::ZERO, 0.0);
        let wide = RenderCamera::new(Vec3::ZERO, 16.0 / 9.0, 0.0, 0.0, 0.0, Vec3::ZERO, 10.0);
        let clamped = RenderCamera::new(Vec3::ZERO, 16.0 / 9.0, 0.0, 0.0, 0.0, Vec3::ZERO, 1_000.0);
        let at_max = RenderCamera::new(
            Vec3::ZERO,
            16.0 / 9.0,
            0.0,
            0.0,
            0.0,
            Vec3::ZERO,
            MAX_FOV_DEG - HFOV.to_degrees(),
        );
        assert!(wide.view_projection.x_axis.x.abs() < base.view_projection.x_axis.x.abs());
        assert_eq!(
            clamped.view_projection.to_cols_array(),
            at_max.view_projection.to_cols_array()
        );
    }

    #[test]
    fn render_view_matrix_nonzero_roll_differs_from_zero_roll() {
        let position = Vec3::new(0.0, 200.0, 500.0);
        let yaw = 0.4;
        let pitch = 0.1;

        let level = render_view_matrix(position, look_direction(yaw, pitch), 0.0, Vec3::ZERO);
        let rolled = render_view_matrix(position, look_direction(yaw, pitch), 0.15, Vec3::ZERO);

        assert_ne!(level.to_cols_array(), rolled.to_cols_array());
    }

    #[test]
    fn render_view_matrix_eye_offset_shifts_camera_position() {
        let position = Vec3::new(0.0, 200.0, 500.0);
        let offset = Vec3::new(5.0, 0.0, 0.0);

        let no_offset = render_view_matrix(position, look_direction(0.0, 0.0), 0.0, Vec3::ZERO);
        let offset_view = render_view_matrix(position, look_direction(0.0, 0.0), 0.0, offset);
        let eye_in_no_offset = no_offset.transform_point3(position);
        let eye_in_offset = offset_view.transform_point3(position);

        assert_vec3_approx(eye_in_no_offset, Vec3::ZERO);
        assert!(approx_eq(eye_in_offset.x, -offset.x));
    }

    #[test]
    fn render_view_matrix_eye_offset_preserves_forward_direction() {
        let position = Vec3::new(0.0, 200.0, 500.0);
        let yaw = 0.4;
        let pitch = 0.1;

        let no_offset = render_view_matrix(position, look_direction(yaw, pitch), 0.0, Vec3::ZERO);
        let offset_view = render_view_matrix(
            position,
            look_direction(yaw, pitch),
            0.0,
            Vec3::new(2.0, -3.0, 1.0),
        );

        for col in 0..3 {
            for row in 0..3 {
                assert!(approx_eq(
                    offset_view.col(col)[row],
                    no_offset.col(col)[row]
                ));
            }
        }
    }

    // -- View matrix correctness --

    #[test]
    fn view_matrix_at_origin_looking_at_negative_z() {
        let cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let view = cam.view_matrix();

        // A point directly in front of the camera (negative Z) should have
        // negative Z in view space (right-handed: camera looks down -Z).
        let world_point = glam::Vec4::new(0.0, 0.0, -10.0, 1.0);
        let view_point = view * world_point;
        assert!(
            view_point.z < 0.0,
            "point in front of camera should have negative view-space Z, got {:.3}",
            view_point.z,
        );
    }

    #[test]
    fn view_matrix_with_pitch_up_sees_above() {
        let cam = Camera::new(Vec3::ZERO, 0.0, 0.5); // Looking up
        let view = cam.view_matrix();

        // A point above and in front should be visible (negative Z in view space).
        let world_point = glam::Vec4::new(0.0, 10.0, -10.0, 1.0);
        let view_point = view * world_point;
        assert!(
            view_point.z < 0.0,
            "point above and ahead should be in front of camera looking up",
        );
    }
}
