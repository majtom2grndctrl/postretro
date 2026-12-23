//! The presented pose's resolution: the one order a level entry's pose
//! resolves in, over what the installed level or a ready bundle gathered.
//! See: context/lib/boot_sequence.md §1 (Presented pose)

use glam::Vec3;
use postretro_foundation::CapsuleParams;
use postretro_scripting_core::runtime::MenuCamera;

use super::presented_pose::{PresentedPose, resolve_presented_pose};
use super::start_pose::StartPose;
use crate::App;
use crate::local_eye::body_eye;

/// The followed local pawn's body: the one it holds, or the one it would
/// spawn with.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FollowedBody {
    pub(super) centre: Vec3,
    pub(super) capsule: CapsuleParams,
}

/// What one level entry's pose resolves from. Gathering it spends nothing:
/// the install spends each one-shot after it resolves, and a held bundle may
/// resolve on every frame.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EntryPose {
    /// A connected client's spawn-pose hint, when it names this level.
    pub(super) hint: Option<PresentedPose>,
    /// Where the first player stands, body and YXZ angles: its seam arrival,
    /// else its start.
    pub(super) first_spawn: Option<(Vec3, Vec3)>,
    /// A level with no start: its own stand-in position, faced as the camera
    /// already faces.
    pub(super) no_start: PresentedPose,
    /// `--start-pose`, on the session's first gameplay entry.
    pub(super) start_pose: Option<StartPose>,
    /// `None` for a pawnless fly camera and a client awaiting its pawn.
    pub(super) pawn: Option<FollowedBody>,
    /// The frontend menu's camera, when this entry presents under it.
    pub(super) menu: Option<MenuCamera>,
}

impl EntryPose {
    /// The hint, else the first spawn, else the level's own position; then the
    /// start pose, which moves the pawn; then the pawn's eye; then the menu.
    pub(super) fn resolve(&self) -> PresentedPose {
        let mut pose = match (self.hint, self.first_spawn) {
            (Some(hint), _) => hint,
            // Engine-convention radians (YXZ): x = pitch, y = yaw.
            (None, Some((position, angles))) => PresentedPose {
                position,
                yaw: angles.y,
                pitch: angles.x,
            },
            (None, None) => self.no_start,
        };
        if let Some(start) = self.start_pose {
            pose = PresentedPose {
                position: start.position,
                yaw: start.yaw,
                pitch: start.pitch,
            };
        }
        if let Some(pawn) = &self.pawn {
            let centre = self.start_pose.map_or(pawn.centre, |start| start.position);
            pose.position = body_eye(centre, &pawn.capsule);
        }
        resolve_presented_pose(self.menu.as_ref(), pose)
    }
}

impl App {
    /// The installed level's entry pose, after its pawn spawned and any seam
    /// arrival moved it. `first_spawn` is what those left for the camera.
    pub(super) fn installed_entry_pose(&self, first_spawn: Option<(Vec3, Vec3)>) -> EntryPose {
        let menu = self.frontend_menu_camera();
        EntryPose {
            hint: self
                .stand_in_install()
                .and_then(|(identity, life)| self.spawn_pose_hint_naming(&identity, life)),
            first_spawn,
            no_start: PresentedPose {
                position: self
                    .level
                    .as_ref()
                    .map_or(self.camera.position, |world| world.spawn_position()),
                yaw: self.camera.yaw,
                pitch: self.camera.pitch,
            },
            // A frontend backdrop leaves the start pose for the map the
            // player picks.
            start_pose: self
                .session_boot_config
                .start_pose()
                .filter(|_| !self.frontend_menu_is_present()),
            pawn: self.followed_body(),
            menu,
        }
    }

    fn followed_body(&self) -> Option<FollowedBody> {
        let registry = self
            .session
            .as_ref()?
            .scripting
            .script_ctx
            .registry
            .borrow();
        let pawn = crate::followed_player_pawn(&registry)?;
        Some(FollowedBody {
            centre: registry
                .get_component::<postretro_entities::Transform>(pawn)
                .ok()?
                .position,
            capsule: registry
                .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
                .ok()?
                .capsule
                .clone(),
        })
    }
}
