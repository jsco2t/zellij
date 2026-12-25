use super::interaction::{Gesture, Outcome, Target};
use super::layout::{self, DisplayRow};
use super::model::{self, HelpEntry};
use super::state::{automatic_mode, Visit};
use std::collections::{BTreeMap, BTreeSet};
use zellij_tile::prelude::*;

pub const ROLE: &str = "contextual-help";
pub const TOGGLE: &str = "contextual_help_toggle";
pub const NEXT: &str = "contextual_help_next";
pub const PREVIOUS: &str = "contextual_help_previous";
const COMPLETION: &str = "contextual_help_click";
const MAX_POPUP_COLS: usize = 104;

#[derive(Debug)]
pub enum Effect {
    Open(BTreeMap<String, String>, usize, usize),
    Close(SlotId),
    Run(ContextualHelpBinding, BTreeMap<String, String>),
}

#[derive(Default)]
struct BarConfig {
    enabled: bool,
    delay_ms: u64,
}

#[derive(Default)]
struct Client {
    mode_info: Option<ModeInfo>,
    visit: Visit,
    keybinds: Option<KeybindsVec>,
    entries: Vec<HelpEntry>,
    sidebar_actions: Option<(bool, bool)>,
    rows: Vec<DisplayRow>,
    size: (usize, usize),
    viewport: (usize, usize),
    dirty: bool,
    scroll: usize,
    gesture: Gesture,
    click: Option<u64>,
    footer: Vec<(usize, usize, Target)>,
    requested_size: Option<(usize, usize)>,
}

#[derive(Default)]
pub struct ContextualHelp {
    bars: BTreeMap<SlotId, BarConfig>,
    sidebar_slots: BTreeSet<SlotId>,
    sidebar_clients: BTreeSet<ClientId>,
    slot_tabs: BTreeMap<SlotId, usize>,
    popup_owners: BTreeMap<SlotId, ClientId>,
    clients: BTreeMap<ClientId, Client>,
    next_token: u64,
    effects: Vec<Effect>,
    timers: Vec<f64>,
}

impl ContextualHelp {
    pub fn set_sidebar_focused(&mut self, client: ClientId, focused: bool, now: u64) {
        let changed = if focused {
            self.sidebar_clients.insert(client)
        } else {
            self.sidebar_clients.remove(&client)
        };
        if !changed {
            return;
        }
        if let Some(state) = self.clients.get(&client) {
            let (mode, tab) = (state.visit.mode, state.visit.tab);
            self.close_visit(client, mode, tab);
        }
        if let Some(state) = self.clients.get_mut(&client) {
            state.sidebar_actions = focused.then_some((false, false));
            Self::rebuild(state);
        }
        self.sync(client, now);
    }
    pub fn set_sidebar_actions(&mut self, client: ClientId, availability: (bool, bool)) -> bool {
        let focused = self.sidebar_clients.contains(&client);
        if let Some(state) = self.clients.get_mut(&client) {
            let actions = focused.then_some(availability);
            if state.sidebar_actions != actions {
                state.sidebar_actions = actions;
                Self::rebuild(state);
                return true;
            }
        }
        false
    }
    #[cfg(test)]
    pub fn sidebar_focused(&self, client: ClientId) -> bool {
        self.sidebar_clients.contains(&client)
    }
    pub fn has_slots(&self) -> bool {
        !self.popup_owners.is_empty()
    }
    fn token(&mut self) -> u64 {
        self.next_token = self.next_token.wrapping_add(1);
        self.next_token
    }

