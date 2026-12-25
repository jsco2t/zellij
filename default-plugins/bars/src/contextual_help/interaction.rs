use zellij_tile::prelude::Mouse;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Entry(usize),
    Previous,
    Next,
    Hide,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    None,
    Scroll(isize),
    Activate(Target),
}

#[derive(Default)]
pub struct Gesture {
    press: Option<(isize, usize, Option<Target>)>,
    moved: bool,
}

impl Gesture {
    pub fn cancel(&mut self) {
        self.press = None;
        self.moved = false;
    }

    pub fn event(&mut self, mouse: &Mouse, target: Option<Target>) -> Outcome {
        match mouse {
            Mouse::LeftClick(row, col) if *row >= 0 => {
                self.press = Some((*row, *col, target));
                self.moved = false;
                Outcome::None
            },
            Mouse::Hold(row, col) => {
                let Some((last_row, last_col, _)) = self.press.as_mut() else {
                    return Outcome::None;
                };
                let delta = *last_row - *row;
                self.moved |= delta != 0 || *last_col != *col;
                *last_row = *row;
                *last_col = *col;
                if delta != 0 {
                    Outcome::Scroll(delta)
                } else {
                    Outcome::None
                }
            },
            Mouse::Release(row, col) => {
                let press = self.press.take();
                let moved = std::mem::take(&mut self.moved);
                match (press, target) {
                    (Some((r, c, Some(pressed))), Some(released))
                        if !moved && *row == r && *col == c && pressed == released =>
                    {
                        Outcome::Activate(released)
                    },
                    _ => Outcome::None,
                }
            },
            Mouse::ScrollDown(lines) => {
                self.cancel();
                Outcome::Scroll((*lines).min(isize::MAX as usize) as isize)
            },
            Mouse::ScrollUp(lines) => {
                self.cancel();
                Outcome::Scroll(-((*lines).min(isize::MAX as usize) as isize))
            },
            Mouse::Hover(row, _) if *row < 0 => {
                self.cancel();
                Outcome::None
            },
            _ => Outcome::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_activates_once_on_matching_release() {
        let mut gesture = Gesture::default();
        let target = Some(Target::Entry(3));
        assert_eq!(
            gesture.event(&Mouse::LeftClick(4, 5), target),
            Outcome::None
        );
        assert_eq!(
            gesture.event(&Mouse::Release(4, 5), target),
            Outcome::Activate(Target::Entry(3))
        );
        assert_eq!(gesture.event(&Mouse::Release(4, 5), target), Outcome::None);
    }

    #[test]
    fn vertical_drag_scrolls_and_never_executes_the_pressed_row() {
        let mut gesture = Gesture::default();
        let target = Some(Target::Entry(3));
        gesture.event(&Mouse::LeftClick(6, 4), target);
        assert_eq!(
            gesture.event(&Mouse::Hold(3, 4), target),
            Outcome::Scroll(3)
        );
        assert_eq!(
            gesture.event(&Mouse::Hold(5, 4), target),
            Outcome::Scroll(-2)
        );
        assert_eq!(gesture.event(&Mouse::Release(5, 4), target), Outcome::None);
    }

    #[test]
    fn pointer_exit_outside_release_and_horizontal_drags_cancel_clicks() {
        let mut gesture = Gesture::default();
        let target = Some(Target::Entry(3));
        gesture.event(&Mouse::LeftClick(4, 5), target);
        gesture.event(&Mouse::Hover(-1, 0), None);
        assert_eq!(gesture.event(&Mouse::Release(4, 5), target), Outcome::None);
        gesture.event(&Mouse::LeftClick(4, 5), target);
        gesture.event(&Mouse::Hold(4, 6), target);
        assert_eq!(gesture.event(&Mouse::Release(4, 5), target), Outcome::None);
        gesture.event(&Mouse::LeftClick(4, 5), target);
        assert_eq!(
            gesture.event(&Mouse::Release(4, 5), Some(Target::Entry(4))),
            Outcome::None
        );
    }

    #[test]
    fn wheel_or_external_invalidation_cancels_a_pending_press() {
        let mut gesture = Gesture::default();
        let target = Some(Target::Entry(3));
        gesture.event(&Mouse::LeftClick(4, 5), target);
        assert_eq!(
            gesture.event(&Mouse::ScrollDown(3), None),
            Outcome::Scroll(3)
        );
        assert_eq!(gesture.event(&Mouse::Release(4, 5), target), Outcome::None);
        gesture.event(&Mouse::LeftClick(4, 5), target);
        gesture.cancel();
        assert_eq!(gesture.event(&Mouse::Release(4, 5), target), Outcome::None);
    }
}
