//! A selectable, left-hand navigation surface. Geometry is shared by its pane slots;
//! cursor, mode and the current-session overlays belong to the viewing client.
use crate::{session_indicator::SessionIndicator, ClientSeed};
use std::collections::{BTreeMap, BTreeSet};
use zellij_tile::graphemes::display_width;
use zellij_tile::prelude::*;

pub const TOGGLE_PIPE: &str = "sidebar_toggle";
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Inbox,
    Session(String),
    Tab(String, usize),
    Pane(String, usize, PaneId),
}
#[derive(Debug, Clone)]
struct Row {
    node: Option<Node>,
    text: String,
    active: bool,
    attention: bool,
}
#[derive(Debug, Default)]
struct Client {
    mode: ModeInfo,
    tabs: Option<Vec<TabInfo>>,
    panes: Option<PaneManifest>,
    cursor: Option<Node>,
    offset: usize,
    last_content: BTreeMap<usize, PaneId>,
}
#[derive(Debug)]
struct SlotConfig {
    width: usize,
    collapsed_width: usize,
    auto_collapse_below: Option<usize>,
    toggle: KeyWithModifier,
}
impl SlotConfig {
    fn new(config: &BTreeMap<String, String>) -> Self {
        Self {
            width: config
                .get("width")
                .and_then(|s| s.parse().ok())
                .filter(|w| *w >= 5)
                .unwrap_or(22),
            collapsed_width: config
                .get("collapsed_width")
                .and_then(|s| s.parse().ok())
                .filter(|w| matches!(*w, 3 | 4))
                .unwrap_or(4),
            auto_collapse_below: config
                .get("auto_collapse_below")
                .and_then(|value| value.parse().ok())
                .filter(|columns| *columns > 0),
            toggle: config
                .get("toggle_key")
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| "Tab".parse().unwrap()),
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
enum Intent {
    Width(SlotId, usize),
    Focus(PaneId),
    Switch(String, usize, Option<PaneId>),
    Inbox(usize, usize),
    Exit,
    Preview(String),
}
#[derive(Debug, Default)]
pub struct Sidebar {
    slots: BTreeMap<SlotId, SlotConfig>,
    sessions: Vec<SessionInfo>,
    summaries: Vec<SessionSuggestion>,
    previews: BTreeMap<String, Vec<SessionPreviewTab>>,
    pending_previews: BTreeSet<String>,
    timer_requests: Vec<f64>,
    clients: BTreeMap<ClientId, Client>,
    compact: bool,
    broadcast_panes: Option<PaneManifest>,
    broadcast_mode: Option<ModeInfo>,
    broadcast_tabs: Option<Vec<TabInfo>>,
    dimensions: BTreeMap<(SlotId, ClientId), (usize, usize)>,
    opening_decisions: BTreeSet<(SlotId, ClientId)>,
    indicator: SessionIndicator,
    focused_panes: std::cell::RefCell<BTreeMap<ClientId, (usize, PaneId)>>,
    preview_requests: BTreeSet<String>,
    frame_pending: bool,
    frame_dirty: bool,
    frame_timers: Vec<f64>,
    row_cache: std::cell::RefCell<BTreeMap<(ClientId, bool), std::rc::Rc<Vec<Row>>>>,
    #[cfg(test)]
    intents: Vec<Intent>,
    #[cfg(test)]
    pub test_focused_clients: BTreeSet<ClientId>,
    #[cfg(test)]
    focus_queries: std::cell::Cell<usize>,
    #[cfg(test)]
    row_builds: std::cell::Cell<usize>,
}
impl Sidebar {
    pub fn invalidate_focus(&self, event: &Event) {
        // These snapshots are reported when pane/tab focus or visibility changes.
        // Keys and renders themselves must not issue a synchronous screen query.
        if matches!(
            event,
            Event::PaneUpdate(_) | Event::TabUpdate(_) | Event::ModeUpdate(_) | Event::Visible(_)
        ) {
            self.focused_panes.borrow_mut().clear();
        }
    }
    fn focused_pane(&self, client: ClientId) -> Option<(usize, PaneId)> {
        if let Some(focused) = self.focused_panes.borrow().get(&client).copied() {
            return Some(focused);
        }
        let active_tab = self
            .clients
            .get(&client)
            .and_then(|c| c.tabs.as_ref())
            .and_then(|tabs| tabs.iter().find(|t| t.active));
        if let Some((position, pane)) =
            active_tab.and_then(|tab| tab.focused_pane.map(|pane| (tab.position, pane)))
        {
            self.focused_panes
                .borrow_mut()
                .insert(client, (position, pane));
            return Some((position, pane));
        }
        // Before the first tab snapshot there is no usable focus to query.
        #[cfg(not(test))]
        if active_tab.is_none() {
            return None;
        }
        #[cfg(test)]
        let focused = {
            self.focus_queries.set(self.focus_queries.get() + 1);
            Some((
                0,
                if self.test_focused_clients.contains(&client) {
                    PaneId::Plugin(*self.slots.keys().next()?)
                } else {
                    PaneId::Terminal(0)
                },
            ))
        };
        #[cfg(not(test))]
        let focused = get_focused_pane_info().ok();
        if let Some(focused) = focused {
            self.focused_panes.borrow_mut().insert(client, focused);
        }
        focused
    }
    // Focus consumers run before the regular tab-update handler in State.
    pub fn prime_tab_focus(&mut self, client: ClientId, tabs: &[TabInfo]) {
        if !self.has_slots() {
            return;
        }
        if let Some((position, pane)) = tabs
            .iter()
            .find(|t| t.active)
            .and_then(|t| t.focused_pane.map(|pane| (t.position, pane)))
        {
            self.client_connected(client);
            self.focused_panes
                .borrow_mut()
                .insert(client, (position, pane));
        }
    }
    pub fn focused_for_client(&self, client: ClientId) -> Option<bool> {
        if !self.has_slots() {
            return Some(false);
        }
        if !self.clients.contains_key(&client) {
            return None;
        }
        self.focused_pane(client)
            .map(|(_, pane)| matches!(pane, PaneId::Plugin(slot) if self.slots.contains_key(&slot)))
    }
    pub fn take_frame_timer_requests(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.frame_timers)
    }
    pub fn flush_pending_frame(&mut self) -> RenderResponse {
        if !std::mem::take(&mut self.frame_pending) {
            return RenderResponse::Nothing;
        }
        if !std::mem::take(&mut self.frame_dirty) {
            return RenderResponse::Nothing;
        }
        self.frame_pending = true;
        self.frame_timers.push(0.016);
        RenderResponse::Slots(self.slots.keys().copied().collect())
    }
    pub fn take_timer_requests(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.timer_requests)
    }
    pub fn has_slots(&self) -> bool {
        !self.slots.is_empty()
    }
    pub fn client_ids(&self) -> Vec<ClientId> {
        self.clients.keys().copied().collect()
    }
    pub fn seed(&mut self, seeds: &BTreeMap<ClientId, ClientSeed>) {
        for (id, seed) in seeds {
            self.clients.entry(*id).or_insert_with(|| Client {
                mode: seed.mode_info.clone(),
                tabs: if seed.tabs.is_empty() {
                    None
                } else {
                    Some(seed.tabs.clone())
                },
                ..Default::default()
            });
        }
    }
    pub fn snapshot(&self) -> BTreeMap<ClientId, ClientSeed> {
        self.clients
            .iter()
            .map(|(id, c)| {
                (
                    *id,
                    ClientSeed {
                        mode_info: c.mode.clone(),
                        tabs: c.tabs.clone().unwrap_or_default(),
                    },
                )
            })
            .collect()
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn client_connected(&mut self, id: ClientId) {
        let client = self.clients.entry(id).or_insert_with(|| Client {
            mode: self.broadcast_mode.clone().unwrap_or_default(),
            ..Default::default()
        });
        if client.cursor.is_none() {
            client.cursor = Some(Node::Inbox);
        }
        if client.panes.is_none() {
            client.panes = self.broadcast_panes.clone();
        }
        if client.tabs.is_none() {
            client.tabs = self.broadcast_tabs.clone();
        }
    }
    pub fn client_disconnected(&mut self, id: ClientId) {
        self.clients.remove(&id);
        self.row_cache
            .borrow_mut()
            .retain(|(client, _), _| *client != id);
        self.focused_panes.borrow_mut().remove(&id);
        self.dimensions.retain(|(_, client), _| *client != id);
        self.opening_decisions.retain(|(_, client)| *client != id);
    }
    pub fn slot_added(&mut self, slot: &Slot) {
        self.opening_decisions.retain(|(id, _)| *id != slot.id);
        self.row_cache.borrow_mut().clear();
        if self.slots.is_empty() {
            self.timer_requests.push(1.0);
        }
        self.focused_panes.borrow_mut().clear();
        self.slots
            .insert(slot.id, SlotConfig::new(&slot.configuration));
        set_selectable(true);
        subscribe(&[
            EventType::ModeUpdate,
            EventType::TabUpdate,
            EventType::PaneUpdate,
            EventType::SessionUpdate,
            EventType::SessionSuggestions,
            EventType::SessionPreview,
            EventType::Timer,
            EventType::GlobalAttentionUpdate,
            EventType::SessionCountsUpdate,
            EventType::Key,
            EventType::Mouse,
        ]);
        request_permission(&[
            PermissionType::ReadApplicationState,
            PermissionType::ChangeApplicationState,
        ]);
    }
    pub fn slot_removed(&mut self, id: SlotId) {
        self.row_cache.borrow_mut().clear();
        self.focused_panes.borrow_mut().clear();
        self.slots.remove(&id);
        self.dimensions.retain(|(slot, _), _| *slot != id);
        self.opening_decisions.retain(|(slot, _)| *slot != id);
    }
    fn dispatch(&mut self, intent: Intent) {
        #[cfg(test)]
        self.intents.push(intent);
        #[cfg(not(test))]
        match intent {
            Intent::Width(slot, width) => set_pane_width(PaneId::Plugin(slot), width),
            Intent::Focus(pane) => focus_pane_with_id(pane, false, false),
            Intent::Switch(name, tab, pane) => switch_session_with_focus(
                &name,
                Some(tab),
                pane.map(|p| match p {
                    PaneId::Plugin(id) => (id, true),
                    PaneId::Terminal(id) => (id, false),
                }),
            ),
            Intent::Inbox(cols, rows) => open_plugin_popup_with_options(
                "zellij:session-manager",
                [
                    ("role".into(), "manager_focused".into()),
                    ("initial_view".into(), "inbox".into()),
                ]
                .into_iter()
                .collect(),
                1,
                1,
                cols.saturating_sub(2).max(1),
                rows.saturating_sub(2).max(1),
                PopupOptions::default().capture_all_keys(true),
            ),
            Intent::Exit => move_focus(Direction::Right),
            Intent::Preview(name) => get_session_preview(&name, None, None),
        }
    }
    fn toggle(&mut self) {
        // A manual choice applies to the current session's openings. A delayed
        // initial tab snapshot must not reverse it after the user has acted.
        for slot in self.slots.keys() {
            for client in self.clients.keys() {
                self.opening_decisions.insert((*slot, *client));
            }
        }
        self.set_compact(!self.compact);
    }
    fn set_compact(&mut self, compact: bool) {
        self.compact = compact;
        let widths: Vec<_> = self
            .slots
            .iter()
            .map(|(id, c)| {
                Intent::Width(
                    *id,
                    if self.compact {
                        c.collapsed_width
                    } else {
                        c.width
                    },
                )
            })
            .collect();
        for intent in widths {
            self.dispatch(intent);
        }
    }
    fn auto_collapse_on_open(&mut self, slot: SlotId, client: ClientId) -> bool {
        if self.opening_decisions.contains(&(slot, client)) {
            return false;
        }
        let Some(threshold) = self.slots.get(&slot).and_then(|c| c.auto_collapse_below) else {
            self.opening_decisions.insert((slot, client));
            return false;
        };
        let Some(columns) = self
            .clients
            .get(&client)
            .and_then(|c| c.tabs.as_ref())
            .and_then(|tabs| tabs.iter().find(|tab| tab.active))
            .map(|tab| tab.display_area_columns)
            .filter(|columns| *columns > 0)
        else {
            return false;
        };
        self.opening_decisions.insert((slot, client));
        if columns < threshold {
            self.set_compact(true);
            true
        } else {
            false
        }
    }
    pub fn pipe(&mut self, message: &PipeMessage) -> RenderResponse {
        if message.name == TOGGLE_PIPE {
            self.toggle();
            RenderResponse::All
        } else if self.indicator.handle_pipe(message) {
            self.row_cache.borrow_mut().clear();
            RenderResponse::All
        } else {
            RenderResponse::Nothing
        }
    }
    fn request_missing_previews(&mut self) {
        let names: BTreeSet<_> = self
            .sessions
            .iter()
            .filter(|session| !session.is_current_session && session.tabs.is_empty())
            .map(|session| session.name.clone())
            .chain(
                self.indicator
                    .global
                    .as_ref()
                    .into_iter()
                    .flat_map(|g| g.sessions.iter())
                    .filter(|entry| {
                        entry.host.is_none()
                            && !entry.is_current
                            && !self.preview_requests.contains(&entry.name)
                            && !self
                                .sessions
                                .iter()
                                .any(|s| s.name == entry.name && !s.tabs.is_empty())
                    })
                    .map(|s| s.name.clone()),
            )
            .filter(|name| !self.preview_requests.contains(name))
            .collect();
        for name in names {
            if self.pending_previews.insert(name.clone()) {
                self.preview_requests.insert(name.clone());
                self.dispatch(Intent::Preview(name));
            }
        }
    }
    fn sessions_for(&self, id: ClientId) -> Vec<SessionInfo> {
        let mut sessions = self.sessions.clone();
        let inventory = self
            .indicator
            .global
            .as_ref()
            .filter(|g| !g.sessions.is_empty());
        if let Some(global) = inventory {
            sessions.retain(|s| {
                s.is_current_session
                    || global
                        .sessions
                        .iter()
                        .any(|entry| entry.host.is_none() && entry.name == s.name)
            });
            for entry in global.sessions.iter().filter(|s| s.host.is_none()) {
                if !sessions.iter().any(|s| s.name == entry.name) {
                    sessions.push(SessionInfo {
                        name: entry.name.clone(),
                        is_current_session: entry.is_current,
                        ..Default::default()
                    });
                }
            }
        }
        for summary in self.summaries.iter().filter(|s| {
            s.is_running
                && inventory
                    .map(|g| {
                        g.sessions
                            .iter()
                            .any(|entry| entry.host.is_none() && entry.name == s.name)
                    })
                    .unwrap_or(true)
        }) {
            if let Some(session) = sessions.iter_mut().find(|s| s.name == summary.name) {
                if session.tabs.is_empty() {
                    let data = summary_session(summary);
                    session.tabs = data.tabs;
                    session.panes = data.panes;
                }
            } else {
                sessions.push(summary_session(summary));
            }
        }
        for (name, tabs) in &self.previews {
            if !self
                .sessions
                .iter()
                .any(|s| s.name == *name && !s.tabs.is_empty())
            {
                if let Some(session) = sessions.iter_mut().find(|s| s.name == *name) {
                    let preview = summary_session(&SessionSuggestion {
                        name: name.clone(),
                        tabs: tabs.clone(),
                        ..Default::default()
                    });
                    session.tabs = preview.tabs;
                    session.panes = preview.panes;
                }
            }
        }
        if let Some(client) = self.clients.get(&id) {
            let current = client.mode.session_name.as_deref().or_else(|| {
                self.indicator
                    .global
                    .as_ref()
                    .map(|g| g.current_session.as_str())
                    .filter(|name| !name.is_empty())
            });
            if let Some(name) = current {
                if !sessions.iter().any(|s| s.name == name) {
                    sessions.push(SessionInfo {
                        name: name.into(),
                        ..Default::default()
                    });
                }
            }
            for session in &mut sessions {
                // Session names may be absent during initialization.
                // SessionUpdate still identifies the local session authoritatively.
                if let Some(name) = current {
                    session.is_current_session = session.name == name;
                }
                if session.is_current_session {
                    if let Some(tabs) = &client.tabs {
                        session.tabs = tabs.clone();
                    }
                    if let Some(panes) = &client.panes {
                        session.panes = panes.clone();
                    }
                }
            }
        }
        sessions.sort_by(|a, b| a.name.cmp(&b.name));
        sessions
    }
    fn content_pane(&self, session: &SessionInfo, pane: &PaneInfo) -> bool {
        if pane.is_plugin {
            if session.is_current_session && self.slots.contains_key(&pane.id) {
                return false;
            }
            if let Some(plugin) = session.plugins.get(&pane.id) {
                let role = plugin.configuration.get("role").map(String::as_str);
                if matches!(
                    role,
                    Some(
                        "sidebar"
                            | "tab-bar"
                            | "status-bar"
                            | "compact-bar"
                            | "mode-hints"
                            | "contextual-help"
                            | "link"
                    )
                ) || matches!(
                    plugin.location.as_str(),
                    "zellij:tab-bar"
                        | "zellij:status-bar"
                        | "zellij:compact-bar"
                        | "tab-bar"
                        | "status-bar"
                        | "compact-bar"
                        | "sidebar"
                ) {
                    return false;
                }
            }
        }
        true
    }
    fn rows(&self, id: ClientId, compact: bool) -> std::rc::Rc<Vec<Row>> {
        if let Some(rows) = self.row_cache.borrow().get(&(id, compact)) {
            return rows.clone();
        }
        let rows = std::rc::Rc::new(self.build_rows(id, compact));
        self.row_cache
            .borrow_mut()
            .insert((id, compact), rows.clone());
        rows
    }
    fn build_rows(&self, id: ClientId, compact: bool) -> Vec<Row> {
        #[cfg(test)]
        self.row_builds.set(self.row_builds.get() + 1);
        let sessions = self.sessions_for(id);
        let mut rows = vec![Row {
            node: Some(Node::Inbox),
            text: if compact { "i:".into() } else { "Inbox".into() },
            active: false,
            attention: false,
        }];
        for (session_index, session) in sessions.iter().enumerate() {
            if session_index > 0 {
                rows.push(Row {
                    node: None,
                    text: String::new(),
                    active: false,
                    attention: false,
                });
            }
            let node = Node::Session(session.name.clone());
            rows.push(Row {
                node: Some(node.clone()),
                text: if compact {
                    compact_label(&session.name, session_index + 1)
                } else {
                    format!(
                        "{} {}",
                        if session.is_current_session { "*" } else { " " },
                        session.name
                    )
                },
                active: session.is_current_session,
                attention: false,
            });
            for (tab_index, tab) in session.tabs.iter().enumerate() {
                let node = Node::Tab(session.name.clone(), tab.tab_id);
                let active = tab.active;
                rows.push(Row {
                    node: Some(node.clone()),
                    text: if compact {
                        compact_label(&tab.name, tab_index + 1)
                    } else {
                        format!("  {} {}", if active { "*" } else { " " }, tab.name)
                    },
                    active,
                    attention: false,
                });
                if compact {
                    continue;
                }
                for pane in session
                    .panes
                    .panes
                    .get(&tab.position)
                    .into_iter()
                    .flatten()
                    .filter(|p| self.content_pane(session, p))
                {
                    let attention = pane.attention.effective_status() == AttentionStatus::NeedsYou
                        || self
                            .indicator
                            .global
                            .as_ref()
                            .and_then(|g| g.find(&session.name, &pane_id(pane)))
                            .map(|item| {
                                item.item.attention.effective_status() == AttentionStatus::NeedsYou
                            })
                            .unwrap_or(false);
                    let active = tab.active && pane.is_focused;
                    rows.push(Row {
                        node: Some(Node::Pane(session.name.clone(), tab.tab_id, pane_id(pane))),
                        text: format!(
                            "    {}{} {}",
                            if active { "*" } else { " " },
                            if attention { "!" } else { " " },
                            pane.title
                        ),
                        active,
                        attention,
                    });
                }
            }
        }
        rows
    }
    fn compact_for(&self, context: EventContext) -> bool {
        context
            .slot_id
            .zip(context.client_id)
            .and_then(|key| self.dimensions.get(&key))
            .map(|(_, cols)| *cols <= 4)
            .unwrap_or(self.compact)
    }
    fn reconcile(&mut self, id: ClientId, compact: bool) -> std::rc::Rc<Vec<Row>> {
        let rows = self.rows(id, compact);
        let c = self.clients.entry(id).or_default();
        if !rows.iter().any(|r| r.node.is_some() && r.node == c.cursor) {
            let parent = match &c.cursor {
                Some(Node::Pane(s, tab, _)) => Some(Node::Tab(s.clone(), *tab)),
                Some(Node::Tab(s, _)) => Some(Node::Session(s.clone())),
                _ => None,
            };
            c.cursor = parent
                .filter(|p| rows.iter().any(|r| r.node.as_ref() == Some(p)))
                .or(Some(Node::Inbox));
        }
        rows
    }
    fn navigate(&mut self, id: ClientId, compact: bool, delta: isize) {
        let rows = self.reconcile(id, compact);
        let selectable: Vec<_> = rows.iter().filter_map(|r| r.node.as_ref()).collect();
        let c = self.clients.get_mut(&id).unwrap();
        let index = selectable
            .iter()
            .position(|n| Some(*n) == c.cursor.as_ref())
            .unwrap_or(0);
        c.cursor = selectable
            .get(
                index
                    .saturating_add_signed(delta)
                    .min(selectable.len().saturating_sub(1)),
            )
            .map(|node| (*node).clone());
    }
    fn apply_session_snapshot(&mut self, mut sessions: Vec<SessionInfo>) {
        self.row_cache.borrow_mut().clear();
        // Disk-backed scans can omit this process when metadata persistence is
        // disabled. They must not erase live focus history from SessionUpdate.
        if !sessions.iter().any(|s| s.is_current_session) {
            if let Some(current) = self.sessions.iter().find(|s| s.is_current_session) {
                if let Some(scanned) = sessions.iter_mut().find(|s| s.name == current.name) {
                    scanned.is_current_session = true;
                    if scanned.tabs.is_empty() {
                        scanned.tabs = current.tabs.clone();
                    }
                    if scanned.panes.panes.is_empty() {
                        scanned.panes = current.panes.clone();
                    }
                    if scanned.pane_history.is_empty() {
                        scanned.pane_history = current.pane_history.clone();
                    }
                    if scanned.plugins.is_empty() {
                        scanned.plugins = current.plugins.clone();
                    }
                } else {
                    sessions.push(current.clone());
                }
            }
        }
        self.sessions = sessions;
    }
    fn activate(&mut self, id: ClientId) {
        let node = self
            .clients
            .get(&id)
            .and_then(|c| c.cursor.clone())
            .unwrap_or(Node::Inbox);
        if node == Node::Inbox {
            let tab = self
                .clients
                .get(&id)
                .and_then(|c| c.tabs.as_ref())
                .and_then(|t| t.iter().find(|t| t.active));
            self.dispatch(Intent::Inbox(
                tab.map(|t| t.display_area_columns)
                    .filter(|v| *v > 0)
                    .unwrap_or(80),
                tab.map(|t| t.display_area_rows)
                    .filter(|v| *v > 0)
                    .unwrap_or(24),
            ));
            return;
        }
        let (name, tab_id, selected_pane) = match node {
            Node::Session(name) => (name, None, None),
            Node::Tab(name, tab) => (name, Some(tab), None),
            Node::Pane(name, tab, pane) => (name, Some(tab), Some(pane)),
            Node::Inbox => unreachable!(),
        };
        // Refresh the host snapshot before selecting a destination: the session tree's
        // periodic snapshots can precede the client's latest focus movement.
        #[cfg(not(test))]
        if let Ok(snapshot) = get_session_list() {
            self.apply_session_snapshot(snapshot.live_sessions);
        }
        let sessions = self.sessions_for(id);
        let Some(session) = sessions.iter().find(|s| s.name == name) else {
            return;
        };
        let tab = tab_id
            .and_then(|id| session.tabs.iter().find(|t| t.tab_id == id))
            .or_else(|| session.tabs.iter().find(|t| t.active))
            .or_else(|| session.tabs.first());
        let Some(tab) = tab else {
            return;
        };
        let panes: Vec<_> = session
            .panes
            .panes
            .get(&tab.position)
            .into_iter()
            .flatten()
            .filter(|p| self.content_pane(session, p))
            .collect();
        let remembered = self
            .clients
            .get(&id)
            .and_then(|c| c.last_content.get(&tab.tab_id))
            .copied()
            .filter(|p| session.is_current_session && panes.iter().any(|pane| pane_id(pane) == *p));
        let historical = session
            .pane_history
            .get(&id)
            .filter(|_| session.is_current_session)
            .and_then(|history| {
                history
                    .iter()
                    .rev()
                    .find(|id| panes.iter().any(|pane| pane_id(pane) == **id))
            })
            .copied();
        let pane = selected_pane.or(historical).or(remembered).or_else(|| {
            panes
                .iter()
                .find(|p| p.is_focused)
                .or_else(|| panes.first())
                .map(|p| pane_id(p))
        });
        if session.is_current_session {
            if let Some(pane) = pane {
                self.dispatch(Intent::Focus(pane));
            }
        } else {
            self.dispatch(Intent::Switch(name, tab.position, pane));
        }
    }
    pub fn update(&mut self, event: &Event, context: EventContext) -> RenderResponse {
        let cursor_input = context.client_id.is_some()
            && match event {
                Event::Key(key) => {
                    key.key_modifiers.is_empty()
                        && matches!(
                            key.bare_key,
                            BareKey::Up
                                | BareKey::Down
                                | BareKey::Char('j')
                                | BareKey::Char('k')
                                | BareKey::Home
                                | BareKey::End
                                | BareKey::PageUp
                                | BareKey::PageDown
                        )
                        && !context
                            .slot_id
                            .and_then(|slot| self.slots.get(&slot))
                            .map(|config| config.toggle == *key)
                            .unwrap_or(false)
                },
                Event::Mouse(Mouse::ScrollUp(_) | Mouse::ScrollDown(_)) => true,
                _ => false,
            };
        if matches!(
            event,
            Event::SessionUpdate(..)
                | Event::GlobalAttentionUpdate(_)
                | Event::SessionPreview(_)
                | Event::SessionSuggestions(_)
                | Event::ModeUpdate(_)
                | Event::TabUpdate(_)
                | Event::PaneUpdate(_)
        ) {
            self.row_cache.borrow_mut().clear();
        }
        self.indicator.update(event);
        match event {
            Event::SessionUpdate(sessions, _) => {
                self.apply_session_snapshot(sessions.clone());
                self.request_missing_previews();
            },
            Event::GlobalAttentionUpdate(_) => {
                self.request_missing_previews();
            },
            Event::SessionPreview(preview) => {
                self.pending_previews.remove(&preview.session_name);
                if preview.error.is_none() {
                    let changed = self
                        .previews
                        .get(&preview.session_name)
                        .map(|old| !same_preview_structure(old, &preview.tabs))
                        .unwrap_or(false);
                    if changed
                        && !self
                            .sessions
                            .iter()
                            .any(|s| s.name == preview.session_name && !s.tabs.is_empty())
                    {
                        for client in self.clients.values_mut() {
                            if matches!(&client.cursor,Some(Node::Tab(s,..)|Node::Pane(s,..)) if s==&preview.session_name)
                            {
                                client.cursor = Some(Node::Session(preview.session_name.clone()));
                            }
                        }
                    }
                    self.previews
                        .insert(preview.session_name.clone(), preview.tabs.clone());
                }
            },
            Event::SessionSuggestions(suggestions) => {
                for summary in &suggestions.suggestions {
                    let changed = self
                        .summaries
                        .iter()
                        .find(|old| old.name == summary.name)
                        .map(|old| !same_preview_structure(&old.tabs, &summary.tabs))
                        .unwrap_or(false);
                    if changed
                        && !self
                            .sessions
                            .iter()
                            .any(|s| s.name == summary.name && !s.tabs.is_empty())
                    {
                        for client in self.clients.values_mut() {
                            if matches!(&client.cursor,Some(Node::Tab(s,..)|Node::Pane(s,..)) if s==&summary.name)
                            {
                                client.cursor = Some(Node::Session(summary.name.clone()));
                            }
                        }
                    }
                }
                self.summaries = suggestions
                    .suggestions
                    .iter()
                    .filter(|s| s.is_running)
                    .cloned()
                    .collect();
            },
            Event::Timer(_) if self.has_slots() => {
                // Live previews fill metadata gaps. Refresh periodically, not on
                // every attention update or completed preview response.
                self.preview_requests.clear();
                self.request_missing_previews();
                self.timer_requests.push(1.0);
                // SessionUpdate supplies live tab/pane changes. Re-querying all
                // historical suggestions each second only blocks navigation.
                return RenderResponse::Nothing;
            },
            Event::SessionCountsUpdate(_) => {
                self.request_missing_previews();
                return RenderResponse::Nothing;
            },
            Event::ModeUpdate(mode) => {
                if let Some(id) = context.client_id {
                    self.clients.entry(id).or_default().mode = mode.clone();
                } else {
                    self.broadcast_mode = Some(mode.clone());
                    for client in self.clients.values_mut() {
                        client.mode = mode.clone();
                    }
                }
            },
            Event::TabUpdate(tabs) => {
                if let Some(id) = context.client_id {
                    self.clients.entry(id).or_default().tabs = Some(tabs.clone());
                } else {
                    self.broadcast_tabs = Some(tabs.clone());
                    for client in self.clients.values_mut() {
                        client.tabs = Some(tabs.clone());
                    }
                }
            },
            Event::PaneUpdate(panes) => {
                self.broadcast_panes = Some(panes.clone());
                // PaneInfo::is_focused is the union of every client's focus. Never
                // use that union to overwrite another client's return destination.
                #[cfg(not(test))]
                let focused = context.client_id.and_then(|id| self.focused_pane(id));
                #[cfg(test)]
                let focused: Option<(usize, PaneId)> = None;
                let ids = context
                    .client_id
                    .map(|id| vec![id])
                    .unwrap_or_else(|| self.client_ids());
                let single_client = self.clients.len() <= 1;
                for id in ids {
                    let sessions = self.sessions_for(id);
                    let current = sessions.iter().find(|s| s.is_current_session);
                    let remembered: Vec<_> = current
                        .into_iter()
                        .flat_map(|session| {
                            session.tabs.iter().filter_map(|tab| {
                                let content: Vec<_> = panes
                                    .panes
                                    .get(&tab.position)
                                    .into_iter()
                                    .flatten()
                                    .filter(|p| self.content_pane(session, p))
                                    .collect();
                                let queried = focused
                                    .filter(|(position, pane)| {
                                        *position == tab.position
                                            && content.iter().any(|p| pane_id(p) == *pane)
                                    })
                                    .map(|(_, pane)| pane);
                                let historical = session
                                    .pane_history
                                    .get(&id)
                                    .and_then(|history| {
                                        history.iter().rev().find(|pane| {
                                            content.iter().any(|p| pane_id(p) == **pane)
                                        })
                                    })
                                    .copied();
                                let only_client_focus =
                                    if single_client && session.connected_clients <= 1 {
                                        content.iter().find(|p| p.is_focused).map(|p| pane_id(p))
                                    } else {
                                        None
                                    };
                                queried
                                    .or(historical)
                                    .or(only_client_focus)
                                    .map(|pane| (tab.tab_id, pane))
                            })
                        })
                        .collect();
                    let client = self.clients.entry(id).or_default();
                    client.last_content.extend(remembered);
                    client.panes = Some(panes.clone());
                }
            },
            Event::Key(key) => {
                if let Some(id) = context.client_id {
                    let compact = self.compact_for(context);
                    self.client_connected(id);
                    if context
                        .slot_id
                        .and_then(|slot| self.slots.get(&slot))
                        .map(|c| &c.toggle == key)
                        .unwrap_or(false)
                    {
                        self.toggle();
                    } else if key.key_modifiers.is_empty() {
                        match key.bare_key {
                            BareKey::Down | BareKey::Char('j') => self.navigate(id, compact, 1),
                            BareKey::Up | BareKey::Char('k') => self.navigate(id, compact, -1),
                            BareKey::Home => {
                                self.clients.get_mut(&id).unwrap().cursor = Some(Node::Inbox)
                            },
                            BareKey::End => self.navigate(id, compact, isize::MAX),
                            BareKey::PageDown => self.navigate(id, compact, 10),
                            BareKey::PageUp => self.navigate(id, compact, -10),
                            BareKey::Enter => {
                                self.reconcile(id, compact);
                                self.activate(id);
                            },
                            BareKey::Right | BareKey::Char('l') | BareKey::Esc => {
                                self.dispatch(Intent::Exit)
                            },
                            _ => {},
                        }
                    }
                }
            },
            Event::Mouse(Mouse::LeftClick(line, column)) => {
                if let Some((slot, id)) = context.slot_id.zip(context.client_id) {
                    if let Some(&(height, width)) = self.dimensions.get(&(slot, id)) {
                        let g = Geometry::new(height, width);
                        if *line >= 0 && *column < width && (*line as usize) < height {
                            let y = *line as usize;
                            if y == g.mode
                                && (width <= 4 || *column >= g.x + g.width.saturating_sub(3))
                                && *column >= g.x
                                && *column < g.x + g.width
                            {
                                self.toggle();
                            } else if *column >= g.x && *column < g.x + g.width {
                                let compact = width <= 4;
                                let node = if g.inbox_contains(y) {
                                    Some(Node::Inbox)
                                } else if y >= g.tree && y < g.end {
                                    self.rows(id, compact)
                                        .get(
                                            1 + y - g.tree
                                                + self
                                                    .clients
                                                    .get(&id)
                                                    .map(|c| c.offset)
                                                    .unwrap_or(0),
                                        )
                                        .and_then(|r| r.node.clone())
                                } else {
                                    None
                                };
                                if let Some(node) = node {
                                    self.clients.entry(id).or_default().cursor = Some(node);
                                    self.activate(id);
                                }
                            }
                        }
                    }
                }
            },
            Event::Mouse(Mouse::ScrollDown(_)) => {
                if let Some(id) = context.client_id {
                    self.navigate(id, self.compact_for(context), 1);
                }
            },
            Event::Mouse(Mouse::ScrollUp(_)) => {
                if let Some(id) = context.client_id {
                    self.navigate(id, self.compact_for(context), -1);
                }
            },
            _ => {},
        }
        if cursor_input {
            // Show the first input immediately. Only repeated keys within the
            // next frame interval wait, and every input still updates selection.
            if !self.frame_pending {
                self.frame_pending = true;
                self.frame_timers.push(0.016);
                return RenderResponse::Slots(self.slots.keys().copied().collect());
            }
            self.frame_dirty = true;
            return RenderResponse::Nothing;
        }
        RenderResponse::Slots(self.slots.keys().copied().collect())
    }
    pub fn render(&mut self, rows: usize, cols: usize, slot: SlotId, id: ClientId) {
        self.client_connected(id);
        let first_render = !self
            .dimensions
            .get(&(slot, id))
            .map(|(r, c)| *r > 0 && *c > 0)
            .unwrap_or(false);
        self.dimensions.insert((slot, id), (rows, cols));
        if rows == 0 || cols == 0 {
            return;
        }
        let automatic = self.auto_collapse_on_open(slot, id);
        if first_render && !automatic {
            if let Some(config) = self.slots.get(&slot) {
                let target = if self.compact {
                    config.collapsed_width
                } else {
                    config.width
                };
                if target != cols {
                    self.dispatch(Intent::Width(slot, target));
                }
            }
        }
        let geometry = Geometry::new(rows, cols);
        let compact = cols <= 4;
        self.compact = compact;
        let entries = self.reconcile(id, compact);
        let mode = self.clients[&id].mode.mode;
        let style = self.clients[&id].mode.style.colors;
        let focused = self.focused_for_client(id).unwrap_or(false);
        let frame_color = if focused {
            style.frame_selected.base
        } else {
            style.frame_unselected.unwrap_or(style.text_unselected).base
        };
        let mut output = String::with_capacity(rows.saturating_mul(cols).saturating_mul(8));
        // Clear the full panel so disappeared sessions and short last pages leave no remnants.
        for y in 0..rows {
            ansi_line(
                &mut output,
                &" ".repeat(cols),
                0,
                y,
                style.text_unselected.base,
                style.text_unselected.background,
            );
        }
        if geometry.framed {
            ansi_line(
                &mut output,
                &format!("┌{}┐", "─".repeat(cols - 2)),
                0,
                0,
                frame_color,
                style.text_unselected.background,
            );
            ansi_line(
                &mut output,
                &format!("└{}┘", "─".repeat(cols - 2)),
                0,
                rows - 1,
                frame_color,
                style.text_unselected.background,
            );
            for y in 1..rows - 1 {
                ansi_line(
                    &mut output,
                    "│",
                    0,
                    y,
                    frame_color,
                    style.text_unselected.background,
                );
                ansi_line(
                    &mut output,
                    "│",
                    cols - 1,
                    y,
                    frame_color,
                    style.text_unselected.background,
                );
            }
        } else if cols == 4 {
            for y in 0..rows {
                ansi_line(
                    &mut output,
                    "│",
                    3,
                    y,
                    frame_color,
                    style.text_unselected.background,
                );
            }
        }
        let mode_label = match mode {
            InputMode::Normal => "NORMAL",
            InputMode::Locked => "LOCKED",
            InputMode::Resize => "RESIZE",
            InputMode::Pane => "PANE",
            InputMode::Tab => "TAB",
            InputMode::Scroll => "SCROLL",
            InputMode::EnterSearch => "ENTER SEARCH",
            InputMode::Search => "SEARCH",
            InputMode::RenameTab => "RENAME TAB",
            InputMode::RenamePane => "RENAME PANE",
            InputMode::Session => "SESSION",
            InputMode::Move => "MOVE",
            InputMode::Prompt => "PROMPT",
            InputMode::Tmux => "TMUX",
            InputMode::RenameSession => "RENAME SESSION",
        };
        let mode_character = match mode {
            InputMode::EnterSearch => '/',
            InputMode::Search => '?',
            InputMode::RenameTab => 't',
            InputMode::RenamePane => 'p',
            InputMode::Session => 's',
            InputMode::Prompt => '!',
            InputMode::Tmux => 'C',
            InputMode::RenameSession => 'r',
            _ => mode_label.chars().next().unwrap(),
        };
        let label = if compact {
            format!("[{mode_character}]")
        } else {
            aligned(&format!(" {mode_label}"), " ‹", geometry.width)
        };
        let mode_color = match mode {
            InputMode::Normal => style.text_unselected.emphasis_2,
            InputMode::Locked => style.text_unselected.emphasis_3,
            _ => style.text_unselected.emphasis_0,
        };
        ansi_line(
            &mut output,
            &padded(&label, geometry.width),
            geometry.x,
            geometry.mode,
            mode_color,
            style.ribbon_unselected.background,
        );
        if geometry.framed && rows >= 9 {
            ansi_line(
                &mut output,
                &format!("├{}┤", "─".repeat(cols - 2)),
                0,
                2,
                frame_color,
                style.text_unselected.background,
            );
        }
        let global = self.indicator.global.as_ref();
        let counted = global.map(|g| g.counted_items()).unwrap_or_default();
        let needs = counted
            .iter()
            .filter(|i| i.item.attention.effective_status() == AttentionStatus::NeedsYou)
            .count();
        let working = global
            .filter(|g| !g.attention_disabled)
            .map(|g| g.counts.working);
        let running = global.map(|g| g.running()).unwrap_or_else(|| {
            entries
                .iter()
                .filter(|row| matches!(row.node, Some(Node::Session(..))))
                .count()
        });
        let inbox_colors = if self.clients[&id].cursor == Some(Node::Inbox) {
            style.text_selected
        } else {
            style.text_unselected
        };
        if let Some(y) = geometry.inbox {
            let label = if compact {
                "i:".into()
            } else {
                aligned(" Inbox:", " › ", geometry.width)
            };
            ansi_line(
                &mut output,
                &padded(&label, geometry.width),
                geometry.x,
                y,
                inbox_colors.emphasis_1,
                inbox_colors.background,
            );
        }
        for (y, count, suffix, label, foreground) in [
            (
                geometry.working,
                working,
                'w',
                "working",
                inbox_colors.emphasis_2,
            ),
            (
                geometry.running,
                Some(running),
                'r',
                "running",
                inbox_colors.base,
            ),
        ] {
            if let Some(y) = y {
                let label = if compact {
                    compact_count(count, suffix)
                } else {
                    format!(
                        "  {} {label}",
                        count.map(|n| n.to_string()).unwrap_or_else(|| "-".into())
                    )
                };
                ansi_styled_line(
                    &mut output,
                    &padded(&label, geometry.width),
                    geometry.x,
                    y,
                    foreground,
                    inbox_colors.background,
                    false,
                );
            }
        }
        if let Some(y) = geometry.urgency {
            let summary = if needs > 0 {
                format!(" ! {needs} need input")
            } else if global.map(|g| g.attention_disabled).unwrap_or(false) {
                " Attention disabled".into()
            } else {
                String::new()
            };
            ansi_styled_line(
                &mut output,
                &padded(&summary, geometry.width),
                geometry.x,
                y,
                style.text_unselected.emphasis_0,
                style.text_unselected.background,
                false,
            );
        }
        if let Some(y) = geometry.heading {
            let count = entries
                .iter()
                .filter(|r| matches!(r.node, Some(Node::Session(..))))
                .count();
            let label = format!("─ Sessions ({count}) ");
            let line = format!(
                "├{}{}┤",
                fit(&label, geometry.width),
                "─".repeat(geometry.width.saturating_sub(display_width(&label)))
            );
            ansi_line(
                &mut output,
                &line,
                0,
                y,
                frame_color,
                style.text_unselected.background,
            );
        }
        let c = self.clients.get_mut(&id).unwrap();
        let tree = &entries[1..];
        let capacity = geometry.end.saturating_sub(geometry.tree);
        if let Some(cursor) = tree
            .iter()
            .position(|r| r.node.is_some() && r.node == c.cursor)
        {
            if cursor < c.offset {
                c.offset = cursor;
            } else if cursor >= c.offset + capacity {
                c.offset = cursor.saturating_add(1).saturating_sub(capacity);
            }
        }
        c.offset = c.offset.min(tree.len().saturating_sub(capacity));
        for (y, row) in tree.iter().skip(c.offset).take(capacity).enumerate() {
            let mut label = row.text.clone();
            if compact && row.active && display_width(&label) < 3 {
                label.push('*');
            }
            let colors = if row.node.is_some() && row.node == c.cursor {
                style.text_selected
            } else {
                style.text_unselected
            };
            let foreground = if row.attention {
                colors.emphasis_0
            } else if row.active {
                colors.emphasis_2
            } else {
                colors.base
            };
            ansi_styled_line(
                &mut output,
                &padded(&label, geometry.width),
                geometry.x,
                geometry.tree + y,
                foreground,
                colors.background,
                matches!(row.node, Some(Node::Session(..))),
            );
        }
        crate::output::emit(&output);
    }
}
// Shared screen regions keep pinned controls and mouse targets in agreement.
struct Geometry {
    framed: bool,
    x: usize,
    width: usize,
    mode: usize,
    inbox: Option<usize>,
    working: Option<usize>,
    running: Option<usize>,
    urgency: Option<usize>,
    heading: Option<usize>,
    tree: usize,
    end: usize,
}
impl Geometry {
    fn new(rows: usize, cols: usize) -> Self {
        let framed = cols > 4 && rows >= 5;
        let x = usize::from(framed);
        let width = cols.saturating_sub(if framed {
            2
        } else if cols == 4 {
            1
        } else {
            0
        });
        let mode = usize::from(framed);
        let inbox_y = if framed && rows >= 9 { 3 } else { mode + 1 };
        let end = rows.saturating_sub(usize::from(framed));
        // Keep at least one tree row when making room for the three-line action.
        let counters = end.saturating_sub(inbox_y) >= 4;
        let inbox_end = inbox_y + if counters { 3 } else { 1 };
        let urgency = framed && rows >= 9;
        let heading = framed && rows >= 11;
        Self {
            framed,
            x,
            width,
            mode,
            inbox: (inbox_y < end).then_some(inbox_y),
            working: counters.then_some(inbox_y + 1),
            running: counters.then_some(inbox_y + 2),
            urgency: urgency.then_some(inbox_end),
            heading: heading.then_some(inbox_end + usize::from(urgency)),
            tree: (inbox_end + usize::from(urgency) + usize::from(heading)).min(end),
            end,
        }
    }
    fn inbox_contains(&self, y: usize) -> bool {
        [self.inbox, self.working, self.running].contains(&Some(y))
    }
}
fn compact_count(count: Option<usize>, suffix: char) -> String {
    let number = match count {
        Some(n) if n > 99 => "+".into(),
        Some(n) => n.to_string(),
        None => "-".into(),
    };
    format!("{number}{suffix}")
}
fn padded(value: &str, width: usize) -> String {
    let text = fit(value, width);
    format!(
        "{}{}",
        text,
        " ".repeat(width.saturating_sub(display_width(&text)))
    )
}
fn aligned(left: &str, right: &str, width: usize) -> String {
    let right = fit(right, width);
    let left = padded(left, width.saturating_sub(display_width(&right)));
    format!("{left}{right}")
}
fn ansi_line(
    output: &mut String,
    label: &str,
    x: usize,
    y: usize,
    foreground: PaletteColor,
    background: PaletteColor,
) {
    ansi_styled_line(output, label, x, y, foreground, background, true);
}
// Each row has one uniform style. Applying it once avoids the Text component's
// per-grapheme style expansion and reparsing on every navigation frame.
fn ansi_styled_line(
    output: &mut String,
    label: &str,
    x: usize,
    y: usize,
    foreground: PaletteColor,
    background: PaletteColor,
    bold: bool,
) {
    fn color(value: PaletteColor, background: bool) -> String {
        let prefix = if background { 48 } else { 38 };
        match value {
            PaletteColor::Rgb((r, g, b)) => format!("\u{1b}[{prefix};2;{r};{g};{b}m"),
            PaletteColor::EightBit(c) => format!("\u{1b}[{prefix};5;{c}m"),
        }
    }
    output.push_str(&format!(
        "\u{1b}[{};{}H\u{1b}[0;{}m{}{}{}\u{1b}[0m",
        y + 1,
        x + 1,
        if bold { 1 } else { 22 },
        color(foreground, false),
        color(background, true),
        label
    ));
}
// Preview tabs have positional identifiers. Names alone cannot distinguish a
// reorder of duplicate-named tabs; their pane identities distinguish the branches.
fn same_preview_structure(left: &[SessionPreviewTab], right: &[SessionPreviewTab]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(a, b)| {
            a.name == b.name
                && a.panes
                    .iter()
                    .map(|p| (p.id, p.is_plugin))
                    .eq(b.panes.iter().map(|p| (p.id, p.is_plugin)))
        })
}
fn summary_session(summary: &SessionSuggestion) -> SessionInfo {
    let tabs = summary
        .tabs
        .iter()
        .enumerate()
        .map(|(position, tab)| TabInfo {
            name: tab.name.clone(),
            active: tab.active,
            position,
            tab_id: position,
            ..Default::default()
        })
        .collect();
    let panes = summary
        .tabs
        .iter()
        .enumerate()
        .map(|(position, tab)| {
            (
                position,
                tab.panes
                    .iter()
                    .map(|pane| PaneInfo {
                        id: pane.id,
                        is_plugin: pane.is_plugin,
                        title: pane.title.clone(),
                        is_focused: pane.focused,
                        ..Default::default()
                    })
                    .collect(),
            )
        })
        .collect();
    SessionInfo {
        name: summary.name.clone(),
        tabs,
        panes: PaneManifest { panes },
        connected_clients: summary.connected_clients,
        ..Default::default()
    }
}
fn pane_id(pane: &PaneInfo) -> PaneId {
    if pane.is_plugin {
        PaneId::Plugin(pane.id)
    } else {
        PaneId::Terminal(pane.id)
    }
}
fn fit(value: &str, columns: usize) -> String {
    let mut result = String::new();
    for ch in value.chars().filter(|c| !c.is_control()) {
        let mut next = result.clone();
        next.push(ch);
        if display_width(&next) > columns {
            break;
        }
        result = next;
    }
    result
}
fn compact_label(name: &str, index: usize) -> String {
    let initial = name
        .chars()
        .find(|c| !c.is_control() && !c.is_whitespace() && display_width(&c.to_string()) > 0)
        .unwrap_or('?')
        .to_string();
    let digits = index.to_string();
    let available = 3usize.saturating_sub(display_width(&initial));
    let digits = if digits.len() > available {
        digits[digits.len() - available..].to_owned()
    } else {
        digits
    };
    format!("{}{}", fit(&initial, 2), digits)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Sidebar {
        let mut bar = Sidebar::default();
        let session = SessionInfo {
            name: "alpha".into(),
            is_current_session: true,
            tabs: vec![TabInfo {
                name: "editor".into(),
                tab_id: 42,
                active: true,
                ..Default::default()
            }],
            panes: PaneManifest {
                panes: [(
                    0,
                    vec![PaneInfo {
                        id: 7,
                        title: "shell".into(),
                        is_focused: true,
                        ..Default::default()
                    }],
                )]
                .into_iter()
                .collect(),
            },
            ..Default::default()
        };
        bar.sessions = vec![session];
        bar.clients.entry(1).or_default().mode.session_name = Some("alpha".into());
        bar
    }
    #[test]
    fn missing_live_metadata_requests_a_preview_without_attention_inventory() {
        let mut bar = ready();
        bar.intents.clear();
        bar.update(
            &Event::SessionUpdate(
                vec![SessionInfo {
                    name: "remote".into(),
                    ..Default::default()
                }],
                vec![],
            ),
            EventContext {
                slot_id: None,
                client_id: Some(1),
            },
        );
        assert!(bar.intents.contains(&Intent::Preview("remote".into())));
        assert!(!bar.intents.contains(&Intent::Preview("alpha".into())));
    }
    #[test]
    fn frame_timer_does_not_poll_the_session_inventory() {
        let mut state = crate::State::default();
        state.slot_added(Slot {
            id: 1,
            kind: SlotKind::Pane,
            configuration: [("role".into(), "sidebar".into())].into(),
        });
        state.client_connected(1);
        let first_frame = state.update(
            Event::Key("Down".parse().unwrap()),
            EventContext {
                slot_id: Some(1),
                client_id: Some(1),
            },
        );
        assert_eq!(first_frame, RenderResponse::Slots(vec![1]));
        assert_eq!(
            state.dispatch_timer(
                &Event::Timer(0.016),
                EventContext {
                    slot_id: None,
                    client_id: None
                }
            ),
            RenderResponse::Nothing
        );
        assert!(state.sidebar.take_timer_requests().is_empty());
    }
    #[test]
    fn navigation_bursts_request_one_frame_without_dropping_keys() {
        let mut bar = ready();
        for index in 0..12 {
            let response = bar.update(
                &Event::Key("Down".parse().unwrap()),
                EventContext {
                    slot_id: Some(1),
                    client_id: Some(1),
                },
            );
            assert_eq!(
                response,
                if index == 0 {
                    RenderResponse::Slots(vec![1])
                } else {
                    RenderResponse::Nothing
                }
            );
        }
        assert!(matches!(bar.clients[&1].cursor, Some(Node::Pane(..))));
        assert_eq!(bar.take_frame_timer_requests().len(), 1);
        assert_eq!(bar.flush_pending_frame(), RenderResponse::Slots(vec![1]));
        assert_eq!(bar.flush_pending_frame(), RenderResponse::Nothing);
    }
    #[test]
    fn focus_metadata_updates_shared_suppression_before_render() {
        let mut state = crate::State::default();
        state.slot_added(Slot {
            id: 1,
            kind: SlotKind::Pane,
            configuration: [("role".into(), "sidebar".into())].into(),
        });
        state.client_connected(1);
        for (pane, expected) in [(PaneId::Plugin(1), true), (PaneId::Terminal(7), false)] {
            state.update(
                Event::TabUpdate(vec![TabInfo {
                    active: true,
                    focused_pane: Some(pane),
                    ..Default::default()
                }]),
                EventContext {
                    slot_id: None,
                    client_id: Some(1),
                },
            );
            assert_eq!(state.contextual_help.sidebar_focused(1), expected);
        }
        assert_eq!(state.sidebar.focus_queries.get(), 0);
    }
    #[test]
    fn host_focus_metadata_requires_no_synchronous_query() {
        let mut bar = ready();
        bar.clients.get_mut(&1).unwrap().tabs = Some(vec![TabInfo {
            active: true,
            focused_pane: Some(PaneId::Plugin(1)),
            ..Default::default()
        }]);
        assert_eq!(bar.focused_for_client(1), Some(true));
        assert_eq!(bar.focus_queries.get(), 0);
    }
    #[test]
    fn inactive_tabs_do_not_mark_their_remembered_pane_active() {
        let mut bar = ready();
        let mut tab = bar.sessions[0].tabs[0].clone();
        tab.active = false;
        tab.position = 1;
        tab.tab_id = 99;
        tab.name = "background".into();
        bar.sessions[0].tabs.push(tab);
        let mut pane = bar.sessions[0].panes.panes[&0][0].clone();
        pane.id = 8;
        bar.sessions[0].panes.panes.insert(1, vec![pane]);
        let rows = bar.rows(1, false);
        let row = rows
            .iter()
            .find(|r| matches!(r.node, Some(Node::Pane(_, 99, _))))
            .unwrap();
        assert!(!row.active);
        assert!(!row.text.contains('*'));
    }
    #[test]
    fn disconnected_clients_do_not_issue_focus_queries() {
        let mut bar = ready();
        bar.client_disconnected(1);
        assert_eq!(bar.focused_for_client(1), None);
        assert_eq!(bar.focus_queries.get(), 0);
    }
    #[test]
    fn asynchronous_inventory_updates_do_not_query_focus() {
        let mut state = crate::State::default();
        state.slot_added(Slot {
            id: 1,
            kind: SlotKind::Pane,
            configuration: [("role".into(), "sidebar".into())].into(),
        });
        state.client_connected(1);
        state.sidebar.focus_queries.set(0);
        state.sidebar.focused_panes.borrow_mut().clear();
        for _ in 0..20 {
            state.update(
                Event::SessionSuggestions(SessionSuggestions::default()),
                EventContext {
                    slot_id: None,
                    client_id: Some(1),
                },
            );
        }
        assert_eq!(state.sidebar.focus_queries.get(), 0);
    }
    #[test]
    fn cursor_navigation_reuses_inventory_until_metadata_changes() {
        let mut bar = ready();
        bar.render(24, 22, 1, 1);
        bar.row_builds.set(0);
        for index in 0..20 {
            press(&mut bar, 1, if index % 2 == 0 { "Down" } else { "Up" });
            bar.render(24, 22, 1, 1);
        }
        assert_eq!(bar.row_builds.get(), 0);
        let mut sessions = bar.sessions.clone();
        sessions[0].tabs[0].name = "renamed".into();
        bar.update(
            &Event::SessionUpdate(sessions, vec![]),
            EventContext {
                slot_id: None,
                client_id: None,
            },
        );
        assert!(bar
            .rows(1, false)
            .iter()
            .any(|r| r.text.contains("renamed")));
        assert_eq!(bar.row_builds.get(), 1);
    }
    #[test]
    fn performance_navigation_builds_the_tree_once_per_snapshot() {
        let mut bar = ready();
        press(&mut bar, 1, "Down");
        bar.render(24, 22, 1, 1);
        assert_eq!(bar.row_builds.get(), 1);
    }
    #[test]
    fn performance_startup_does_not_resize_a_correctly_sized_sidebar() {
        let mut bar = example();
        bar.slot_added(&Slot {
            id: 1,
            kind: SlotKind::Pane,
            configuration: BTreeMap::new(),
        });
        bar.render(24, 22, 1, 1);
        assert!(!bar.intents.iter().any(|i| matches!(i, Intent::Width(..))));
    }
    #[test]
    fn focus_queries_are_not_repeated_for_navigation_and_render() {
        let mut bar = ready();
        for index in 0..20 {
            press(&mut bar, 1, if index % 2 == 0 { "Down" } else { "Up" });
            bar.render(12, 22, 1, 1);
        }
        assert_eq!(bar.focus_queries.get(), 1);
        bar.client_connected(2);
        assert_eq!(bar.focused_for_client(2), Some(false));
        assert_eq!(bar.focus_queries.get(), 2);
        bar.invalidate_focus(&Event::PaneUpdate(PaneManifest::default()));
        assert_eq!(bar.focused_for_client(1), Some(false));
        assert_eq!(bar.focus_queries.get(), 3);
    }
    #[test]
    fn completed_previews_are_not_requested_on_every_attention_update() {
        let mut bar = ready();
        bar.indicator.global = Some(GlobalAttention::build(
            "alpha",
            vec![("peer".into(), Default::default())],
        ));
        bar.request_missing_previews();
        bar.update(
            &Event::SessionPreview(SessionPreview {
                session_name: "peer".into(),
                ..Default::default()
            }),
            EventContext {
                slot_id: None,
                client_id: None,
            },
        );
        for _ in 0..10 {
            bar.request_missing_previews();
        }
        assert_eq!(
            bar.intents
                .iter()
                .filter(|i| matches!(i, Intent::Preview(_)))
                .count(),
            1
        );
    }
    #[test]
    fn sidebar_round2_focus_accents_the_boundary() {
        let mut bar = ready();
        let mut style = Style::default();
        style.colors.frame_selected.base = PaletteColor::EightBit(2);
        style.colors.frame_unselected = Some(StyleDeclaration {
            base: PaletteColor::EightBit(3),
            ..Default::default()
        });
        bar.clients.get_mut(&1).unwrap().mode.style = style;
        crate::output::take_captured();
        bar.render(12, 22, 1, 1);
        let raw = crate::output::take_captured();
        let inactive = zellij_server::styled_snapshot::plugin_grid(&raw, 12, 22, style, false);
        bar.test_focused_clients.insert(1);
        bar.invalidate_focus(&Event::PaneUpdate(PaneManifest::default()));
        bar.render(12, 22, 1, 1);
        let raw = crate::output::take_captured();
        let active = zellij_server::styled_snapshot::plugin_grid(&raw, 12, 22, style, false);
        assert_ne!(
            inactive.as_character_lines()[0][0].styles.foreground,
            active.as_character_lines()[0][0].styles.foreground
        );
    }
    #[test]
    fn sidebar_round2_small_dimensions_and_explicit_three_column_rail() {
        let mut bar = ready();
        let config = [("collapsed_width".into(), "3".into())]
            .into_iter()
            .collect();
        assert_eq!(SlotConfig::new(&config).collapsed_width, 3);
        for rows in 0..10 {
            for cols in 0..24 {
                bar.render(rows, cols, 1, 1);
                let g = Geometry::new(rows, cols);
                assert!(g.tree <= g.end);
                if rows > 0 && cols > 0 {
                    assert!(g.mode < rows);
                }
                crate::output::take_captured();
            }
        }
    }
    #[test]
    fn sidebar_round2_pinned_action_and_scrolled_hit_mapping() {
        let mut bar = ready();
        for id in 10..35 {
            bar.sessions[0]
                .panes
                .panes
                .get_mut(&0)
                .unwrap()
                .push(PaneInfo {
                    id,
                    title: format!("pane-{id}"),
                    ..Default::default()
                });
        }
        press(&mut bar, 1, "End");
        bar.render(10, 22, 1, 1);
        bar.intents.clear();
        bar.update(
            &Event::Mouse(Mouse::LeftClick(3, 3)),
            EventContext {
                slot_id: Some(1),
                client_id: Some(1),
            },
        );
        assert!(matches!(bar.intents.last(), Some(Intent::Inbox(..))));
        press(&mut bar, 1, "End");
        bar.render(10, 22, 1, 1);
        bar.intents.clear();
        bar.update(
            &Event::Mouse(Mouse::LeftClick(8, 6)),
            EventContext {
                slot_id: Some(1),
                client_id: Some(1),
            },
        );
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Focus(PaneId::Terminal(34)))
        );
    }
    #[test]
    fn sidebar_round2_no_invisible_folding() {
        let mut bar = ready();
        press(&mut bar, 1, "Down");
        press(&mut bar, 1, "Left");
        press(&mut bar, 1, "h");
        press(&mut bar, 1, "Left");
        assert!(bar.rows(1, false).iter().any(|r| r.text.contains("shell")));
        assert!(!bar
            .rows(1, false)
            .iter()
            .any(|r| r.text.starts_with('v') || r.text.starts_with('>')));
    }
    #[test]
    fn sidebar_round2_four_column_default() {
        assert_eq!(SlotConfig::new(&BTreeMap::new()).collapsed_width, 4);
    }
    #[test]
    fn sidebar_round2_collapse_click_and_frame_do_not_activate() {
        let mut bar = ready();
        bar.render(12, 22, 1, 1);
        bar.intents.clear();
        let context = EventContext {
            slot_id: Some(1),
            client_id: Some(1),
        };
        bar.update(&Event::Mouse(Mouse::LeftClick(0, 0)), context);
        bar.update(&Event::Mouse(Mouse::LeftClick(3, 21)), context);
        assert!(bar.intents.is_empty());
        bar.update(&Event::Mouse(Mouse::LeftClick(1, 19)), context);
        assert!(bar.intents.contains(&Intent::Width(1, 4)));
    }
    #[test]
    fn sidebar_expanded_contains_hierarchy_and_active_markers() {
        let bar = example();
        let rows = bar.rows(1, false);
        assert_eq!(rows[0].node, Some(Node::Inbox));
        assert!(rows.iter().any(|r| r.text.contains("alpha") && r.active));
        assert!(rows.iter().any(|r| r.text.contains("editor") && r.active));
        assert!(rows.iter().any(|r| r.text.contains("shell") && r.active));
    }
    #[test]
    fn sidebar_compact_hides_panes_and_labels_names() {
        let rows = example().rows(1, true);
        assert!(rows.iter().any(|r| r.text == "a1"));
        assert!(rows.iter().any(|r| r.text == "e1"));
        assert!(!rows.iter().any(|r| matches!(r.node, Some(Node::Pane(..)))));
    }
    #[test]
    fn sidebar_current_client_overlay_does_not_replace_other_sessions() {
        let mut bar = example();
        let mut peer = bar.sessions[0].clone();
        peer.name = "beta".into();
        peer.is_current_session = false;
        bar.sessions.push(peer);
        bar.clients.get_mut(&1).unwrap().tabs = Some(vec![TabInfo {
            name: "renamed".into(),
            tab_id: 42,
            active: true,
            ..Default::default()
        }]);
        let rows = bar.rows(1, false);
        assert!(rows.iter().any(|r| r.text.contains("renamed")));
        assert!(rows.iter().any(|r| r.text.contains("editor")));
        assert_eq!(
            rows.iter()
                .filter(|r| matches!(r.node, Some(Node::Session(..))))
                .count(),
            2
        );
    }
    #[test]
    fn sidebar_attention_and_activity_are_independent() {
        let mut bar = example();
        bar.sessions[0].panes.panes.get_mut(&0).unwrap()[0]
            .attention
            .status = AttentionStatus::NeedsYou;
        let rows = bar.rows(1, false);
        let row = rows
            .iter()
            .find(|r| matches!(r.node, Some(Node::Pane(..))))
            .unwrap();
        assert!(row.attention);
        assert!(row.active);
        assert!(row.text.contains('!'));
        assert!(row.text.contains('*'));
    }
    fn press(bar: &mut Sidebar, id: ClientId, key: &str) {
        bar.update(
            &Event::Key(key.parse().unwrap()),
            EventContext {
                slot_id: Some(1),
                client_id: Some(id),
            },
        );
    }
    fn ready() -> Sidebar {
        let mut bar = example();
        bar.slots.insert(1, SlotConfig::new(&BTreeMap::new()));
        bar
    }
    fn opening_width(bar: &mut Sidebar, client: ClientId, columns: usize) {
        let mut tab = bar.sessions[0].tabs[0].clone();
        tab.display_area_columns = columns;
        tab.viewport_columns = columns.saturating_sub(22);
        bar.update(
            &Event::TabUpdate(vec![tab]),
            EventContext {
                slot_id: None,
                client_id: Some(client),
            },
        );
    }
    fn automatic_sidebar(value: Option<&str>, columns: usize) -> Sidebar {
        let mut bar = ready();
        let config = value
            .map(|v| BTreeMap::from([("auto_collapse_below".into(), v.into())]))
            .unwrap_or_default();
        bar.slots.insert(1, SlotConfig::new(&config));
        opening_width(&mut bar, 1, columns);
        bar.intents.clear();
        bar
    }
    #[test]
    fn automatic_opening_uses_full_width_and_is_opt_in() {
        for (value, columns, collapse) in [
            (Some("80"), 52, true),
            (Some("80"), 80, false),
            (Some("80"), 120, false),
            (None, 52, false),
            (Some("0"), 52, false),
            (Some("invalid"), 52, false),
        ] {
            let mut bar = automatic_sidebar(value, columns);
            bar.render(24, 22, 1, 1);
            assert_eq!(
                bar.intents.contains(&Intent::Width(1, 4)),
                collapse,
                "setting={value:?}, full width={columns}"
            );
        }
    }
    #[test]
    fn automatic_opening_waits_for_usable_tab_metadata() {
        let mut bar = automatic_sidebar(Some("80"), 0);
        bar.render(24, 22, 1, 1);
        assert!(!bar.intents.contains(&Intent::Width(1, 4)));
        let tabs = bar.clients.get_mut(&1).unwrap().tabs.as_mut().unwrap();
        tabs[0].active = false;
        tabs[0].display_area_columns = 52;
        bar.render(24, 22, 1, 1);
        assert!(
            !bar.intents.contains(&Intent::Width(1, 4)),
            "inactive metadata is not an opening snapshot"
        );
        opening_width(&mut bar, 1, 52);
        bar.render(24, 22, 1, 1);
        assert!(bar.intents.contains(&Intent::Width(1, 4)));
    }
    #[test]
    fn automatic_opening_does_not_repeat_or_reverse_manual_changes() {
        let mut bar = automatic_sidebar(Some("80"), 52);
        bar.render(24, 22, 1, 1);
        assert!(bar.intents.contains(&Intent::Width(1, 4)));
        bar.intents.clear();
        bar.render(24, 22, 1, 1); // The host has not applied the requested width yet.
        assert!(bar.intents.is_empty());
        bar.render(24, 4, 1, 1);
        press(&mut bar, 1, "Tab");
        assert_eq!(bar.intents.last(), Some(&Intent::Width(1, 22)));
        bar.render(24, 22, 1, 1);
        bar.intents.clear();
        opening_width(&mut bar, 1, 40);
        bar.render(24, 22, 1, 1);
        assert!(
            bar.intents.is_empty(),
            "later updates must preserve manual expansion"
        );
        press(&mut bar, 1, "Tab");
        assert_eq!(bar.intents.last(), Some(&Intent::Width(1, 4)));
    }
    #[test]
    fn automatic_opening_rechecks_new_clients_but_not_later_resizes() {
        let mut bar = automatic_sidebar(Some("80"), 120);
        bar.render(24, 22, 1, 1);
        opening_width(&mut bar, 1, 52);
        bar.render(24, 22, 1, 1);
        assert!(bar.intents.is_empty());
        bar.client_connected(2);
        opening_width(&mut bar, 2, 52);
        bar.render(24, 22, 1, 2);
        assert!(bar.intents.contains(&Intent::Width(1, 4)));
        bar.render(24, 4, 1, 1);
        press(&mut bar, 1, "Tab");
        bar.render(24, 22, 1, 1);
        bar.client_disconnected(2);
        bar.client_connected(2);
        opening_width(&mut bar, 2, 52);
        bar.intents.clear();
        bar.render(24, 22, 1, 2);
        assert!(
            bar.intents.contains(&Intent::Width(1, 4)),
            "reconnected view is new"
        );
    }
    #[test]
    fn automatic_opening_respects_manual_controls_before_metadata_arrives() {
        for control in 0..3 {
            let mut bar = automatic_sidebar(Some("80"), 0);
            bar.render(24, 4, 1, 1);
            match control {
                0 => press(&mut bar, 1, "Tab"),
                1 => {
                    bar.update(
                        &Event::Mouse(Mouse::LeftClick(0, 1)),
                        EventContext {
                            slot_id: Some(1),
                            client_id: Some(1),
                        },
                    );
                },
                _ => {
                    bar.pipe(&PipeMessage {
                        source: PipeSource::Keybind,
                        name: TOGGLE_PIPE.into(),
                        payload: None,
                        args: BTreeMap::new(),
                        is_private: true,
                    });
                },
            }
            assert_eq!(bar.intents.last(), Some(&Intent::Width(1, 22)));
            bar.render(24, 22, 1, 1);
            bar.intents.clear();
            opening_width(&mut bar, 1, 52);
            bar.render(24, 22, 1, 1);
            assert!(
                bar.intents.is_empty(),
                "late metadata undid manual control {control}"
            );
        }
    }
    #[test]
    fn automatic_opening_rechecks_replaced_slots() {
        let mut bar = automatic_sidebar(Some("80"), 52);
        bar.render(24, 22, 1, 1);
        assert!(bar.intents.contains(&Intent::Width(1, 4)));
        bar.render(24, 4, 1, 1);
        press(&mut bar, 1, "Tab");
        bar.render(24, 22, 1, 1);
        bar.slot_removed(1);
        bar.slot_added(&Slot {
            id: 1,
            kind: SlotKind::Pane,
            configuration: BTreeMap::from([("auto_collapse_below".into(), "80".into())]),
        });
        bar.intents.clear();
        bar.render(24, 22, 1, 1);
        assert!(bar.intents.contains(&Intent::Width(1, 4)));
    }
    #[test]
    fn automatic_opening_preserves_a_collapsed_layout_and_custom_rail_width() {
        let mut bar = automatic_sidebar(Some("80"), 52);
        bar.slots.insert(
            1,
            SlotConfig::new(&BTreeMap::from([
                ("auto_collapse_below".into(), "80".into()),
                ("collapsed_width".into(), "3".into()),
            ])),
        );
        bar.render(24, 22, 1, 1);
        assert!(bar.intents.contains(&Intent::Width(1, 3)));
        let mut collapsed = automatic_sidebar(Some("80"), 52);
        collapsed.render(24, 4, 1, 1);
        assert!(!collapsed.intents.contains(&Intent::Width(1, 22)));
    }
    #[test]
    fn sidebar_collapse_requests_all_slots_and_keeps_client_cursors_separate() {
        let mut bar = ready();
        bar.slots.insert(2, SlotConfig::new(&BTreeMap::new()));
        press(&mut bar, 1, "Down");
        let cursor = bar.clients[&1].cursor.clone();
        press(&mut bar, 2, "Tab");
        assert_eq!(bar.clients[&1].cursor, cursor);
        assert_eq!(bar.clients[&2].cursor, Some(Node::Inbox));
        assert!(bar.intents.contains(&Intent::Width(1, 4)));
        assert!(bar.intents.contains(&Intent::Width(2, 4)));
        press(&mut bar, 1, "Tab");
        assert!(bar.intents.contains(&Intent::Width(1, 22)));
    }
    #[test]
    fn sidebar_tab_activation_remembers_the_content_pane_before_sidebar_focus() {
        let mut bar = ready();
        let mut manifest = bar.sessions[0].panes.clone();
        manifest.panes.get_mut(&0).unwrap()[0].is_focused = false;
        manifest.panes.get_mut(&0).unwrap().push(PaneInfo {
            id: 8,
            title: "second".into(),
            is_focused: true,
            ..Default::default()
        });
        let context = EventContext {
            slot_id: None,
            client_id: Some(1),
        };
        bar.update(&Event::PaneUpdate(manifest.clone()), context);
        manifest.panes.get_mut(&0).unwrap()[1].is_focused = false;
        manifest.panes.get_mut(&0).unwrap().push(PaneInfo {
            id: 1,
            is_plugin: true,
            is_focused: true,
            ..Default::default()
        });
        bar.update(&Event::PaneUpdate(manifest), context);
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("alpha".into(), 42));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Focus(PaneId::Terminal(8)))
        );
    }
    #[test]
    fn sidebar_activation_uses_stable_tab_identity_after_reordering() {
        let mut bar = ready();
        let mut peer = bar.sessions[0].clone();
        peer.name = "beta".into();
        peer.tabs[0].position = 3;
        bar.sessions.push(peer);
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("beta".into(), 42));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Switch("beta".into(), 3, None))
        );
    }
    #[test]
    fn sidebar_compact_labels_fit_terminal_cells() {
        for name in ["alpha", "界面", "e\u{301}", "", "\u{1b}name"] {
            for index in [1, 9, 10, 99, 100, 1000] {
                let label = compact_label(name, index);
                assert!(display_width(&label) <= 3, "{}", label);
                assert!(!label.chars().any(char::is_control));
            }
        }
    }
    #[test]
    fn sidebar_failed_expansion_can_retry_from_the_applied_compact_geometry() {
        let mut bar = ready();
        bar.render(12, 3, 1, 1);
        press(&mut bar, 1, "Tab");
        assert_eq!(bar.intents.last(), Some(&Intent::Width(1, 22)));
        bar.render(12, 3, 1, 1);
        press(&mut bar, 1, "Tab");
        assert_eq!(bar.intents.last(), Some(&Intent::Width(1, 22)));
    }
    #[test]
    fn sidebar_application_plugin_ids_are_scoped_to_their_session() {
        let mut bar = ready();
        let mut peer = bar.sessions[0].clone();
        peer.name = "beta".into();
        peer.panes.panes.get_mut(&0).unwrap().push(PaneInfo {
            id: 1,
            is_plugin: true,
            title: "file picker".into(),
            ..Default::default()
        });
        bar.sessions.push(peer);
        assert!(bar
            .rows(1, false)
            .iter()
            .any(|r| r.text.contains("file picker")));
    }
    #[test]
    fn sidebar_refresh_removes_a_selected_pane_without_a_stale_activation() {
        let mut bar = ready();
        bar.clients.get_mut(&1).unwrap().cursor =
            Some(Node::Pane("alpha".into(), 42, PaneId::Terminal(7)));
        bar.sessions[0].panes.panes.clear();
        bar.reconcile(1, false);
        assert_eq!(bar.clients[&1].cursor, Some(Node::Tab("alpha".into(), 42)));
        press(&mut bar, 1, "Enter");
        assert!(!bar
            .intents
            .iter()
            .any(|intent| matches!(intent, Intent::Focus(PaneId::Terminal(7)))));
        bar.sessions.clear();
        let mut mode = bar.clients[&1].mode.clone();
        mode.session_name = None;
        bar.update(
            &Event::ModeUpdate(mode),
            EventContext {
                slot_id: None,
                client_id: Some(1),
            },
        );
        bar.reconcile(1, false);
        assert_eq!(bar.clients[&1].cursor, Some(Node::Inbox));
    }
    #[test]
    fn sidebar_each_tab_remembers_its_own_content_destination() {
        let mut bar = ready();
        bar.sessions[0].tabs[0].active = false;
        bar.sessions[0].tabs.push(TabInfo {
            name: "logs".into(),
            tab_id: 99,
            position: 1,
            active: true,
            ..Default::default()
        });
        let mut panes = bar.sessions[0].panes.clone();
        panes.panes.insert(
            1,
            vec![PaneInfo {
                id: 8,
                title: "second tab".into(),
                is_focused: true,
                ..Default::default()
            }],
        );
        let context = EventContext {
            slot_id: None,
            client_id: Some(1),
        };
        bar.update(&Event::PaneUpdate(panes.clone()), context);
        panes.panes.get_mut(&1).unwrap()[0].is_focused = false;
        panes.panes.get_mut(&1).unwrap().push(PaneInfo {
            id: 1,
            is_plugin: true,
            is_focused: true,
            ..Default::default()
        });
        bar.update(&Event::PaneUpdate(panes), context);
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("alpha".into(), 99));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Focus(PaneId::Terminal(8)))
        );
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Session("alpha".into()));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Focus(PaneId::Terminal(8)))
        );
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("alpha".into(), 42));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Focus(PaneId::Terminal(7)))
        );
    }
    #[test]
    fn inbox_counter_rows_share_one_action_and_keyboard_stop() {
        let mut bar = ready();
        for width in [22, 4, 3] {
            bar.render(16, width, 1, 1);
            let geometry = Geometry::new(16, width);
            for y in [geometry.inbox, geometry.working, geometry.running]
                .into_iter()
                .flatten()
            {
                bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Session("alpha".into()));
                bar.intents.clear();
                bar.update(
                    &Event::Mouse(Mouse::LeftClick(y as isize, geometry.x + 1)),
                    EventContext {
                        slot_id: Some(1),
                        client_id: Some(1),
                    },
                );
                assert!(matches!(bar.intents.last(), Some(Intent::Inbox(..))));
                assert_eq!(bar.clients[&1].cursor, Some(Node::Inbox));
            }
            press(&mut bar, 1, "Down");
            assert!(matches!(bar.clients[&1].cursor, Some(Node::Session(..))));
            press(&mut bar, 1, "Up");
            assert_eq!(bar.clients[&1].cursor, Some(Node::Inbox));
        }
    }
    #[test]
    fn sidebar_inbox_opens_the_full_manager_in_both_widths() {
        let mut bar = ready();
        for width in [22, 3] {
            bar.render(12, width, 1, 1);
            bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Inbox);
            press(&mut bar, 1, "Enter");
            assert_eq!(bar.intents.last(), Some(&Intent::Inbox(80, 24)));
        }
    }
    #[test]
    fn sidebar_return_destination_belongs_to_the_activating_client() {
        let mut bar = ready();
        bar.clients.insert(
            2,
            Client {
                mode: bar.clients[&1].mode.clone(),
                ..Default::default()
            },
        );
        bar.sessions[0].connected_clients = 2;
        bar.sessions[0]
            .pane_history
            .insert(1, vec![PaneId::Terminal(7), PaneId::Plugin(1)]);
        bar.sessions[0]
            .pane_history
            .insert(2, vec![PaneId::Terminal(8), PaneId::Plugin(1)]);
        let mut panes = bar.sessions[0].panes.clone();
        panes.panes.get_mut(&0).unwrap().push(PaneInfo {
            id: 8,
            title: "client B".into(),
            is_focused: true,
            ..Default::default()
        });
        bar.update(
            &Event::PaneUpdate(panes),
            EventContext {
                slot_id: None,
                client_id: None,
            },
        );
        for (client, pane) in [(1, 7), (2, 8)] {
            bar.clients.get_mut(&client).unwrap().cursor = Some(Node::Tab("alpha".into(), 42));
            press(&mut bar, client, "Enter");
            assert_eq!(
                bar.intents.last(),
                Some(&Intent::Focus(PaneId::Terminal(pane)))
            );
        }
    }
    #[test]
    fn sidebar_local_overlays_work_when_session_metadata_name_is_disabled() {
        let mut bar = ready();
        bar.clients.get_mut(&1).unwrap().mode.session_name = None;
        let panes = PaneManifest {
            panes: [(
                0,
                vec![PaneInfo {
                    id: 8,
                    title: "live content".into(),
                    is_focused: true,
                    ..Default::default()
                }],
            )]
            .into_iter()
            .collect(),
        };
        bar.update(&Event::PaneUpdate(panes), EventContext::default());
        let rows = bar.rows(1, false);
        assert!(rows
            .iter()
            .any(|r| r.active && matches!(r.node, Some(Node::Session(..)))));
        assert!(rows.iter().any(|r| r.text.contains("live content")));
    }
    #[test]
    fn sidebar_broadcast_panes_before_client_connection_are_retained() {
        let mut bar = Sidebar::default();
        let mut session = example().sessions.remove(0);
        session.panes = PaneManifest::default();
        bar.sessions = vec![session];
        bar.update(
            &Event::PaneUpdate(example().sessions[0].panes.clone()),
            EventContext::default(),
        );
        bar.client_connected(1);
        assert!(bar.rows(1, false).iter().any(|r| r.text.contains("shell")));
    }
    #[test]
    fn sidebar_initial_broadcast_mode_and_tabs_seed_future_clients() {
        let mut bar = Sidebar::default();
        bar.update(
            &Event::ModeUpdate(ModeInfo {
                mode: InputMode::Locked,
                ..Default::default()
            }),
            EventContext::default(),
        );
        bar.update(
            &Event::TabUpdate(vec![TabInfo {
                name: "broadcast work".into(),
                active: true,
                ..Default::default()
            }]),
            EventContext::default(),
        );
        bar.client_connected(1);
        assert_eq!(bar.clients[&1].mode.mode, InputMode::Locked);
        assert_eq!(
            bar.clients[&1].tabs.as_ref().unwrap()[0].name,
            "broadcast work"
        );
        bar.update(
            &Event::ModeUpdate(ModeInfo {
                mode: InputMode::Pane,
                ..Default::default()
            }),
            EventContext::default(),
        );
        assert_eq!(bar.clients[&1].mode.mode, InputMode::Pane);
    }
    #[test]
    fn sidebar_running_session_summaries_supply_detached_peer_tabs_and_panes() {
        let mut bar = ready();
        bar.update(
            &Event::SessionSuggestions(SessionSuggestions {
                suggestions: vec![SessionSuggestion {
                    name: "beta".into(),
                    is_running: true,
                    tabs: vec![SessionPreviewTab {
                        name: "remote-tab".into(),
                        panes: vec![SessionPreviewPane {
                            id: 99,
                            title: "remote-shell".into(),
                            focused: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            EventContext::default(),
        );
        let rows = bar.rows(1, false);
        assert!(rows.iter().any(|r| r.text.contains("remote-tab")));
        assert!(rows.iter().any(|r| r.text.contains("remote-shell")));
    }
    #[test]
    fn sidebar_unfiltered_inventory_and_live_previews_keep_peers_despite_suggestion_filters() {
        let mut bar = ready();
        bar.update(
            &Event::GlobalAttentionUpdate(GlobalAttention::build(
                "alpha",
                vec![
                    ("alpha".into(), SessionAttention::default()),
                    ("beta".into(), SessionAttention::default()),
                ],
            )),
            EventContext::default(),
        );
        bar.update(
            &Event::SessionSuggestions(SessionSuggestions::default()),
            EventContext::default(),
        );
        bar.update(
            &Event::SessionPreview(SessionPreview {
                session_name: "beta".into(),
                tabs: vec![SessionPreviewTab {
                    name: "unfiltered tab".into(),
                    panes: vec![SessionPreviewPane {
                        id: 99,
                        title: "unfiltered shell".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            EventContext::default(),
        );
        let rows = bar.rows(1, false);
        assert!(rows.iter().any(|r| r.text.contains("unfiltered tab")));
        assert!(rows.iter().any(|r| r.text.contains("unfiltered shell")));
    }
    #[test]
    fn sidebar_disk_snapshot_cannot_drop_the_current_sessions_live_identity_and_history() {
        let mut bar = ready();
        bar.sessions[0]
            .pane_history
            .insert(1, vec![PaneId::Terminal(7), PaneId::Plugin(1)]);
        bar.clients.get_mut(&1).unwrap().mode.session_name = None;
        bar.apply_session_snapshot(vec![]);
        assert!(bar
            .sessions
            .iter()
            .any(|s| s.name == "alpha" && s.is_current_session));
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Session("alpha".into()));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Focus(PaneId::Terminal(7)))
        );
    }
    #[test]
    fn sidebar_peer_session_history_does_not_belong_to_the_local_numeric_client() {
        let mut bar = ready();
        let mut peer = bar.sessions[0].clone();
        peer.name = "beta".into();
        peer.is_current_session = false;
        peer.pane_history.insert(1, vec![PaneId::Terminal(7)]);
        peer.panes.panes.get_mut(&0).unwrap()[0].is_focused = false;
        peer.panes.panes.get_mut(&0).unwrap().push(PaneInfo {
            id: 8,
            title: "peer active".into(),
            is_focused: true,
            ..Default::default()
        });
        bar.sessions.push(peer);
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Session("beta".into()));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Switch("beta".into(), 0, Some(PaneId::Terminal(8))))
        );
    }
    #[test]
    fn sidebar_duplicate_named_fallback_tabs_reset_cursor_when_pane_identities_reorder() {
        for (preview, incomplete) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut bar = ready();
            if incomplete {
                bar.sessions.push(SessionInfo {
                    name: "beta".into(),
                    ..Default::default()
                });
            }
            bar.update(
                &Event::GlobalAttentionUpdate(GlobalAttention::build(
                    "alpha",
                    vec![
                        ("alpha".into(), SessionAttention::default()),
                        ("beta".into(), SessionAttention::default()),
                    ],
                )),
                EventContext::default(),
            );
            let event = |tabs: Vec<SessionPreviewTab>| {
                if preview {
                    Event::SessionPreview(SessionPreview {
                        session_name: "beta".into(),
                        tabs,
                        ..Default::default()
                    })
                } else {
                    Event::SessionSuggestions(SessionSuggestions {
                        suggestions: vec![SessionSuggestion {
                            name: "beta".into(),
                            is_running: true,
                            tabs,
                            ..Default::default()
                        }],
                        ..Default::default()
                    })
                }
            };
            let mut tabs: Vec<_> = [11, 22]
                .into_iter()
                .map(|id| SessionPreviewTab {
                    name: "shell".into(),
                    panes: vec![SessionPreviewPane {
                        id,
                        title: format!("pane{id}"),
                        ..Default::default()
                    }],
                    ..Default::default()
                })
                .collect();
            bar.update(&event(tabs.clone()), EventContext::default());
            bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("beta".into(), 0));
            tabs.swap(0, 1);
            bar.update(&event(tabs), EventContext::default());
            assert_eq!(
                bar.clients[&1].cursor,
                Some(Node::Session("beta".into())),
                "preview={preview}, incomplete={incomplete}"
            );
        }
    }
}