    fn config(slot: &Slot) -> BarConfig {
        BarConfig {
            enabled: slot
                .configuration
                .get("contextual_help")
                .map(String::as_str)
                == Some("true"),
            delay_ms: slot
                .configuration
                .get("contextual_help_delay_ms")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0)
                .min(10_000),
        }
    }

    pub fn slot_added(&mut self, slot: &Slot) {
        match slot.configuration.get("role").map(String::as_str) {
            Some("sidebar") if slot.kind == SlotKind::Pane => {
                self.sidebar_slots.insert(slot.id);
                self.bars.insert(
                    slot.id,
                    BarConfig {
                        enabled: true,
                        delay_ms: 0,
                    },
                );
            },
            Some("compact-bar")
                if slot.kind == SlotKind::Pane
                    && slot.configuration.get("is_tooltip").map(String::as_str) != Some("true") =>
            {
                self.bars.insert(slot.id, Self::config(slot));
            },
            Some(ROLE) => {
                let owner = slot
                    .configuration
                    .get("owner_client")
                    .and_then(|v| v.parse::<ClientId>().ok());
                let token = slot
                    .configuration
                    .get("visit_token")
                    .and_then(|v| v.parse::<u64>().ok());
                let accepted = match (owner, token) {
                    (Some(owner), Some(token)) if self.enabled(owner) => {
                        let client = self.clients.get_mut(&owner).unwrap();
                        let mode_matches = slot.configuration.get("origin_mode")
                            == Some(&format!("{:?}", client.visit.mode));
                        let tab_matches = slot
                            .configuration
                            .get("origin_tab")
                            .and_then(|v| v.parse::<usize>().ok())
                            == client.visit.tab;
                        if mode_matches && tab_matches && client.visit.accept(token, slot.id) {
                            client.dirty = true;
                            self.popup_owners.insert(slot.id, owner);
                            true
                        } else {
                            false
                        }
                    },
                    _ => false,
                };
                if !accepted {
                    self.effects.push(Effect::Close(slot.id));
                }
            },
            _ => {},
        }
    }

    fn close_visit(&mut self, client_id: ClientId, mode: InputMode, tab: Option<usize>) {
        let token = self.token();
        let client = self.clients.entry(client_id).or_default();
        if let Some(slot) = client.visit.enter(mode, tab, token) {
            self.popup_owners.remove(&slot);
            self.effects.push(Effect::Close(slot));
        }
        client.scroll = 0;
        client.gesture.cancel();
        client.requested_size = None;
        client.dirty = true;
    }

    pub fn slot_removed(&mut self, slot: SlotId) {
        self.bars.remove(&slot);
        self.sidebar_slots.remove(&slot);
        self.slot_tabs.remove(&slot);
        if let Some(owner) = self.popup_owners.remove(&slot) {
            if let Some(client) = self.clients.get_mut(&owner) {
                if client.visit.slot == Some(slot) {
                    client.visit.slot = None;
                    client.visit.suppressed = true;
                    client.gesture.cancel();
                }
            }
        }
        let disabled: Vec<_> = self
            .clients
            .iter()
            .filter(|(id, _)| !self.enabled(**id))
            .map(|(id, c)| (*id, c.visit.mode, c.visit.tab))
            .collect();
        for (id, mode, tab) in disabled {
            self.close_visit(id, mode, tab);
        }
    }

    pub fn client_disconnected(&mut self, client: ClientId) {
        self.sidebar_clients.remove(&client);
        if let Some(client) = self.clients.remove(&client) {
            if let Some(slot) = client.visit.slot {
                self.popup_owners.remove(&slot);
                self.effects.push(Effect::Close(slot));
            }
        }
    }

    fn rebuild(client: &mut Client) {
        client.entries = client
            .keybinds
            .as_ref()
            .and_then(|modes| modes.iter().find(|(mode, _)| *mode == client.visit.mode))
            .map(|(_, bindings)| model::discover(bindings))
            .unwrap_or_default();
        if client.visit.mode == InputMode::Normal {
            if let Some((rename, create)) = client.sidebar_actions {
                client.entries.clear();
                for (available, key, label, category) in [
                    (
                        rename,
                        'r',
                        "Rename selected session, tab or pane",
                        model::Category::Session,
                    ),
                    (
                        create,
                        'c',
                        "Create tab in selected session",
                        model::Category::Creation,
                    ),
                ] {
                    if available {
                        client.entries.push(HelpEntry {
                            keys: vec![KeyWithModifier::new(BareKey::Char(key))],
                            actions: vec![],
                            label: label.into(),
                            category,
                        });
                    }
                }
            }
        }
        client.scroll = 0;
        client.gesture.cancel();
        client.dirty = true;
    }

    fn delay(&self, client: ClientId) -> Option<u64> {
        let tab = self.clients.get(&client)?.visit.tab?;
        self.bars
            .iter()
            .find(|(id, c)| {
                c.enabled
                    && self.slot_tabs.get(id) == Some(&tab)
                    && (!self.sidebar_slots.contains(id) || self.sidebar_clients.contains(&client))
            })
            .map(|(_, c)| c.delay_ms)
    }

    pub fn enabled(&self, client: ClientId) -> bool {
        self.delay(client).is_some()
    }

    fn sync(&mut self, client_id: ClientId, now: u64) {
        let Some(delay) = self.delay(client_id) else {
            if let Some(client) = self.clients.get(&client_id) {
                if client.visit.slot.is_some() || client.visit.pending || client.visit.due.is_some()
                {
                    self.close_visit(client_id, client.visit.mode, client.visit.tab);
                }
            }
            return;
        };
        let Some(client) = self.clients.get_mut(&client_id) else {
            return;
        };
        let Some(info) = &client.mode_info else {
            return;
        };
        let wanted = client.visit.manual
            || (automatic_mode(info.mode, info.base_mode.unwrap_or(InputMode::Normal))
                && (!self.sidebar_clients.contains(&client_id) || info.mode == InputMode::Tmux));
        if !wanted || client.visit.suppressed || client.visit.pending || client.visit.slot.is_some()
        {
            return;
        }
        if !client.visit.manual && delay > 0 {
            match client.visit.due {
                None => {
                    client.visit.due = Some(now.saturating_add(delay));
                    self.timers.push(delay as f64 / 1000.0);
                    return;
                },
                Some(due) if due > now => return,
                _ => {},
            }
        }
        let Some(tab) = client.visit.tab else {
            return;
        };
        if !client.visit.request() {
            return;
        }
        let width = client.viewport.0.clamp(1, MAX_POPUP_COLS);
        let height = client.viewport.1.clamp(1, 24);
        self.effects.push(Effect::Open(
            BTreeMap::from([
                ("role".into(), ROLE.into()),
                ("owner_client".into(), client_id.to_string()),
                ("origin_mode".into(), format!("{:?}", client.visit.mode)),
                ("origin_tab".into(), tab.to_string()),
                ("visit_token".into(), client.visit.token.to_string()),
            ]),
            width,
            height,
        ));
    }

    pub fn update(&mut self, event: &Event, context: EventContext, now: u64) -> RenderResponse {
        if matches!(event, Event::ClientTimer(_)) {
            return self.timer(context, now);
        }
        if let Event::PaneUpdate(manifest) = event {
            self.slot_tabs.clear();
            for (tab, panes) in &manifest.panes {
                for pane in panes
                    .iter()
                    .filter(|p| p.is_plugin && self.bars.contains_key(&p.id))
                {
                    self.slot_tabs.insert(pane.id, *tab);
                }
            }
        }
        if let Event::PluginConfigurationChanged(configuration) = event {
            if let Some(slot) = context
                .slot_id
                .filter(|slot| self.bars.contains_key(slot) && !self.sidebar_slots.contains(slot))
            {
                self.bars.insert(
                    slot,
                    Self::config(&Slot {
                        id: slot,
                        kind: SlotKind::Pane,
                        configuration: configuration.clone(),
                    }),
                );
            }
            // Shared alias reloads have a slot but no acting client. Closing
            // existing views is safe here; opening a view still needs that
            // client's ordinary event context.
            let disabled: Vec<_> = self
                .clients
                .iter()
                .filter(|(id, _)| !self.enabled(**id))
                .map(|(id, client)| (*id, client.visit.mode, client.visit.tab))
                .collect();
            for (id, mode, tab) in disabled {
                self.close_visit(id, mode, tab);
            }
        }
        if !self.bars.values().any(|bar| bar.enabled)
            && !self.clients.values().any(|client| {
                client.visit.slot.is_some() || client.visit.pending || client.visit.due.is_some()
            })
        {
            return RenderResponse::Nothing;
        }
        let Some(client_id) = context.client_id else {
            return RenderResponse::Nothing;
        };
        match event {
            Event::ModeUpdate(info) => {
                let old_mode = self.clients.get(&client_id).map(|c| c.visit.mode);
                if old_mode != Some(info.mode) {
                    let tab = self.clients.get(&client_id).and_then(|c| c.visit.tab);
                    self.close_visit(client_id, info.mode, tab);
                }
                let client = self.clients.entry(client_id).or_default();
                let changed = client.mode_info.as_ref() != Some(info);
                client.mode_info = Some(info.clone());
                if old_mode != Some(info.mode) {
                    Self::rebuild(client);
                }
                if changed {
                    client.dirty = true;
                    client.gesture.cancel();
                }
            },
            Event::TabUpdate(tabs) => {
                let tab = tabs.iter().find(|t| t.active);
                let current_tab = tab.map(|t| t.position);
                let old_tab = self.clients.get(&client_id).and_then(|c| c.visit.tab);
                if current_tab != old_tab {
                    let mode = self
                        .clients
                        .get(&client_id)
                        .map(|c| c.visit.mode)
                        .unwrap_or_default();
                    self.close_visit(client_id, mode, current_tab);
                }
                let client = self.clients.entry(client_id).or_default();
                let viewport = tab
                    .map(|t| (t.viewport_columns, t.viewport_rows))
                    .unwrap_or((0, 0));
                if client.viewport != viewport {
                    client.viewport = viewport;
                    client.dirty = true;
                    client.gesture.cancel();
                }
            },
            Event::ResolvedKeybinds(bindings) => {
                let client = self.clients.entry(client_id).or_default();
                if &client.keybinds != bindings {
                    client.keybinds = bindings.clone();
                    Self::rebuild(client);
                }
            },
            Event::Mouse(mouse) => {
                if let Some(slot) = context.slot_id {
                    if self.popup_owners.get(&slot) == Some(&client_id) {
                        self.mouse(client_id, mouse);
                    }
                }
            },
            Event::ActionComplete(_, _, completion) => {
                if let Some(client) = self.clients.get_mut(&client_id) {
                    if completion
                        .get(COMPLETION)
                        .and_then(|v| v.parse::<u64>().ok())
                        == client.click
                        && client.click.is_some()
                    {
                        client.click = None;
                    }
                }
            },
            _ => {},
        }
        self.sync(client_id, now);
        if self.clients.get(&client_id).is_some_and(|client| {
            client.visit.slot.is_some() || client.visit.pending || client.visit.due.is_some()
        }) {
            RenderResponse::Client(client_id)
        } else {
            RenderResponse::Nothing
        }
    }

    pub fn toggle(&mut self, client_id: ClientId, now: u64) {
        if !self.enabled(client_id) {
            return;
        }
        let token = self.token();
        let client = self.clients.get_mut(&client_id).unwrap();
        if !client.visit.toggle(token) {
            if let Some(slot) = client.visit.slot.take() {
                self.popup_owners.remove(&slot);
                self.effects.push(Effect::Close(slot));
            }
        }
        client.gesture.cancel();
        self.sync(client_id, now);
    }

    pub fn pipe(&mut self, message: &PipeMessage, context: EventContext, now: u64) -> bool {
        let Some(client) = context.client_id else {
            return false;
        };
        if !message.is_private || !self.enabled(client) {
            return false;
        }
        match message.name.as_str() {
            TOGGLE | "toggle_tooltip" => self.toggle(client, now),
            NEXT => self.page(client, true),
            PREVIOUS => self.page(client, false),
            _ => return false,
        }
        true
    }

    pub fn timer(&mut self, context: EventContext, now: u64) -> RenderResponse {
        if let Some(client) = context.client_id {
            self.sync(client, now);
            RenderResponse::Client(client)
        } else {
            RenderResponse::Nothing
        }
    }

    fn scroll(client: &mut Client, delta: isize) {
        let max_scroll = client
            .rows
            .len()
            .saturating_sub(client.size.0.saturating_sub(3).max(1));
        client.scroll = client.scroll.saturating_add_signed(delta).min(max_scroll);
    }

    fn page(&mut self, client_id: ClientId, forward: bool) {
        if let Some(client) = self.clients.get_mut(&client_id) {
            client.gesture.cancel();
            let page = client
                .size
                .0
                .saturating_sub(3)
                .max(1)
                .min(isize::MAX as usize) as isize;
            Self::scroll(client, if forward { page } else { -page });
        }
    }

    fn target(client: &Client, mouse: &Mouse) -> Option<Target> {
        let (row, col) = mouse.position()?;
        if row == client.size.0.saturating_sub(2) {
            return client
                .footer
                .iter()
                .find(|(start, end, _)| col >= *start && col < *end)
                .map(|(_, _, target)| *target);
        }
        if row == 0 || row >= client.size.0.saturating_sub(2) || col < 2 {
            return None;
        }
        let row = client.rows.get(client.scroll + row - 1)?;
        row.regions
            .iter()
            .find(|r| col - 2 >= r.start && col - 2 < r.end)
            .map(|r| Target::Entry(r.entry))
    }

    fn mouse(&mut self, client_id: ClientId, mouse: &Mouse) {
        let outcome = {
            let client = self.clients.get_mut(&client_id).unwrap();
            let target = Self::target(client, mouse);
            client.gesture.event(mouse, target)
        };
        match outcome {
            Outcome::Scroll(delta) => {
                Self::scroll(self.clients.get_mut(&client_id).unwrap(), delta)
            },
            Outcome::Activate(Target::Next) => self.page(client_id, true),
            Outcome::Activate(Target::Previous) => self.page(client_id, false),
            Outcome::Activate(Target::Hide) => self.toggle(client_id, crate::timers::now_ms()),
            Outcome::Activate(Target::Entry(index)) => {
                let nonce = self.token();
                let client = self.clients.get_mut(&client_id).unwrap();
                if client.click.is_some() || client.dirty {
                    return;
                }
                let Some(entry) = client.entries.get(index) else {
                    return;
                };
                let Some(key) = entry.keys.first() else {
                    return;
                };
                // Local sidebar hints describe direct plugin input, not resolved
                // server bindings. They remain read-only when clicked.
                if entry.actions.is_empty() {
                    return;
                }
                client.click = Some(nonce);
                self.effects.push(Effect::Run(
                    ContextualHelpBinding {
                        mode: client.visit.mode,
                        key: key.clone(),
                        actions: entry.actions.clone(),
                    },
                    BTreeMap::from([(COMPLETION.into(), nonce.to_string())]),
                ));
            },
            Outcome::None => {},
        }
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }
    pub fn take_timers(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.timers)
    }

    pub fn render(&mut self, rows: usize, cols: usize, slot: SlotId, client_id: ClientId) {
        if self.popup_owners.get(&slot) != Some(&client_id) || rows == 0 || cols == 0 {
            return;
        }
        let Some(client) = self.clients.get_mut(&client_id) else {
            return;
        };
        let width = cols.saturating_sub(4).max(1);
        if client.dirty || client.size != (rows, cols) {
            client.rows = layout::layout(&client.entries, width);
            client.size = (rows, cols);
            client.gesture.cancel();
            client.dirty = false;
        }
        let capacity = rows.saturating_sub(3).max(1);
        client.scroll = client
            .scroll
            .min(client.rows.len().saturating_sub(capacity));
        let wanted = (
            client.viewport.0.clamp(1, MAX_POPUP_COLS),
            client
                .rows
                .len()
                .saturating_add(3)
                .max(4)
                .min(client.viewport.1.clamp(1, 24)),
        );
        if client.requested_size != Some(wanted) {
            client.requested_size = Some(wanted);

            if wanted != (cols, rows) {
                set_popup_size(wanted.0, wanted.1);
            }
        }
        let mut title =
            if client.visit.mode == InputMode::Normal && client.sidebar_actions.is_some() {
                "SIDEBAR".to_owned()
            } else {
                format!("{:?}", client.visit.mode).to_uppercase()
            };
        if let Some(keys) = client
            .keybinds
            .as_ref()
            .and_then(|modes| modes.iter().find(|(mode, _)| *mode == InputMode::Normal))
        {
            if let Some((key, _)) = keys.1.iter().find(|(_, actions)| actions.iter().any(|action|
                matches!(action, actions::Action::SwitchToMode { input_mode } if *input_mode == client.visit.mode))) {
                title.push_str(" · "); title.push_str(&model::key_label(key));
            }
        }
        if cols < 5 || rows < 4 {
            emit(&layout::fit_cells("+ Help", cols), 0, 0, cols, true);
            client.footer.clear();
            return;
        }
        let inner = cols - 2;
        let title = layout::fit_cells(&format!(" {} ", title), inner);
        emit(
            &format!(
                "┌{}{}┐",
                title,
                "─".repeat(inner.saturating_sub(zellij_tile::graphemes::display_width(&title)))
            ),
            0,
            0,
            cols,
            true,
        );
        for row in 1..rows - 1 {
            emit("│", 0, row, 1, true);
            emit("│", cols - 1, row, 1, true);
        }
        emit(&format!("└{}┘", "─".repeat(inner)), 0, rows - 1, cols, true);
        if client.keybinds.is_none() {
            emit(
                &layout::fit_cells("Keymap not available yet", width),
                2,
                1,
                width,
                false,
            );
        } else if client.entries.is_empty() {
            emit(
                &layout::fit_cells("No bindings in this mode", width),
                2,
                1,
                width,
                false,
            );
        } else {
            for (index, row) in client
                .rows
                .iter()
                .skip(client.scroll)
                .take(capacity)
                .enumerate()
            {
                emit(&row.text, 2, index + 1, width, row.regions.is_empty());
            }
        }
        client.footer.clear();
        let mut footer = String::new();
        for (label, target) in [
            ("<", Target::Previous),
            (">", Target::Next),
            ("Hide", Target::Hide),
        ] {
            let start = zellij_tile::graphemes::display_width(&footer);
            if start + label.len() > width {
                break;
            }
            footer.push_str(label);
            client
                .footer
                .push((start + 2, start + label.len() + 2, target));
            footer.push(' ');
        }
        let last = (client.scroll + capacity).min(client.rows.len());
        let first = if client.rows.is_empty() {
            0
        } else {
            client.scroll + 1
        };
        footer.push_str(&format!("{first}-{last}/{}", client.rows.len()));
        if client.rows.len() > capacity {
            footer.push_str(" drag/wheel");
        }
        if let Some(modes) = &client.keybinds {
            if let Some((_, bindings)) = modes.iter().find(|(mode, _)| *mode == client.visit.mode) {
                for (name, label) in [(NEXT, "next"), (PREVIOUS, "prev"), (TOGGLE, "hide")] {
                    if let Some((key, _)) = bindings.iter().find(|(_, actions)| actions.iter().any(|action|
                        matches!(action, actions::Action::KeybindPipe { name: Some(pipe_name), .. } if pipe_name == name))) {
                        footer.push_str(&format!(" {} {label}", model::key_label(key)));
                    }
                }
            }
        }
        emit(&layout::fit_cells(&footer, width), 2, rows - 2, width, true);
    }

    pub fn flush(&mut self) {
        for effect in self.take_effects() {
            match effect {
                Effect::Open(config, cols, rows) => open_plugin_popup_with_options(
                    "zellij:bars",
                    config,
                    0,
                    0,
                    cols,
                    rows,
                    PopupOptions::default()
                        .focused(false)
                        .corner(PopupCorner::BottomRight),
                ),
                Effect::Close(slot) => {
                    let _ = close_slot(slot);
                },
                Effect::Run(binding, context) => run_keybinding(binding, context),
            }
        }
    }
}

