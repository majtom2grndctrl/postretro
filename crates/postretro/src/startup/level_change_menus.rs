//! Which pushed menus a level change closes. They close as the old level ends,
//! not as the change is asked for: whatever still opened under it goes too, and
//! what the next level's own events open stays up.
//! See: context/lib/ui.md §4 · context/lib/entity_model.md §7e

use crate::App;
use crate::startup::LevelRequest;

impl App {
    /// The menus go that end with a level left `through_seam` or not. A seam
    /// closes what an event opened and anything on top of it; any other change
    /// closes every menu. The frontend's own belong to no level: over them only
    /// what the level's events opened goes.
    pub(super) fn close_menus_with_the_level(&mut self, through_seam: bool) {
        let keeps_its_own = through_seam || self.frontend_menu_is_present();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let before = session.modal_stack.len();
        if keeps_its_own {
            session.modal_stack.close_opened_by_events();
        } else {
            session.modal_stack.clear_pushed();
        }
        if session.modal_stack.len() != before {
            self.reconcile_ui_focus();
        }
    }

    /// A level verb ran from the frontend, which is the menu's way into play:
    /// its root and every layer over it go at once, or the level would start as
    /// a backdrop beneath them. In a level this leaves the menus for its end.
    pub(crate) fn leave_frontend_menu_for_a_level(&mut self) {
        if !self.frontend_menu_is_present() {
            return;
        }
        if let Some(session) = self.session.as_mut() {
            session.modal_stack.clear_pushed();
        }
    }

    /// Whether a client goes to the level its host just named as through a seam.
    /// The latest naming wins the queue, so it stands for every change the
    /// client has yet to follow: it is a seam's only if all of them are.
    pub(super) fn follows_through_seam(&self, through_seam: bool) -> bool {
        through_seam
            && self.level_requests.iter().all(|queued| {
                matches!(
                    queued,
                    LevelRequest::HostLevel {
                        through_seam: true,
                        ..
                    }
                )
            })
    }
}
