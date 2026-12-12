use zellij_tile::prelude::{InputMode, SlotId};

pub fn automatic_mode(mode: InputMode, base: InputMode) -> bool {
    mode != base
        && !matches!(
            mode,
            InputMode::Normal
                | InputMode::EnterSearch
                | InputMode::RenameTab
                | InputMode::RenamePane
                | InputMode::RenameSession
                | InputMode::Prompt
        )
}

#[derive(Default)]
pub struct Visit {
    pub mode: InputMode,
    pub tab: Option<usize>,
    pub token: u64,
    pub suppressed: bool,
    pub manual: bool,
    pub pending: bool,
    pub slot: Option<SlotId>,
    pub due: Option<u64>,
}

impl Visit {
    pub fn enter(&mut self, mode: InputMode, tab: Option<usize>, token: u64) -> Option<SlotId> {
        let old = self.slot.take();
        *self = Self {
            mode,
            tab,
            token,
            ..Self::default()
        };
        old
    }

    pub fn toggle(&mut self, token: u64) -> bool {
        let was_visible = self.slot.is_some() || self.pending || self.due.is_some();
        self.token = token;
        self.pending = false;
        self.due = None;
        self.suppressed = was_visible;
        self.manual = !was_visible;
        !was_visible
    }

    pub fn request(&mut self) -> bool {
        if self.suppressed || self.pending || self.slot.is_some() {
            return false;
        }
        self.pending = true;
        self.due = None;
        true
    }

    pub fn accept(&mut self, token: u64, slot: SlotId) -> bool {
        if token != self.token || !self.pending || self.suppressed || self.slot.is_some() {
            return false;
        }
        self.pending = false;
        self.slot = Some(slot);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_command_modes_are_automatic_and_text_entry_is_unobstructed() {
        for mode in [
            InputMode::Tmux,
            InputMode::Resize,
            InputMode::Move,
            InputMode::Scroll,
            InputMode::Search,
            InputMode::Pane,
            InputMode::Tab,
            InputMode::Session,
            InputMode::Locked,
        ] {
            assert!(automatic_mode(mode, InputMode::Normal), "{mode:?}");
        }
        for mode in [
            InputMode::Normal,
            InputMode::EnterSearch,
            InputMode::RenameTab,
            InputMode::RenamePane,
            InputMode::RenameSession,
            InputMode::Prompt,
        ] {
            assert!(!automatic_mode(mode, InputMode::Normal), "{mode:?}");
        }
        assert!(!automatic_mode(InputMode::Locked, InputMode::Locked));
    }

    #[test]
    fn late_previous_visit_cannot_consume_a_new_request() {
        let mut visit = Visit::default();
        visit.enter(InputMode::Tmux, Some(0), 1);
        assert!(visit.request());
        visit.enter(InputMode::Normal, Some(0), 2);
        visit.enter(InputMode::Tmux, Some(0), 3);
        assert!(visit.request());
        assert!(!visit.accept(1, 10));
        assert!(visit.pending);
        assert!(visit.accept(3, 11));
        assert_eq!(visit.slot, Some(11));
        assert!(!visit.accept(3, 12));
    }

    #[test]
    fn manual_dismissal_suppresses_pending_help_for_the_visit() {
        let mut visit = Visit::default();
        visit.enter(InputMode::Tmux, Some(0), 1);
        visit.due = Some(100);
        assert!(!visit.toggle(2));
        assert!(visit.suppressed);
        assert_eq!(visit.due, None);
        assert!(!visit.request());
        assert!(!visit.accept(1, 10));
        assert!(visit.toggle(3));
        assert!(visit.request());
        assert!(visit.accept(3, 11));
    }

    #[test]
    fn changing_view_clears_ephemeral_state_and_returns_only_the_old_slot() {
        let mut visit = Visit::default();
        visit.enter(InputMode::Tmux, Some(0), 1);
        visit.request();
        visit.accept(1, 10);
        visit.suppressed = true;
        visit.due = Some(200);
        assert_eq!(visit.enter(InputMode::Resize, Some(1), 2), Some(10));
        assert_eq!(visit.mode, InputMode::Resize);
        assert_eq!(visit.tab, Some(1));
        assert!(!visit.pending && !visit.suppressed && !visit.manual);
        assert!(visit.slot.is_none() && visit.due.is_none());
        assert!(!visit.accept(1, 10));
    }
}
