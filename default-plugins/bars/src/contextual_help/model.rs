use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::Hasher;
use std::io::{self, Write};
use zellij_tile::prelude::actions::{Action, SearchDirection, SearchOption};
use zellij_tile::prelude::*;

pub const MAX_LABEL_CHARS: usize = 160;
const MAX_HASH_BYTES: usize = 64 * 1024;
const MAX_DESCRIBED_ACTIONS: usize = 8;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Category {
    Navigation,
    Creation,
    Panes,
    Tabs,
    Modes,
    ScrollSearch,
    Session,
    Miscellaneous,
    Destructive,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Creation => "Create panes / tabs",
            Self::Panes => "Manage panes",
            Self::Tabs => "Tabs",
            Self::Modes => "Modes",
            Self::ScrollSearch => "Scroll / search",
            Self::Session => "Session",
            Self::Miscellaneous => "Other",
            Self::Destructive => "Close / quit",
        }
    }
}

#[derive(Clone)]
pub struct HelpEntry {
    pub keys: Vec<KeyWithModifier>,
    pub actions: Vec<Action>,
    pub label: String,
    pub category: Category,
}

// Action arguments can contain credentials and must not enter diagnostic output.
impl std::fmt::Debug for HelpEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HelpEntry")
            .field("keys", &self.keys)
            .field("label", &self.label)
            .field("category", &self.category)
            .field("action_count", &self.actions.len())
            .finish()
    }
}

struct BoundedDigest {
    hasher: DefaultHasher,
    bytes: usize,
}

impl Write for BoundedDigest {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_HASH_BYTES.saturating_sub(self.bytes) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.bytes += bytes.len();
        self.hasher.write(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn fingerprint(actions: &[Action]) -> Option<u64> {
    // Canonical JSON object ordering avoids depending on HashMap iteration order.
    // Check the serialized size before allocating its temporary canonical value.
    // Large/unsupported sequences remain separate entries; no shortcut is dropped.
    let mut digest = BoundedDigest {
        hasher: DefaultHasher::new(),
        bytes: 0,
    };
    serde_json::to_writer(&mut digest, actions).ok()?;
    let value = serde_json::to_value(actions).ok()?;
    digest = BoundedDigest {
        hasher: DefaultHasher::new(),
        bytes: 0,
    };
    serde_json::to_writer(&mut digest, &value).ok()?;
    Some(digest.hasher.finish())
}

pub fn discover(bindings: &[(KeyWithModifier, Vec<Action>)]) -> Vec<HelpEntry> {
    let mut ordered: Vec<_> = bindings.iter().collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    let mut entries: Vec<HelpEntry> = Vec::new();
    let mut candidates: HashMap<u64, Vec<usize>> = HashMap::new();
    for (key, actions) in ordered {
        let hash = fingerprint(actions);
        let identical = hash
            .and_then(|hash| candidates.get(&hash))
            .and_then(|indices| {
                indices
                    .iter()
                    .copied()
                    .find(|i| entries[*i].actions == *actions)
            });
        if let Some(index) = identical {
            entries[index].keys.push(key.clone());
            continue;
        }
        let index = entries.len();
        let (label, category) = describe_sequence(actions);
        entries.push(HelpEntry {
            keys: vec![key.clone()],
            actions: actions.clone(),
            label,
            category,
        });
        if let Some(hash) = hash {
            candidates.entry(hash).or_default().push(index);
        }
    }
    entries.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| a.label.cmp(&b.label))
            .then_with(|| a.keys.cmp(&b.keys))
    });
    entries
}

fn direction(direction: Direction) -> &'static str {
    match direction {
        Direction::Left => "left",
        Direction::Right => "right",
        Direction::Up => "up",
        Direction::Down => "down",
    }
}

fn with_direction(label: &str, value: Option<Direction>) -> String {
    match value {
        Some(value) => format!("{} {}", label, direction(value)),
        None => label.to_owned(),
    }
}

