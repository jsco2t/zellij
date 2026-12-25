use std::collections::BTreeMap;

use crate::painting::{Ink, PaintStyle, PaintedLine};
use crate::session_indicator::SessionIndicator;
use zellij_tile::graphemes::display_width;
use zellij_tile::prelude::*;

pub(crate) const BRAND: &str = " Tessera ";

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct BarPrefix {
    pub hide_zellij: bool,
    // None preserves each bar's original mode display.
    pub mode_indicator: Option<bool>,
}

impl BarPrefix {
    pub fn is_customized(self) -> bool {
        self.hide_zellij || self.mode_indicator.is_some()
    }

    pub fn from_configuration(configuration: &BTreeMap<String, String>) -> Self {
        Self {
            hide_zellij: configuration.get("hide_zellij").map(String::as_str) == Some("true"),
            mode_indicator: configuration
                .get("mode_indicator")
                .and_then(|value| value.parse().ok()),
        }
    }

    pub fn minimum_width(self) -> usize {
        (if self.hide_zellij {
            0
        } else {
            display_width(BRAND)
        }) + usize::from(self.mode_indicator == Some(true))
    }

    pub fn attention_width(
        self,
        indicator: &SessionIndicator,
        simplified_ui: bool,
        cols: usize,
    ) -> usize {
        if !self.is_customized() {
            return 0;
        }
        let width = indicator
            .variants_for(simplified_ui)
            .iter()
            .map(SessionIndicator::width_of)
            .min()
            .unwrap_or(0);
        if width + self.minimum_width() <= cols {
            width
        } else {
            0
        }
    }

    pub fn mode_part(
        self,
        mode: InputMode,
        cols: usize,
        available: usize,
        dimmed: bool,
    ) -> Option<(String, usize)> {
        if self.mode_indicator != Some(true) {
            return None;
        }
        // Keep most of the bar available for tabs, even on a wide screen.
        let budget = available.min((cols / 4).max(1));
        let (full, short, character) = match mode {
            InputMode::Normal => ("NORMAL", "NORM", "N"),
            InputMode::Locked => ("LOCKED", "LOCK", "L"),
            InputMode::Resize => ("RESIZE", "RSZ", "R"),
            InputMode::Pane => ("PANE", "PANE", "P"),
            InputMode::Tab => ("TAB", "TAB", "T"),
            InputMode::Scroll => ("SCROLL", "SCRL", "S"),
            InputMode::EnterSearch => ("ENTER SEARCH", "FIND", "/"),
            InputMode::Search => ("SEARCH", "SRCH", "?"),
            InputMode::RenameTab => ("RENAME TAB", "RTAB", "t"),
            InputMode::RenamePane => ("RENAME PANE", "RPAN", "p"),
            InputMode::Session => ("SESSION", "SESS", "s"),
            InputMode::Move => ("MOVE", "MOVE", "M"),
            InputMode::Prompt => ("PROMPT", "ASK", "!"),
            InputMode::Tmux => ("TMUX", "TMUX", "C"),
            InputMode::RenameSession => ("RENAME SESSION", "RSES", "r"),
        };
        let text = [
            format!(" {} ", full),
            format!(" {} ", short),
            character.into(),
        ]
        .into_iter()
        .find(|text| display_width(text) <= budget)?;
        let color = match mode {
            InputMode::Normal => 2,
            InputMode::Locked => 3,
            _ => 0,
        };
        let mut style = PaintStyle::new().fg(Ink::Emphasis(color)).bold();
        if dimmed {
            style = style.dimmed_keep_color().italic();
        }
        let len = display_width(&text);
        Some((PaintedLine(&[style.paint(text)]).opaque(), len))
    }
}