fn emit(text: &str, x: usize, y: usize, width: usize, emphasis: bool) {
    let text = if emphasis {
        Text::from(text).color_all(2)
    } else {
        Text::from(text)
    };
    crate::output::emit(&serialize_text_with_coordinates(
        &text,
        x,
        y,
        Some(width),
        Some(1),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use zellij_tile::prelude::actions::Action;

    fn context(client: ClientId) -> EventContext {
        EventContext {
            client_id: Some(client),
            slot_id: None,
        }
    }
    fn mode(mode: InputMode) -> Event {
        Event::ModeUpdate(ModeInfo {
            mode,
            base_mode: Some(InputMode::Normal),
            ..Default::default()
        })
    }
    fn setup(delay: u64) -> ContextualHelp {
        let mut help = ContextualHelp::default();
        help.slot_added(&Slot {
            id: 10,
            kind: SlotKind::Pane,
            configuration: BTreeMap::from([
                ("role".into(), "compact-bar".into()),
                ("contextual_help".into(), "true".into()),
                ("contextual_help_delay_ms".into(), delay.to_string()),
            ]),
        });
        help.update(
            &Event::PaneUpdate(PaneManifest {
                panes: std::collections::HashMap::from([(
                    0,
                    vec![PaneInfo {
                        id: 10,
                        is_plugin: true,
                        ..Default::default()
                    }],
                )]),
            }),
            context(1),
            0,
        );
        help.update(
            &Event::TabUpdate(vec![TabInfo {
                position: 0,
                active: true,
                viewport_rows: 23,
                viewport_columns: 80,
                ..Default::default()
            }]),
            context(1),
            0,
        );
        help.update(&mode(InputMode::Normal), context(1), 0);
        help.take_effects();
        help
    }
    fn open(help: &mut ContextualHelp) -> BTreeMap<String, String> {
        help.take_effects()
            .into_iter()
            .find_map(|effect| match effect {
                Effect::Open(config, cols, rows) => {
                    assert!((1..=MAX_POPUP_COLS).contains(&cols));
                    assert!((1..=24).contains(&rows));
                    Some(config)
                },
                _ => None,
            })
            .expect("a contextual popup was requested")
    }
    fn attach(help: &mut ContextualHelp, config: BTreeMap<String, String>, slot: SlotId) {
        help.slot_added(&Slot {
            id: slot,
            kind: SlotKind::Pane,
            configuration: config,
        });
    }

    #[test]
    fn tmux_opens_once_and_normal_closes_without_touching_bindings() {
        let mut help = setup(0);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        let config = open(&mut help);
        assert_eq!(config["origin_mode"], "Tmux");
        attach(&mut help, config, 20);
        help.update(&mode(InputMode::Tmux), context(1), 2);
        assert!(help.take_effects().is_empty());
        help.update(&mode(InputMode::Normal), context(1), 3);
        assert!(matches!(
            help.take_effects().as_slice(),
            [Effect::Close(20)]
        ));
    }

    #[test]
    fn pending_old_visit_is_rejected_and_cannot_consume_current_visit() {
        let mut help = setup(0);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        let old = open(&mut help);
        help.update(&mode(InputMode::Normal), context(1), 2);
        help.update(&mode(InputMode::Tmux), context(1), 3);
        let new = open(&mut help);
        attach(&mut help, old, 20);
        assert!(matches!(
            help.take_effects().as_slice(),
            [Effect::Close(20)]
        ));
        attach(&mut help, new, 21);
        assert_eq!(help.clients[&1].visit.slot, Some(21));
    }

    #[test]
    fn dismissal_survives_redraw_and_reload_until_mode_exit() {
        let mut help = setup(0);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        let config = open(&mut help);
        attach(&mut help, config, 20);
        help.toggle(1, 2);
        help.take_effects();
        help.update(&mode(InputMode::Tmux), context(1), 3);
        help.update(&Event::ResolvedKeybinds(Some(vec![])), context(1), 4);
        assert!(help.take_effects().is_empty());
        assert!(help.clients[&1].visit.suppressed);
        help.update(&mode(InputMode::Normal), context(1), 5);
        help.update(&mode(InputMode::Tmux), context(1), 6);
        open(&mut help);
    }

    #[test]
    fn delay_cancels_on_text_entry_and_manual_dismissal() {
        let mut help = setup(100);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        assert!(help.take_effects().is_empty());
        assert_eq!(help.take_timers().len(), 1);
        help.update(&mode(InputMode::EnterSearch), context(1), 2);
        help.timer(context(1), 200);
        assert!(help.take_effects().is_empty());
        help.update(&mode(InputMode::Tmux), context(1), 300);
        help.toggle(1, 301);
        help.timer(context(1), 500);
        assert!(help.take_effects().is_empty());
        assert!(help.clients[&1].visit.suppressed);
    }

    #[test]
    fn unavailable_metadata_clears_entries_and_empty_metadata_is_known() {
        let mut help = setup(0);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        help.take_effects();
        help.update(
            &Event::ResolvedKeybinds(Some(vec![(
                InputMode::Tmux,
                vec![(
                    KeyWithModifier::new(BareKey::Char('x')),
                    vec![Action::CloseFocus],
                )],
            )])),
            context(1),
            2,
        );
        assert_eq!(help.clients[&1].entries.len(), 1);
        help.update(&Event::ResolvedKeybinds(None), context(1), 3);
        assert!(help.clients[&1].entries.is_empty());
        assert!(help.clients[&1].keybinds.is_none());
        help.update(&Event::ResolvedKeybinds(Some(vec![])), context(1), 4);
        assert_eq!(help.clients[&1].keybinds, Some(vec![]));
    }

    #[test]
    fn client_disconnect_does_not_reuse_a_pending_request() {
        let mut help = setup(0);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        let old = open(&mut help);
        help.client_disconnected(1);
        attach(&mut help, old, 20);
        assert!(matches!(
            help.take_effects().as_slice(),
            [Effect::Close(20)]
        ));
        assert!(!help.clients.contains_key(&1));
    }

    #[test]
    fn broadcast_disablement_closes_all_clients_and_invalidates_pending_slots() {
        let mut help = setup(0);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        let first = open(&mut help);
        attach(&mut help, first, 20);
        help.update(
            &Event::TabUpdate(vec![TabInfo {
                position: 0,
                active: true,
                viewport_rows: 23,
                viewport_columns: 80,
                ..Default::default()
            }]),
            context(2),
            1,
        );
        help.update(&mode(InputMode::Tmux), context(2), 1);
        let pending = open(&mut help);
        help.update(
            &Event::PluginConfigurationChanged(BTreeMap::from([
                ("role".into(), "compact-bar".into()),
                ("contextual_help".into(), "false".into()),
            ])),
            EventContext {
                slot_id: Some(10),
                client_id: None,
            },
            2,
        );
        assert!(matches!(
            help.take_effects().as_slice(),
            [Effect::Close(20)]
        ));
        assert!(!help.clients[&1].visit.pending && help.clients[&1].visit.slot.is_none());
        assert!(!help.clients[&2].visit.pending);
        attach(&mut help, pending, 21);
        assert!(matches!(
            help.take_effects().as_slice(),
            [Effect::Close(21)]
        ));
    }

    fn displayed() -> ContextualHelp {
        let mut help = setup(0);
        help.update(&mode(InputMode::Tmux), context(1), 1);
        let config = open(&mut help);
        attach(&mut help, config, 20);
        let bindings = (0..40)
            .map(|i| {
                (
                    KeyWithModifier::new(BareKey::Char(char::from_u32(0x61 + i).unwrap())),
                    vec![
                        Action::GoToTab { index: i },
                        Action::SwitchToMode {
                            input_mode: InputMode::Normal,
                        },
                    ],
                )
            })
            .collect();
        help.update(
            &Event::ResolvedKeybinds(Some(vec![(InputMode::Tmux, bindings)])),
            context(1),
            2,
        );
        help.render(12, 40, 20, 1);
        help.take_effects();
        help
    }

    fn first_cell(help: &ContextualHelp) -> (isize, usize) {
        help.clients[&1]
            .rows
            .iter()
            .enumerate()
            .find_map(|(row, r)| {
                r.regions
                    .first()
                    .map(|region| ((row + 1) as isize, region.start + 2))
            })
            .expect("a command is laid out")
    }

    fn mouse(help: &mut ContextualHelp, event: Mouse) {
        help.update(
            &Event::Mouse(event),
            EventContext {
                client_id: Some(1),
                slot_id: Some(20),
            },
            3,
        );
    }

    #[test]
    fn phone_view_reports_overflow_and_drag_reaches_more_without_actions() {
        let _host = crate::test_host::bind();
        let mut help = displayed();
        assert!(help.clients[&1].rows.len() > 9);
        assert!(help.clients[&1]
            .footer
            .iter()
            .any(|(_, _, target)| *target == Target::Next));
        let (row, col) = first_cell(&help);
        mouse(&mut help, Mouse::LeftClick(row + 3, col));
        mouse(&mut help, Mouse::Hold(row, col));
        mouse(&mut help, Mouse::Release(row, col));
        assert!(help.clients[&1].scroll > 0);
        assert!(help.take_effects().is_empty());
    }

    #[test]
    fn duplicate_metadata_keeps_scrolled_view_and_pending_tap_intact() {
        let _host = crate::test_host::bind();
        let mut help = displayed();
        help.page(1, true);
        let scroll = help.clients[&1].scroll;
        assert!(scroll > 0);
        let (row, col) = help.clients[&1]
            .rows
            .iter()
            .skip(scroll)
            .enumerate()
            .find_map(|(row, r)| {
                r.regions
                    .first()
                    .map(|region| ((row + 1) as isize, region.start + 2))
            })
            .unwrap();
        mouse(&mut help, Mouse::LeftClick(row, col));
        let same = help.clients[&1].keybinds.clone();
        help.update(&Event::ResolvedKeybinds(same), context(1), 4);
        assert_eq!(help.clients[&1].scroll, scroll);
        mouse(&mut help, Mouse::Release(row, col));
        assert!(matches!(help.take_effects().as_slice(), [Effect::Run(..)]));
    }

    #[test]
    fn accepted_click_is_exact_and_completion_survives_popup_closure() {
        let _host = crate::test_host::bind();
        let mut help = displayed();
        let (row, col) = first_cell(&help);
        mouse(&mut help, Mouse::LeftClick(row, col));
        assert!(help.take_effects().is_empty());
        mouse(&mut help, Mouse::Release(row, col));
        let effects = help.take_effects();
        let Effect::Run(binding, completion) = &effects[0] else {
            panic!("expected a deliberate clicked binding");
        };
        assert_eq!(binding.actions.len(), 2);
        assert_eq!(binding.mode, InputMode::Tmux);
        mouse(&mut help, Mouse::LeftClick(row, col));
        mouse(&mut help, Mouse::Release(row, col));
        assert!(help.take_effects().is_empty());
        help.update(&mode(InputMode::Normal), context(1), 4);
        assert!(help.clients[&1].click.is_some());
        help.update(
            &Event::ActionComplete(Action::NoOp, None, completion.clone()),
            context(1),
            5,
        );
        assert!(help.clients[&1].click.is_none());
    }

    #[test]
    fn metadata_reload_and_resize_cancel_pending_activation() {
        let _host = crate::test_host::bind();
        let mut help = displayed();
        let (row, col) = first_cell(&help);
        mouse(&mut help, Mouse::LeftClick(row, col));
        help.update(&Event::ResolvedKeybinds(None), context(1), 4);
        mouse(&mut help, Mouse::Release(row, col));
        assert!(help.take_effects().is_empty());
        help.render(12, 40, 20, 1);
        assert!(help.clients[&1].rows.is_empty());
        assert!(help.clients[&1].keybinds.is_none());
    }

    #[test]
    fn shared_state_routes_enabled_bars_to_contextual_help() {
        let (_host, commands) = crate::test_host::recording();
        let mut state = crate::State::default();
        state.slot_added(Slot {
            id: 10,
            kind: SlotKind::Pane,
            configuration: BTreeMap::from([
                ("role".into(), "compact-bar".into()),
                ("contextual_help".into(), "true".into()),
            ]),
        });
        state.update(
            Event::PaneUpdate(PaneManifest {
                panes: std::collections::HashMap::from([(
                    0,
                    vec![PaneInfo {
                        id: 10,
                        is_plugin: true,
                        ..Default::default()
                    }],
                )]),
            }),
            context(1),
        );
        state.update(
            Event::TabUpdate(vec![TabInfo {
                position: 0,
                active: true,
                viewport_rows: 23,
                viewport_columns: 80,
                ..Default::default()
            }]),
            context(1),
        );
        state.update(mode(InputMode::Tmux), context(1));
        assert!(commands
            .lock()
            .unwrap()
            .iter()
            .any(|effect| matches!(effect, PluginCommand::OpenPluginPopup { .. })));
    }
    #[test]
    fn sidebar_provider_enables_help_only_for_focused_client() {
        let mut help = setup(0);
        help.slot_removed(10);
        help.slot_added(&Slot {
            id: 30,
            kind: SlotKind::Pane,
            configuration: BTreeMap::from([("role".into(), "sidebar".into())]),
        });
        help.update(
            &Event::PaneUpdate(PaneManifest {
                panes: std::collections::HashMap::from([(
                    0,
                    vec![PaneInfo {
                        id: 30,
                        is_plugin: true,
                        ..Default::default()
                    }],
                )]),
            }),
            context(1),
            1,
        );
        help.update(&mode(InputMode::Tmux), context(1), 2);
        assert!(
            !help.enabled(1),
            "sidebar must not enable content help implicitly"
        );
        help.set_sidebar_focused(1, true, 3);
        assert!(help.enabled(1));
        open(&mut help);
        help.set_sidebar_focused(1, false, 4);
        assert!(!help.enabled(1));
    }

    #[test]
    fn sidebar_manual_help_and_tmux_help_are_available() {
        let mut help = setup(0);
        help.set_sidebar_focused(1, true, 1);
        help.toggle(1, 2);
        let config = open(&mut help);
        assert_eq!(config["origin_mode"], "Normal");
        attach(&mut help, config, 20);
        help.update(&mode(InputMode::Tmux), context(1), 3);
        let config = open(&mut help);
        assert_eq!(config["origin_mode"], "Tmux");
        assert!(!help.sidebar_focused(2));
    }

    #[test]
    fn sidebar_focus_preserves_configured_modes_and_independent_clients() {
        let mut help = setup(0);
        help.set_sidebar_focused(1, true, 1);
        help.set_sidebar_actions(1, (true, true));
        help.toggle(1, 2);
        let configuration = open(&mut help);
        attach(&mut help, configuration, 20);
        assert_eq!(help.clients[&1].entries.len(), 2);
        assert!(help.clients[&1]
            .entries
            .iter()
            .all(|e| e.actions.is_empty()));
        help.update(
            &Event::ResolvedKeybinds(Some(vec![(
                InputMode::Tmux,
                vec![(
                    KeyWithModifier::new(BareKey::Char('x')),
                    vec![Action::Detach],
                )],
            )])),
            context(1),
            3,
        );
        help.update(&mode(InputMode::Tmux), context(1), 4);
        assert_eq!(help.clients[&1].entries.len(), 1);
        assert_eq!(
            help.clients[&1].entries[0].keys[0].bare_key,
            BareKey::Char('x')
        );
        help.update(
            &Event::TabUpdate(vec![TabInfo {
                position: 0,
                active: true,
                ..Default::default()
            }]),
            context(2),
            5,
        );
        help.update(&mode(InputMode::Pane), context(2), 6);
        assert!(help.enabled(2));
        assert!(!help.sidebar_focused(2));
        help.update(&mode(InputMode::Normal), context(1), 7);
        assert_eq!(help.clients[&1].entries.len(), 2);
        help.set_sidebar_actions(1, (false, false));
        assert!(help.clients[&1].entries.is_empty());
        help.set_sidebar_focused(1, false, 8);
        assert!(help.clients[&1].sidebar_actions.is_none());
    }
    #[test]
    fn sidebar_focus_is_routed_through_shared_state_before_automatic_help() {
        let (_host, commands) = crate::test_host::recording();
        let mut state = crate::State::default();
        state.slot_added(Slot {
            id: 10,
            kind: SlotKind::Pane,
            configuration: BTreeMap::from([
                ("role".into(), "compact-bar".into()),
                ("contextual_help".into(), "true".into()),
            ]),
        });
        state.slot_added(Slot {
            id: 30,
            kind: SlotKind::Pane,
            configuration: BTreeMap::from([("role".into(), "sidebar".into())]),
        });
        state.update(
            Event::PaneUpdate(PaneManifest {
                panes: [(
                    0,
                    vec![
                        PaneInfo {
                            id: 10,
                            is_plugin: true,
                            ..Default::default()
                        },
                        PaneInfo {
                            id: 30,
                            is_plugin: true,
                            ..Default::default()
                        },
                    ],
                )]
                .into_iter()
                .collect(),
            }),
            context(1),
        );
        state.update(
            Event::TabUpdate(vec![TabInfo {
                position: 0,
                active: true,
                viewport_rows: 23,
                viewport_columns: 80,
                ..Default::default()
            }]),
            context(1),
        );
        commands.lock().unwrap().clear();
        state.sidebar.test_focused_clients.insert(1);
        state.update(mode(InputMode::Pane), context(1));
        assert!(!commands
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, PluginCommand::OpenPluginPopup { .. })));
        state.sidebar.test_focused_clients.remove(&1);
        state.update(mode(InputMode::Pane), context(1));
        assert!(commands
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, PluginCommand::OpenPluginPopup { .. })));
    }
}