fn describe(action: &Action) -> (String, Category) {
    use Category::*;
    let (label, category) = match action {
        Action::MoveFocus { direction: value } => {
            (format!("Focus pane {}", direction(*value)), Navigation)
        },
        Action::MoveFocusOrTab { direction: value } => (
            format!("Focus pane / tab {}", direction(*value)),
            Navigation,
        ),
        Action::SwitchFocus => ("Cycle pane focus".to_owned(), Navigation),
        Action::FocusNextPane => ("Focus next pane".to_owned(), Navigation),
        Action::FocusPreviousPane => ("Focus previous pane".to_owned(), Navigation),
        Action::FocusLastPane => ("Focus previous active pane".to_owned(), Navigation),
        Action::NewPane {
            direction,
            start_suppressed,
            ..
        } => (
            with_direction(
                if *start_suppressed {
                    "New suppressed pane"
                } else {
                    "New pane"
                },
                *direction,
            ),
            Creation,
        ),
        Action::NewFloatingPane {
            command: Some(_), ..
        } => (
            "Run configured command in floating pane".to_owned(),
            Creation,
        ),
        Action::NewFloatingPane { .. } => ("New floating pane".to_owned(), Creation),
        Action::NewTiledPane {
            command: Some(_),
            direction,
            ..
        } => (
            with_direction("Run configured command", *direction),
            Creation,
        ),
        Action::NewTiledPane { direction, .. } => {
            (with_direction("New tiled pane", *direction), Creation)
        },
        Action::NewInPlacePane {
            command: Some(_), ..
        } => ("Run configured command in place".to_owned(), Creation),
        Action::NewInPlacePane { .. } => ("Replace pane with new pane".to_owned(), Creation),
        Action::NewStackedPane {
            command: Some(_), ..
        } => (
            "Run configured command in stacked pane".to_owned(),
            Creation,
        ),
        Action::NewStackedPane { .. } => ("New stacked pane".to_owned(), Creation),
        Action::NewBlockingPane { .. } => ("New configured pane".to_owned(), Creation),
        Action::NewTab { .. } => ("New tab".to_owned(), Creation),
        Action::MovePane { direction } => (with_direction("Move pane", *direction), Panes),
        Action::MovePaneBackwards => ("Move pane backwards".to_owned(), Panes),
        Action::Resize { resize, direction } => (
            with_direction(
                match resize {
                    Resize::Increase => "Enlarge pane",
                    Resize::Decrease => "Shrink pane",
                },
                *direction,
            ),
            Panes,
        ),
        Action::ToggleFocusFullscreen => ("Toggle fullscreen".to_owned(), Panes),
        Action::ToggleFocusNoUiFullscreen => ("Toggle fullscreen without UI".to_owned(), Panes),
        Action::TogglePaneFrames => ("Toggle pane borders".to_owned(), Panes),
        Action::ToggleFloatingPanes => ("Toggle floating pane visibility".to_owned(), Panes),
        Action::ShowFloatingPanes { .. } => ("Show floating panes".to_owned(), Panes),
        Action::HideFloatingPanes { .. } => ("Hide floating panes".to_owned(), Panes),
        Action::TogglePaneEmbedOrFloating => ("Toggle pane floating / embedded".to_owned(), Panes),
        Action::BreakPane => ("Move pane into new tab".to_owned(), Panes),
        Action::BreakPaneLeft => ("Move pane into tab left".to_owned(), Panes),
        Action::BreakPaneRight => ("Move pane into tab right".to_owned(), Panes),
        Action::TogglePanePinned => ("Toggle pane pinned".to_owned(), Panes),
        Action::ToggleStackListOrientation => ("Toggle stack title orientation".to_owned(), Panes),
        Action::GoToNextTab => ("Next tab".to_owned(), Tabs),
        Action::GoToPreviousTab => ("Previous tab".to_owned(), Tabs),
        Action::ToggleTab => ("Previous active tab".to_owned(), Tabs),
        Action::GoToTab { index } => (format!("Select tab {}", index), Tabs),
        Action::MoveTab { direction: value } => (format!("Move tab {}", direction(*value)), Tabs),
        Action::GoToTabName { .. } => ("Select configured tab".to_owned(), Tabs),
        Action::ToggleActiveSyncTab => ("Toggle synchronized tab input".to_owned(), Tabs),
        Action::SwitchToMode { input_mode } => (format!("Enter {:?} mode", input_mode), Modes),
        Action::SwitchModeForAllClients { input_mode } => (
            format!("Enter {:?} mode for all clients", input_mode),
            Modes,
        ),
        Action::ScrollUp | Action::ScrollUpAt { .. } => ("Scroll up".to_owned(), ScrollSearch),
        Action::ScrollDown | Action::ScrollDownAt { .. } => {
            ("Scroll down".to_owned(), ScrollSearch)
        },
        Action::ScrollToTop => ("Scroll to top".to_owned(), ScrollSearch),
        Action::ScrollToBottom => ("Scroll to bottom".to_owned(), ScrollSearch),
        Action::PageScrollUp => ("Scroll page up".to_owned(), ScrollSearch),
        Action::PageScrollDown => ("Scroll page down".to_owned(), ScrollSearch),
        Action::HalfPageScrollUp => ("Scroll half page up".to_owned(), ScrollSearch),
        Action::HalfPageScrollDown => ("Scroll half page down".to_owned(), ScrollSearch),
        Action::EditScrollback { .. } => ("Edit scrollback".to_owned(), ScrollSearch),
        Action::Search { direction: value } => (
            match value {
                SearchDirection::Down => "Next search match",
                SearchDirection::Up => "Previous search match",
            }
            .to_owned(),
            ScrollSearch,
        ),
        Action::SearchToggleOption { option } => (
            match option {
                SearchOption::CaseSensitivity => "Toggle search case sensitivity",
                SearchOption::WholeWord => "Toggle whole-word search",
                SearchOption::Wrap => "Toggle search wrapping",
            }
            .to_owned(),
            ScrollSearch,
        ),
        Action::Copy => ("Copy selection".to_owned(), ScrollSearch),
        Action::Detach => ("Detach session".to_owned(), Session),
        Action::ToggleSessionCard => ("Toggle session manager".to_owned(), Session),
        Action::SwitchSession { .. } | Action::ToggleSession => {
            ("Switch configured session".to_owned(), Session)
        },
        Action::GoToPreviousSession => ("Previous session".to_owned(), Session),
        Action::GoToNextSession => ("Next session".to_owned(), Session),
        Action::Run { .. } => ("Run configured command".to_owned(), Miscellaneous),
        Action::RunInBackground { .. } => (
            "Run configured command in background".to_owned(),
            Miscellaneous,
        ),
        Action::Write { .. }
        | Action::WriteChars { .. }
        | Action::WriteToPaneId { .. }
        | Action::WriteCharsToPaneId { .. }
        | Action::Paste { .. } => ("Send configured input".to_owned(), Miscellaneous),
        Action::SearchInput { .. }
        | Action::PaneNameInput { .. }
        | Action::TabNameInput { .. }
        | Action::SessionNameInput { .. } => ("Enter configured text".to_owned(), Miscellaneous),
        Action::KeybindPipe {
            plugin: Some(plugin),
            name: Some(name),
            ..
        } if matches!(plugin.as_str(), "compact-bar" | "zellij:bars")
            && matches!(
                name.as_str(),
                "contextual_help_toggle"
                    | "contextual_help_next"
                    | "contextual_help_previous"
                    | "contextual_help_next_page"
                    | "contextual_help_previous_page"
            ) =>
        {
            (
                match name.as_str() {
                    "contextual_help_toggle" => "Toggle contextual help",
                    "contextual_help_next" | "contextual_help_next_page" => "Next help page",
                    _ => "Previous help page",
                }
                .to_owned(),
                Miscellaneous,
            )
        },
        Action::KeybindPipe { .. } | Action::CliPipe { .. } => {
            ("Message configured plugin".to_owned(), Miscellaneous)
        },
        Action::LaunchPlugin { .. } | Action::LaunchOrFocusPlugin { .. }
            if action.launches_plugin("session-manager")
                || action.launches_plugin("zellij:session-manager") =>
        {
            ("Open session manager".to_owned(), Session)
        },
        Action::LaunchPlugin { .. }
        | Action::LaunchOrFocusPlugin { .. }
        | Action::NewTiledPluginPane { .. }
        | Action::NewFloatingPluginPane { .. }
        | Action::NewInPlacePluginPane { .. }
        | Action::StartOrReloadPlugin { .. } => {
            ("Open configured plugin".to_owned(), Miscellaneous)
        },
        Action::CloseFocus => ("Close pane".to_owned(), Destructive),
        Action::CloseTab => ("Close tab".to_owned(), Destructive),
        Action::Quit => ("Quit Tessera".to_owned(), Destructive),
        Action::NoOp => ("No action".to_owned(), Miscellaneous),
        // strum's Display emits the enum kind, never Debug-formatted arguments.
        _ => (action.to_string(), Miscellaneous),
    };
    (sanitize_label(&label, MAX_LABEL_CHARS), category)
}

fn describe_sequence(actions: &[Action]) -> (String, Category) {
    if actions.is_empty() {
        return ("No action".to_owned(), Category::Miscellaneous);
    }
    let routine_return = actions.len() > 1
        && matches!(
            actions.last(),
            Some(Action::SwitchToMode {
                input_mode: InputMode::Normal
            })
        )
        && actions[..actions.len() - 1].iter().any(|a| {
            !matches!(
                a,
                Action::SwitchToMode { .. } | Action::SwitchModeForAllClients { .. } | Action::NoOp
            )
        })
        && !actions[..actions.len() - 1].iter().any(|a| {
            matches!(
                a,
                Action::SwitchToMode { .. } | Action::SwitchModeForAllClients { .. }
            )
        });
    let meaningful = if routine_return {
        &actions[..actions.len() - 1]
    } else {
        actions
    };
    let category = describe(&meaningful[0]).1;
    let mut parts: Vec<String> = meaningful
        .iter()
        .take(MAX_DESCRIBED_ACTIONS)
        .map(|a| describe(a).0)
        .collect();
    if meaningful.len() > MAX_DESCRIBED_ACTIONS {
        parts.push(format!("configured sequence ({} actions)", actions.len()));
    }
    let label = parts.join("; ");
    if label.chars().count() > MAX_LABEL_CHARS {
        let suffix = format!("; sequence ({} actions)", actions.len());
        let room = MAX_LABEL_CHARS.saturating_sub(suffix.chars().count());
        (
            format!("{}{}", sanitize_label(&label, room), suffix),
            category,
        )
    } else {
        (label, category)
    }
}

fn forbidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
        '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' |
        '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' |
        '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

pub fn sanitize_label(value: &str, limit: usize) -> String {
    value
        .chars()
        .filter(|c| !forbidden(*c))
        .take(limit)
        .collect()
}

pub fn key_label(key: &KeyWithModifier) -> String {
    if let BareKey::Char(character) = key.bare_key {
        if forbidden(character)
            || (character.is_whitespace() && character != ' ')
            || zellij_tile::graphemes::display_width(&character.to_string()) == 0
        {
            let mut parts: Vec<String> =
                key.key_modifiers.iter().map(ToString::to_string).collect();
            parts.push(format!("U+{:04X}", character as u32));
            return parts.join(" ");
        }
    }
    let label = sanitize_label(&key.to_string(), 64);
    if label.trim().is_empty() {
        "Unprintable key".to_owned()
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zellij_utils::input::config::Config;
    fn key(c: char) -> KeyWithModifier {
        KeyWithModifier::new(BareKey::Char(c))
    }
    fn focus() -> Action {
        Action::MoveFocus {
            direction: Direction::Left,
        }
    }
    fn normal() -> Action {
        Action::SwitchToMode {
            input_mode: InputMode::Normal,
        }
    }
    fn fixture() -> Config {
        Config::from_kdl(include_str!("fixtures/leader.kdl"), None)
            .expect("leader fixture must parse")
    }
    #[test]
    fn all_aliases_survive_and_different_action_tails_stay_distinct() {
        let bindings = vec![
            (key('h'), vec![focus(), normal()]),
            (KeyWithModifier::new(BareKey::Left), vec![focus(), normal()]),
            (
                key('H'),
                vec![
                    focus(),
                    Action::SwitchToMode {
                        input_mode: InputMode::Resize,
                    },
                ],
            ),
        ];
        let entries = discover(&bindings);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.iter().map(|e| e.keys.len()).sum::<usize>(), 3);
        let alias = entries.iter().find(|e| e.keys.len() == 2).unwrap();
        assert_eq!(alias.label, "Focus pane left");
        assert!(entries.iter().any(|e| e.label.contains("Resize")));
    }
    #[test]
    fn fixture_uses_resolved_bindings_and_correct_stacked_action() {
        let config = fixture();
        let modes = config.keybinds.to_keybinds_vec();
        let tmux = &modes.iter().find(|(m, _)| *m == InputMode::Tmux).unwrap().1;
        let entries = discover(tmux);
        assert_eq!(
            entries.iter().map(|e| e.keys.len()).sum::<usize>(),
            tmux.len()
        );
        assert!(entries.iter().any(|e| e.label == "New stacked pane"));
        assert!(entries
            .iter()
            .any(|e| e.label == "Toggle fullscreen without UI"));
        assert!(entries
            .iter()
            .any(|e| e.label == "Toggle floating pane visibility"));
        assert!(entries
            .iter()
            .any(|e| e.label == "Toggle pane floating / embedded"));
        assert!(entries.iter().any(|e| e.label == "Send configured input"));
    }
    #[test]
    fn safe_descriptions_never_reveal_configured_values() {
        let config=Config::from_kdl(r#"keybinds clear-defaults=true {
            tmux {
                bind "a" { Run "/FAKE_SECRET/path" "FAKE_SECRET_ARGUMENT"; }
                bind "b" { WriteChars "FAKE_SECRET_INPUT"; }
                bind "c" { MessagePlugin "FAKE_SECRET_PLUGIN" { name "FAKE_SECRET_NAME"; payload "FAKE_SECRET_PAYLOAD"; }; }
                bind "d" { Run "FAKE_SECRET_SECOND"; }
            }
        }"#,None).expect("sensitive fixture parses");
        let modes = config.keybinds.to_keybinds_vec();
        let entries = discover(&modes.iter().find(|(m, _)| *m == InputMode::Tmux).unwrap().1);
        assert_eq!(entries.len(), 4);
        assert!(entries.iter().all(|e| !e.label.contains("FAKE_SECRET")));
        assert!(!format!("{entries:?}").contains("FAKE_SECRET"));
        assert!(entries.iter().any(|e| e.label == "Run configured command"));
        assert!(entries.iter().any(|e| e.label == "Send configured input"));
    }
    #[test]
    fn priorities_put_navigation_and_creation_before_quit() {
        let entries = discover(&[
            (key('q'), vec![Action::Quit]),
            (
                key('s'),
                vec![Action::NewPane {
                    direction: Some(Direction::Down),
                    pane_name: None,
                    start_suppressed: false,
                }],
            ),
            (key('h'), vec![focus()]),
        ]);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].category, Category::Navigation);
        assert_eq!(entries[1].category, Category::Creation);
        assert_eq!(entries[2].category, Category::Destructive);
    }
    #[test]
    fn hostile_display_text_is_sanitized_and_bounded() {
        let value = sanitize_label("a\x1b[2J\n\r\t\u{202e}\u{2066}\u{200b}z", 20);
        assert!(value
            .chars()
            .all(|c| !c.is_control() && !matches!(c, '\u{202e}' | '\u{2066}' | '\u{200b}')));
        assert!(sanitize_label(&"x".repeat(2000), 40).chars().count() <= 40);
        assert!(!key_label(&key('\x1b')).contains('\x1b'));
    }
    #[test]
    fn stock_presets_and_resolved_overrides_do_not_invent_bindings() {
        let defaults = Config::from_default_assets().unwrap();
        for config in [
            defaults.clone(),
            Config::from_kdl("keybinds preset=\"unlock-first\"", Some(defaults)).unwrap(),
            fixture(),
        ] {
            for (_, bindings) in config.keybinds.to_keybinds_vec() {
                assert_eq!(
                    discover(&bindings)
                        .iter()
                        .map(|e| e.keys.len())
                        .sum::<usize>(),
                    bindings.len()
                );
            }
        }
        let config = Config::from_kdl(
            r#"keybinds clear-defaults=true {
            shared { bind "x" { Quit; }; }
            tmux { unbind "x"; bind "h" { MoveFocus "Right"; }; }
        }"#,
            None,
        )
        .unwrap();
        let modes = config.keybinds.to_keybinds_vec();
        let bindings = &modes.iter().find(|(m, _)| *m == InputMode::Tmux).unwrap().1;
        let entries = discover(bindings);
        assert_eq!(
            entries.iter().map(|e| e.keys.len()).sum::<usize>(),
            bindings.len()
        );
        assert!(!entries.iter().any(|e| e.keys.contains(&key('x'))));
        assert!(entries.iter().any(|e| e.label == "Focus pane right"));
    }
    #[test]
    fn harmless_prefix_does_not_hide_a_transition_and_controls_have_distinct_names() {
        let entries = discover(&[(key('a'), vec![Action::NoOp, normal()])]);
        assert!(entries[0].label.contains("Normal"));
        assert_eq!(key_label(&key('\x1b')), "U+001B");
        assert_eq!(
            key_label(&key('\u{202e}').with_ctrl_modifier()),
            "Ctrl U+202E"
        );
    }

    #[test]
    fn unknown_actions_and_empty_sequences_remain_visible() {
        let entries = discover(&[(key('a'), vec![Action::ToggleTrayIcon]), (key('b'), vec![])]);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| !e.label.is_empty()));
        assert!(entries.iter().any(|e| e.label == "ToggleTrayIcon"));
    }
    #[test]
    fn a_return_after_an_explicit_mode_transition_is_not_hidden() {
        let entries = discover(&[(
            key('a'),
            vec![
                focus(),
                Action::SwitchToMode {
                    input_mode: InputMode::Resize,
                },
                normal(),
            ],
        )]);
        assert!(entries[0].label.contains("Resize"));
        assert!(entries[0].label.contains("Normal"));
    }
    #[test]
    fn complex_labels_are_bounded_without_changing_actions() {
        let actions = vec![Action::ToggleTrayIcon; 1000];
        let entries = discover(&[(key('a'), actions)]);
        assert_eq!(entries[0].actions.len(), 1000);
        assert!(entries[0].label.chars().count() <= MAX_LABEL_CHARS);
        assert!(entries[0].label.contains("1000 actions"));
    }

    #[test]
    fn large_alias_maps_keep_every_shortcut_deterministically() {
        let bindings: Vec<_> = (0..5000)
            .map(|n| {
                (
                    KeyWithModifier::new(BareKey::Char(char::from_u32(0x4000 + n).unwrap())),
                    vec![Action::NoOp],
                )
            })
            .collect();
        let entries = discover(&bindings);
        assert_eq!(entries.iter().map(|e| e.keys.len()).sum::<usize>(), 5000);
        assert_eq!(entries.len(), 1);
        let mut reversed = bindings;
        reversed.reverse();
        let other = discover(&reversed);
        assert_eq!(
            entries
                .iter()
                .map(|e| (&e.keys, &e.label))
                .collect::<Vec<_>>(),
            other
                .iter()
                .map(|e| (&e.keys, &e.label))
                .collect::<Vec<_>>()
        );
    }
}
