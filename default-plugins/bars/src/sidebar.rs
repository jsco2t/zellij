//! A selectable, left-hand navigation surface. Geometry is shared by its pane slots;
//! cursor, mode and the current-session overlays belong to the viewing client.
use crate::{session_indicator::SessionIndicator, ClientSeed};
use session_manager::attention::{AnimationGate, AttentionIndex, FrameCache, Mark, TimerRequest};
use session_manager::browser::{pane_id, resolve_activation, same_preview_structure, BrowserModel};
use session_manager::session_tree::{SessionTree, TreeNode, TreePane, TreeTab};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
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
    mark: Mark,
    marker_offset: Option<usize>,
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
struct PendingRename {
    client: ClientId,
    node: Node,
    session_id: String,
}
#[derive(Debug)]
struct PendingManagement {
    client: ClientId,
    session_id: String,
    command: SessionManagementCommand,
    previous_tabs: BTreeSet<usize>,
    generation: u64,
    acknowledged: bool,
    attempts: usize,
    deadline: Instant,
    next_check: Instant,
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
    #[cfg(test)]
    Manage(String, String, SessionManagementCommand),
    Notice(String),
    Width(SlotId, usize),
    Focus(PaneId),
    Switch(String, usize, Option<PaneId>),
    Inbox(usize, usize),
    Exit,
    Preview(String),
}
#[derive(Debug, Default)]
pub struct Sidebar {
    pending_management: BTreeMap<String, PendingManagement>,
    management_generation: u64,
    management_timers: Vec<(u64, f64)>,
    pending_renames: BTreeMap<u64, PendingRename>,
    #[cfg(test)]
    next_rename: u64,
    #[cfg(test)]
    management_reads: usize,
    slots: BTreeMap<SlotId, SlotConfig>,
    browser: BrowserModel,
    attention_index: AttentionIndex,
    animation_gate: AnimationGate,
    animation_requests: Vec<TimerRequest>,
    animation_time_ms: u64,
    animation_views: BTreeSet<(SlotId, ClientId)>,
    animation_frames: BTreeMap<(SlotId, ClientId), FrameCache>,
    animation_pending_views: BTreeSet<(SlotId, ClientId)>,
    invisible_views: BTreeSet<(Option<SlotId>, Option<ClientId>)>,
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
    row_cache: std::cell::RefCell<RowCache>,
    #[cfg(test)]
    intents: Vec<Intent>,
    #[cfg(test)]
    pub test_focused_clients: BTreeSet<ClientId>,
    #[cfg(test)]
    focus_queries: std::cell::Cell<usize>,
    #[cfg(test)]
    row_builds: std::cell::Cell<usize>,
    #[cfg(test)]
    full_paints: usize,
}
impl Sidebar {
    pub fn take_management_timers(&mut self) -> Vec<(u64, f64)> {
        std::mem::take(&mut self.management_timers)
    }
    fn send_management(
        &mut self,
        client: ClientId,
        session: String,
        session_id: String,
        command: SessionManagementCommand,
    ) {
        let previous_tabs = self
            .browser
            .sessions
            .iter()
            .find(|s| s.session_id.as_deref() == Some(&session_id))
            .map(|s| s.tabs.iter().map(|t| t.tab_id).collect())
            .unwrap_or_default();
        self.pending_management
            .retain(|_, p| p.client != client || p.session_id != session_id);
        self.management_generation += 1;
        #[cfg(not(test))]
        let request = manage_session(&session, &session_id, command.clone());
        #[cfg(test)]
        let request = {
            self.intents
                .push(Intent::Manage(session, session_id.clone(), command.clone()));
            new_session_management_request_id()
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        self.pending_management.insert(
            request,
            PendingManagement {
                client,
                session_id,
                command,
                previous_tabs,
                generation: self.management_generation,
                acknowledged: false,
                attempts: 0,
                deadline,
                next_check: deadline,
            },
        );
        self.management_timers
            .push((self.management_generation, 5.0));
    }
    fn management_ack(&mut self, client: Option<ClientId>, context: &BTreeMap<String, String>) {
        let Some(request) = context.get("session_management_request") else {
            return;
        };
        let Some(pending) = self.pending_management.get(request) else {
            return;
        };
        if client != Some(pending.client)
            || context.get("session_management_id") != Some(&pending.session_id)
        {
            return;
        }
        if pending.acknowledged {
            return;
        }
        if context.get("session_management_status").map(String::as_str) != Some("ok") {
            self.pending_management.remove(request);
            self.dispatch(Intent::Notice(
                "Could not confirm the requested change. Refresh and try again.".into(),
            ));
            return;
        }
        let pending = self.pending_management.get_mut(request).unwrap();
        pending.acknowledged = true;
        pending.next_check = Instant::now();
        let generation = pending.generation;
        self.management_tick(generation);
    }
    fn management_matches(session: &SessionInfo, pending: &PendingManagement) -> bool {
        match &pending.command {
            SessionManagementCommand::RenameSession { name } => session.name == *name,
            SessionManagementCommand::RenameTab { tab_id, name } => session
                .tabs
                .iter()
                .any(|t| t.tab_id as u64 == *tab_id && t.name == *name),
            SessionManagementCommand::RenamePane { pane_id: id, name } => session
                .panes
                .panes
                .values()
                .flatten()
                .any(|p| pane_id(p) == *id && p.title == *name),
            SessionManagementCommand::NewTab => session
                .tabs
                .iter()
                .any(|t| !pending.previous_tabs.contains(&t.tab_id)),
        }
    }
    fn reconcile_management_snapshot(&mut self, request: &str, sessions: Vec<SessionInfo>) -> bool {
        let Some(pending) = self.pending_management.get(request) else {
            return true;
        };
        let confirmed = sessions
            .iter()
            .find(|s| s.session_id.as_deref() == Some(&pending.session_id))
            .is_some_and(|s| Self::management_matches(s, pending));
        self.apply_session_snapshot(sessions);
        if confirmed {
            self.pending_management.remove(request);
        }
        confirmed
    }
    pub fn management_tick(&mut self, generation: u64) -> RenderResponse {
        let Some(request) = self
            .pending_management
            .iter()
            .find(|(_, p)| p.generation == generation)
            .map(|(r, _)| r.clone())
        else {
            return RenderResponse::Nothing;
        };
        let pending = &self.pending_management[&request];
        if Instant::now() >= pending.deadline {
            let client = pending.client;
            self.pending_management.remove(&request);
            self.dispatch(Intent::Notice("Could not confirm the requested change. It may have completed; refresh before trying again.".into()));
            return RenderResponse::Client(client);
        }
        if !pending.acknowledged || Instant::now() < pending.next_check {
            self.management_timers.push((
                generation,
                pending
                    .next_check
                    .saturating_duration_since(Instant::now())
                    .as_secs_f64()
                    .max(0.001),
            ));
            return RenderResponse::Nothing;
        }
        let client = pending.client;
        #[cfg(test)]
        {
            self.management_reads += 1;
        }
        #[cfg(not(test))]
        let snapshot = get_session_list().ok().map(|s| s.live_sessions);
        #[cfg(test)]
        let snapshot = Some(self.browser.sessions.clone());
        if snapshot.is_some_and(|sessions| self.reconcile_management_snapshot(&request, sessions)) {
            return RenderResponse::Slots(self.slots.keys().copied().collect());
        }
        const RETRIES: [f64; 5] = [0.1, 0.2, 0.4, 0.8, 1.6];
        if let Some(pending) = self.pending_management.get_mut(&request) {
            if let Some(delay) = RETRIES.get(pending.attempts) {
                pending.attempts += 1;
                pending.next_check = Instant::now() + Duration::from_secs_f64(*delay);
                self.management_timers.push((generation, *delay));
            } else {
                self.pending_management.remove(&request);
                self.dispatch(Intent::Notice("Could not confirm the requested change. It may have completed; refresh before trying again.".into()));
            }
        }
        RenderResponse::Client(client)
    }
    /// Resolve advisory inventories only at explicit user action boundaries.
    pub fn refresh_management_snapshot(&mut self, client: ClientId) -> bool {
        #[cfg(not(test))]
        {
            match get_session_list() {
                Ok(snapshot) => self.accept_management_snapshot(client, snapshot.live_sessions),
                Err(_) => {
                    self.dispatch(Intent::Notice(
                        "Could not refresh the selected session. Try again.".into(),
                    ));
                    false
                },
            }
        }
        #[cfg(test)]
        {
            let _ = client;
            true
        }
    }
    fn accept_management_snapshot(&mut self, client: ClientId, sessions: Vec<SessionInfo>) -> bool {
        let previous = self.selected_management_target(client).map(|(_, id, _)| id);
        self.apply_session_snapshot(sessions);
        let fresh = self.selected_management_target(client).map(|(_, id, _)| id);
        if previous.is_some() && previous != fresh {
            self.dispatch(Intent::Notice(
                "The selected item changed. Select it again.".into(),
            ));
            return false;
        }
        true
    }
    pub fn shortcut_availability(&self, client: ClientId) -> (bool, bool) {
        let enabled = self
            .clients
            .get(&client)
            .is_some_and(|c| c.mode.mode == InputMode::Normal)
            && self.selected_management_target(client).is_some();
        (enabled, enabled)
    }
    fn selected_management_target(&self, client: ClientId) -> Option<(Node, String, String)> {
        let node = self.clients.get(&client)?.cursor.clone()?;
        self.management_target(client, node)
    }
    fn management_target(&self, client: ClientId, node: Node) -> Option<(Node, String, String)> {
        let name = match &node {
            Node::Session(name) | Node::Tab(name, _) | Node::Pane(name, _, _) => name,
            Node::Inbox => return None,
        };
        let sessions = self.sessions_for(client);
        let session = sessions.iter().find(|s| &s.name == name)?;
        let session_id = session.session_id.clone().filter(|id| !id.is_empty())?;
        let title = match &node {
            Node::Session(_) => session.name.clone(),
            Node::Tab(_, id) => session.tabs.iter().find(|t| t.tab_id == *id)?.name.clone(),
            Node::Pane(_, tab_id, id) => {
                let tab = session.tabs.iter().find(|t| t.tab_id == *tab_id)?;
                session
                    .panes
                    .panes
                    .get(&tab.position)?
                    .iter()
                    .find(|p| pane_id(p) == *id && self.content_pane(session, p))?
                    .title
                    .clone()
            },
            Node::Inbox => return None,
        };
        Some((node, session_id, title))
    }
    fn rename_selected(&mut self, client: ClientId) {
        if !self.refresh_management_snapshot(client) {
            return;
        }
        let Some((node, session_id, title)) = self.selected_management_target(client) else {
            self.dispatch(Intent::Notice(
                "Select an available live session, tab or pane to rename.".into(),
            ));
            return;
        };
        if self.pending_renames.values().any(|p| p.client == client) {
            return;
        }
        let kind = match node {
            Node::Session(_) => "session",
            Node::Tab(..) => "tab",
            Node::Pane(..) => "pane",
            Node::Inbox => return,
        };
        #[cfg(not(test))]
        let request_id = prompt(
            PromptRequest::input(format!("New {kind} name"))
                .title(format!("Rename {kind}: {title}"))
                .default(title)
                .required(),
        );
        #[cfg(test)]
        let request_id = {
            let _ = (kind, title);
            self.next_rename += 1;
            self.next_rename
        };
        self.pending_renames.insert(
            request_id,
            PendingRename {
                client,
                node,
                session_id,
            },
        );
    }
    fn rename_result(&mut self, request_id: u64, result: &PromptResult) {
        let Some(pending) = self.pending_renames.remove(&request_id) else {
            return;
        };
        let PromptResult::Answered(PromptValue::Text(name)) = result else {
            return;
        };
        if name.trim().is_empty() {
            return;
        }
        // Validate the frozen item, not whichever row the client selected later.
        if !self.clients.contains_key(&pending.client) {
            return;
        }
        let target = self.management_target(pending.client, pending.node);
        let Some((node, identity, _)) = target else {
            self.dispatch(Intent::Notice(
                "The selected item is no longer available.".into(),
            ));
            return;
        };
        if identity != pending.session_id {
            self.dispatch(Intent::Notice(
                "The selected session has been replaced. Select it again.".into(),
            ));
            return;
        }
        let (session, command) = match node {
            Node::Session(session) => (
                session,
                SessionManagementCommand::RenameSession { name: name.clone() },
            ),
            Node::Tab(session, tab_id) => (
                session,
                SessionManagementCommand::RenameTab {
                    tab_id: tab_id as u64,
                    name: name.clone(),
                },
            ),
            Node::Pane(session, _, pane_id) => (
                session,
                SessionManagementCommand::RenamePane {
                    pane_id,
                    name: name.clone(),
                },
            ),
            Node::Inbox => return,
        };
        self.send_management(pending.client, session, identity, command);
    }
    fn create_selected_tab(&mut self, client: ClientId) {
        if !self.refresh_management_snapshot(client) {
            return;
        }
        let Some((node, identity, _)) = self.selected_management_target(client) else {
            self.dispatch(Intent::Notice(
                "Select an available live session to create a tab.".into(),
            ));
            return;
        };
        let session = match node {
            Node::Session(s) | Node::Tab(s, _) | Node::Pane(s, _, _) => s,
            Node::Inbox => return,
        };
        self.send_management(client, session, identity, SessionManagementCommand::NewTab);
    }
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
        active_tab?;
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
    pub fn take_animation_timer_requests(&mut self) -> Vec<TimerRequest> {
        std::mem::take(&mut self.animation_requests)
    }
    fn animation_visible(&self, slot: SlotId, client: ClientId) -> bool {
        ![
            (None, None),
            (Some(slot), None),
            (None, Some(client)),
            (Some(slot), Some(client)),
        ]
        .iter()
        .any(|key| self.invisible_views.contains(key))
    }
    fn arm_animation(&mut self) {
        if let Some(request) = self
            .animation_gate
            .arm(self.animation_time_ms, !self.animation_views.is_empty())
        {
            self.animation_requests.push(request);
        }
    }
    fn invalidate_animation_frames(&mut self, client: Option<ClientId>) {
        self.animation_frames
            .retain(|(_, id), _| client.is_some_and(|client| client != *id));
        self.animation_pending_views
            .retain(|(_, id)| client.is_some_and(|client| client != *id));
    }
    pub fn animation_tick(&mut self, ticket: u64, now_ms: u64) -> RenderResponse {
        if !self.animation_gate.fired(ticket, now_ms) {
            return RenderResponse::Nothing;
        }
        self.animation_time_ms = now_ms;
        let slots: BTreeSet<_> = self.animation_views.iter().map(|(slot, _)| *slot).collect();
        // A slot response renders every visible client, including idle viewports.
        self.animation_pending_views = self
            .animation_frames
            .keys()
            .filter(|(slot, client)| slots.contains(slot) && self.animation_visible(*slot, *client))
            .copied()
            .collect();
        self.arm_animation();
        if slots.is_empty() {
            RenderResponse::Nothing
        } else {
            RenderResponse::Slots(slots.into_iter().collect())
        }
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
        let mut gate = std::mem::take(&mut self.animation_gate);
        gate.reset();
        *self = Self::default();
        self.animation_gate = gate;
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
        self.pending_management.retain(|_, p| p.client != id);
        self.pending_renames.retain(|_, p| p.client != id);
        self.clients.remove(&id);
        self.animation_views.retain(|(_, client)| *client != id);
        self.invalidate_animation_frames(Some(id));
        self.invisible_views
            .retain(|(_, client)| *client != Some(id));
        self.arm_animation();
        self.row_cache
            .borrow_mut()
            .retain(|(client, _), _| *client != id);
        self.focused_panes.borrow_mut().remove(&id);
        self.dimensions.retain(|(_, client), _| *client != id);
        self.opening_decisions.retain(|(_, client)| *client != id);
    }
    pub fn slot_added(&mut self, slot: &Slot) {
        self.animation_views.retain(|(id, _)| *id != slot.id);
        self.animation_frames.retain(|(id, _), _| *id != slot.id);
        self.animation_pending_views
            .retain(|(id, _)| *id != slot.id);
        self.invisible_views.retain(|(id, _)| *id != Some(slot.id));
        self.arm_animation();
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
            EventType::ActionComplete,
            EventType::PromptResult,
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
            EventType::Visible,
        ]);
        request_permission(&[
            PermissionType::OpenTerminalsOrPlugins,
            PermissionType::ReadApplicationState,
            PermissionType::ChangeApplicationState,
        ]);
    }
    pub fn slot_removed(&mut self, id: SlotId) {
        self.animation_views.retain(|(slot, _)| *slot != id);
        self.animation_frames.retain(|(slot, _), _| *slot != id);
        self.animation_pending_views.retain(|(slot, _)| *slot != id);
        self.invisible_views.retain(|(slot, _)| *slot != Some(id));
        self.arm_animation();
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
            Intent::Notice(message) => {
                prompt(PromptRequest::notify(message).title("Sidebar"));
            },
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
        self.invalidate_animation_frames(None);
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
        self.invalidate_animation_frames(None);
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
            .browser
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
                                .browser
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
        let client = self.clients.get(&id);
        self.browser.sessions_for(
            client.and_then(|c| {
                if c.mode.mode == InputMode::RenameSession {
                    self.browser
                        .sessions
                        .iter()
                        .find(|s| s.is_current_session)
                        .map(|s| s.name.as_str())
                } else {
                    c.mode.session_name.as_deref()
                }
            }),
            client.and_then(|c| c.tabs.as_deref()),
            client.and_then(|c| c.panes.as_ref()),
            self.indicator.global.as_ref(),
        )
    }
    fn content_pane(&self, session: &SessionInfo, pane: &PaneInfo) -> bool {
        if pane.is_plugin {
            if session.is_current_session && self.slots.contains_key(&pane.id) {
                return false;
            }
            let plugin = session.plugins.get(&pane.id);
            let role = plugin.and_then(|p| p.configuration.get("role").map(String::as_str));
            // Persisted peer inventories omit plugin configuration, but retain
            // each pane's URL, including hidden background and sidebar plugins.
            let location = plugin
                .map(|p| p.location.as_str())
                .or(pane.plugin_url.as_deref());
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
                location,
                Some(
                    "zellij:bars"
                        | "zellij:tab-bar"
                        | "zellij:status-bar"
                        | "zellij:compact-bar"
                        | "tab-bar"
                        | "status-bar"
                        | "compact-bar"
                        | "sidebar"
                )
            ) {
                return false;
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
    fn pane_mark(&self, session: &SessionInfo, pane: &PaneInfo) -> Mark {
        if self.indicator.global.is_some() {
            self.attention_index
                .pane(None, &session.name, &pane_id(pane))
        } else {
            Mark {
                status: pane.attention.effective_status(),
                muted: pane.attention.is_muted(),
            }
        }
    }
    fn tab_mark(&self, session: &SessionInfo, tab: &TabInfo) -> Mark {
        if self.indicator.global.is_some() {
            self.attention_index.tab(
                None,
                &session.name,
                session
                    .panes
                    .panes
                    .get(&tab.position)
                    .into_iter()
                    .flatten()
                    .filter(|pane| self.content_pane(session, pane))
                    .map(pane_id),
            )
        } else {
            session
                .panes
                .panes
                .get(&tab.position)
                .into_iter()
                .flatten()
                .filter(|pane| self.content_pane(session, pane))
                .map(|pane| self.pane_mark(session, pane))
                .max_by_key(|mark| mark.status)
                .unwrap_or_default()
        }
    }
    fn session_mark(&self, session: &SessionInfo) -> Mark {
        if self.indicator.global.is_some() {
            self.attention_index.session(None, &session.name)
        } else {
            session
                .tabs
                .iter()
                .map(|tab| self.tab_mark(session, tab))
                .max_by_key(|mark| mark.status)
                .unwrap_or_default()
        }
    }
    fn build_rows(&self, id: ClientId, compact: bool) -> Vec<Row> {
        #[cfg(test)]
        self.row_builds.set(self.row_builds.get() + 1);
        let sessions = self.sessions_for(id);
        let mut tree = SessionTree::default();
        let mut listed = Vec::with_capacity(sessions.len());
        for (index, session) in sessions.iter().enumerate() {
            listed.push((index, session.name.clone(), false));
            tree.expanded.insert(session.name.clone());
            let tabs = session
                .tabs
                .iter()
                .enumerate()
                .map(|(tab_index, tab)| {
                    if !compact {
                        tree.expanded_tabs.insert((session.name.clone(), tab_index));
                    }
                    TreeTab {
                        name: tab.name.clone(),
                        active: tab.active,
                        panes: session
                            .panes
                            .panes
                            .get(&tab.position)
                            .into_iter()
                            .flatten()
                            .filter(|pane| self.content_pane(session, pane))
                            .map(|pane| TreePane {
                                id: pane.id,
                                is_plugin: pane.is_plugin,
                                title: pane.title.clone(),
                                focused: pane.is_focused,
                            })
                            .collect(),
                    }
                })
                .collect();
            tree.set_children(&session.name, tabs);
        }
        let mut rows = vec![Row {
            node: Some(Node::Inbox),
            text: if compact { "i:".into() } else { "Inbox".into() },
            active: false,
            attention: false,
            mark: Mark::default(),
            marker_offset: None,
        }];
        for row in tree.flatten_grouped(&listed, false, 0) {
            let session = &sessions[row.original_index];
            match row.node {
                TreeNode::Session => {
                    let mark = self.session_mark(session);
                    if row.original_index > 0 {
                        rows.push(Row {
                            node: None,
                            text: String::new(),
                            active: false,
                            attention: false,
                            mark: Mark::default(),
                            marker_offset: None,
                        });
                    }
                    let session_label = if session.is_current_session
                        && self
                            .clients
                            .get(&id)
                            .is_some_and(|c| c.mode.mode == InputMode::RenameSession)
                    {
                        self.clients[&id]
                            .mode
                            .session_name
                            .as_deref()
                            .filter(|name| !name.is_empty())
                            .unwrap_or("Enter name...")
                    } else {
                        &session.name
                    };
                    rows.push(Row {
                        node: Some(Node::Session(session.name.clone())),
                        text: if compact {
                            compact_label(session_label, row.original_index + 1)
                        } else {
                            if mark.working() {
                                format!(
                                    "{}  {}",
                                    if session.is_current_session { "*" } else { " " },
                                    session_label
                                )
                            } else {
                                format!(
                                    "{} {}",
                                    if session.is_current_session { "*" } else { " " },
                                    session_label
                                )
                            }
                        },
                        active: session.is_current_session,
                        attention: false,
                        mark,
                        marker_offset: Some(1),
                    });
                },
                TreeNode::Tab(index) => {
                    let tab = &session.tabs[index];
                    let mark = self.tab_mark(session, tab);
                    let tab_label = if session.is_current_session
                        && tab.name.is_empty()
                        && self
                            .clients
                            .get(&id)
                            .is_some_and(|c| c.mode.mode == InputMode::RenameTab)
                    {
                        "Enter name..."
                    } else {
                        &tab.name
                    };
                    rows.push(Row {
                        node: Some(Node::Tab(session.name.clone(), tab.tab_id)),
                        text: if compact {
                            compact_label(tab_label, index + 1)
                        } else {
                            if mark.working() {
                                format!("  {}  {}", if tab.active { "*" } else { " " }, tab_label)
                            } else {
                                format!("  {} {}", if tab.active { "*" } else { " " }, tab_label)
                            }
                        },
                        active: tab.active,
                        attention: false,
                        mark,
                        marker_offset: Some(3),
                    });
                },
                TreeNode::Pane(tab_index, pane_index) => {
                    let tab = &session.tabs[tab_index];
                    let pane = &tree.children[&session.name][tab_index].panes[pane_index];
                    let id = if pane.is_plugin {
                        PaneId::Plugin(pane.id)
                    } else {
                        PaneId::Terminal(pane.id)
                    };
                    let mark = session
                        .panes
                        .panes
                        .get(&tab.position)
                        .into_iter()
                        .flatten()
                        .find(|p| pane_id(p) == id)
                        .map(|p| self.pane_mark(session, p))
                        .unwrap_or_default();
                    let attention = mark.status == AttentionStatus::NeedsYou;
                    let active = tab.active && pane.focused;
                    rows.push(Row {
                        node: Some(Node::Pane(session.name.clone(), tab.tab_id, id)),
                        text: format!(
                            "    {}{} {}",
                            if active { "*" } else { " " },
                            if attention { "!" } else { " " },
                            pane.title
                        ),
                        active,
                        attention,
                        mark,
                        marker_offset: Some(5),
                    });
                },
                TreeNode::Exited | TreeNode::Recent => {},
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
    fn apply_session_snapshot(&mut self, sessions: Vec<SessionInfo>) {
        self.invalidate_animation_frames(None);
        self.row_cache.borrow_mut().clear();
        self.browser.replace_sessions(sessions);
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
        let Some(target) = resolve_activation(
            session,
            tab_id,
            selected_pane.or(historical).or(remembered),
            |pane| self.content_pane(session, pane),
        ) else {
            return;
        };
        let pane = target.pane_id;
        if session.is_current_session {
            if let Some(pane) = pane {
                self.dispatch(Intent::Focus(pane));
            }
        } else {
            self.dispatch(Intent::Switch(name, target.tab_position, pane));
        }
    }
    pub fn update(&mut self, event: &Event, context: EventContext) -> RenderResponse {
        if let Event::ClientTimer(_) = event {
            let now = Instant::now();
            let generations: Vec<_> = self
                .pending_management
                .values()
                .filter(|pending| {
                    Some(pending.client) == context.client_id
                        && (now >= pending.deadline
                            || pending.acknowledged && now >= pending.next_check)
                })
                .map(|pending| pending.generation)
                .collect();
            let mut response = RenderResponse::Nothing;
            for generation in generations {
                response = response.merge(self.management_tick(generation));
            }
            return response;
        }
        if matches!(event, Event::Visible(_))
            && context
                .slot_id
                .is_some_and(|slot| !self.slots.contains_key(&slot))
        {
            return RenderResponse::Nothing;
        }
        if !matches!(event, Event::Timer(_)) {
            self.invalidate_animation_frames(context.client_id);
        }
        if let Event::Visible(visible) = event {
            let key = (context.slot_id, context.client_id);
            if *visible {
                self.invisible_views.remove(&key);
            } else {
                self.invisible_views.insert(key);
                self.animation_views.retain(|(slot, id)| {
                    !(context.slot_id.is_none_or(|s| s == *slot)
                        && context.client_id.is_none_or(|c| c == *id))
                });
            }
            self.arm_animation();
            return if *visible {
                RenderResponse::Slots(self.slots.keys().copied().collect())
            } else {
                RenderResponse::Nothing
            };
        }
        if let Event::TabUpdate(_) = event {
            self.animation_views
                .retain(|(_, id)| context.client_id.is_some_and(|client| client != *id));
            self.arm_animation();
        }
        if let Event::GlobalAttentionUpdate(global) = event {
            self.attention_index.update(global);
        }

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
            Event::ActionComplete(_, _, completion) => {
                self.management_ack(context.client_id, completion)
            },
            Event::PromptResult(request_id, result) => self.rename_result(*request_id, result),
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
                        .browser
                        .previews
                        .get(&preview.session_name)
                        .map(|old| !same_preview_structure(old, &preview.tabs))
                        .unwrap_or(false);
                    if changed
                        && !self
                            .browser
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
                    self.browser.set_preview(preview);
                }
            },
            Event::SessionSuggestions(suggestions) => {
                for summary in &suggestions.suggestions {
                    let changed = self
                        .browser
                        .suggestions
                        .iter()
                        .find(|old| old.name == summary.name)
                        .map(|old| !same_preview_structure(&old.tabs, &summary.tabs))
                        .unwrap_or(false);
                    if changed
                        && !self
                            .browser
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
                self.browser
                    .set_suggestions(suggestions.suggestions.clone());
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
                    if key.key_modifiers.is_empty()
                        && self.clients[&id].mode.mode == InputMode::Normal
                    {
                        match key.bare_key {
                            BareKey::Char('r') => {
                                self.rename_selected(id);
                                return RenderResponse::Client(id);
                            },
                            BareKey::Char('c') => {
                                self.create_selected_tab(id);
                                return RenderResponse::Client(id);
                            },
                            _ => {},
                        }
                    }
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
    #[cfg(test)]
    pub fn render(&mut self, rows: usize, cols: usize, slot: SlotId, id: ClientId) {
        let output = self.render_output(rows, cols, slot, id);
        crate::output::emit(&output);
    }
    // Apply host effects before producing frame bytes.
    pub fn render_output(
        &mut self,
        rows: usize,
        cols: usize,
        slot: SlotId,
        id: ClientId,
    ) -> String {
        self.client_connected(id);
        let key = (slot, id);
        #[cfg(not(test))]
        {
            self.animation_time_ms = crate::timers::now_ms();
        }
        if !self.animation_visible(slot, id) {
            self.animation_views.remove(&key);
            self.animation_frames.remove(&key);
            self.arm_animation();
            return String::new();
        }
        if self.dimensions.get(&key) == Some(&(rows, cols))
            && self.animation_pending_views.remove(&key)
        {
            if let Some(cache) = self.animation_frames.get(&key) {
                let output = cache.render(self.animation_time_ms);
                self.arm_animation();
                return output;
            }
        }
        #[cfg(test)]
        {
            self.full_paints += 1;
        }
        let first_render = !self
            .dimensions
            .get(&(slot, id))
            .map(|(r, c)| *r > 0 && *c > 0)
            .unwrap_or(false);
        self.dimensions.insert((slot, id), (rows, cols));
        if rows == 0 || cols == 0 {
            return String::new();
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
        let simplified = !self.clients[&id].mode.capabilities.arrow_fonts;
        let mut marker_ranges = Vec::new();
        let mut emphasis_ranges = Vec::new();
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
            let mut glyph_offset = None;
            let style_animation = row.mark.working() && compact && display_width(&label) >= 3;
            if row.mark.working() {
                let glyph = row.mark.text(self.animation_time_ms, simplified);
                if compact {
                    if display_width(&label) < 3 {
                        glyph_offset = Some(label.len());
                        label.push_str(glyph);
                    }
                } else if let Some(offset) = row.marker_offset {
                    label.replace_range(offset..offset + 1, glyph);
                    glyph_offset = Some(offset);
                }
            } else if compact && row.active && display_width(&label) < 3 {
                label.push('*');
            }
            let mut label = padded(&label, geometry.width);
            if style_animation {
                label.insert_str(0, "\u{1b}[24m");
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
            } else if row.mark.working() {
                colors.emphasis_1
            } else {
                colors.base
            };
            ansi_styled_line(
                &mut output,
                &label,
                geometry.x,
                geometry.tree + y,
                foreground,
                colors.background,
                matches!(row.node, Some(Node::Session(..))),
            );
            let label_start = output.len() - "\u{1b}[0m".len() - label.len();
            if let Some(offset) = glyph_offset {
                let glyph = row.mark.text(self.animation_time_ms, simplified);
                if offset + glyph.len() <= label.len() {
                    marker_ranges.push(label_start + offset..label_start + offset + glyph.len());
                }
            }
            if style_animation {
                emphasis_ranges.push(label_start..label_start + "\u{1b}[24m".len());
            }
        }
        let cache = FrameCache {
            bytes: output,
            markers: marker_ranges,
            emphasis: emphasis_ranges,
            simplified,
            encoding: session_manager::attention::MarkerEncoding::Ansi,
        };
        if cache.has_working() {
            self.animation_views.insert(key);
        } else {
            self.animation_views.remove(&key);
        }
        let output = cache.render(self.animation_time_ms);
        self.animation_frames.insert(key, cache);
        self.arm_animation();
        output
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

type RowCache = BTreeMap<(ClientId, bool), std::rc::Rc<Vec<Row>>>;
#[cfg(test)]
mod tests {
    use super::*;
    fn manageable() -> Sidebar {
        let mut bar = ready();
        bar.browser.sessions[0].session_id = Some("aaaaaaaaaaaa".into());
        bar
    }
    fn queue_rename(bar: &mut Sidebar) -> String {
        bar.send_management(
            1,
            "alpha".into(),
            "aaaaaaaaaaaa".into(),
            SessionManagementCommand::RenameTab {
                tab_id: 42,
                name: "confirmed".into(),
            },
        );
        bar.pending_management.keys().next().unwrap().clone()
    }
    fn completion(request: &str) -> BTreeMap<String, String> {
        [
            ("session_management_request".into(), request.into()),
            ("session_management_id".into(), "aaaaaaaaaaaa".into()),
            ("session_management_status".into(), "ok".into()),
        ]
        .into()
    }
    #[test]
    fn sidebar_management_confirmation_requires_ack_and_actual_metadata() {
        let mut bar = manageable();
        let request = queue_rename(&mut bar);
        let generation = bar.pending_management[&request].generation;
        bar.browser.sessions[0].tabs[0].name = "confirmed".into();
        bar.management_tick(generation);
        assert!(bar.pending_management.contains_key(&request));
        assert_eq!(bar.management_reads, 0);
        bar.management_ack(Some(2), &completion(&request));
        assert!(bar.pending_management.contains_key(&request));
        let mut wrong_identity = completion(&request);
        wrong_identity.insert("session_management_id".into(), "bbbbbbbbbbbb".into());
        bar.management_ack(Some(1), &wrong_identity);
        assert!(bar.pending_management.contains_key(&request));
        bar.management_ack(Some(1), &completion(&request));
        assert!(bar.pending_management.is_empty());
        assert_eq!(bar.management_reads, 1);
        bar.management_tick(generation);
        assert_eq!(bar.management_reads, 1);
        assert_eq!(
            bar.intents
                .iter()
                .filter(|i| matches!(i, Intent::Manage(..)))
                .count(),
            1
        );
    }
    #[test]
    fn sidebar_management_old_reload_ack_and_lost_ack_cannot_consume_new_request() {
        let mut previous = manageable();
        let old = queue_rename(&mut previous);
        let mut bar = manageable();
        let current = queue_rename(&mut bar);
        assert_ne!(old, current);
        bar.management_ack(Some(1), &completion(&old));
        assert!(bar.pending_management.contains_key(&current));
        assert_eq!(bar.management_reads, 0);
        let pending = bar.pending_management.get_mut(&current).unwrap();
        pending.deadline = Instant::now() - Duration::from_secs(1);
        let generation = pending.generation;
        bar.management_tick(generation);
        assert!(bar.pending_management.is_empty());
        assert_eq!(bar.management_reads, 0);
        assert!(
            matches!(bar.intents.last(),Some(Intent::Notice(message)) if message.contains("Could not confirm"))
        );
        bar.management_ack(Some(1), &completion(&current));
        bar.management_tick(generation);
        assert_eq!(bar.management_reads, 0);
    }
    #[test]
    fn sidebar_management_metadata_retries_are_bounded_and_never_replay_writes() {
        let mut bar = manageable();
        let request = queue_rename(&mut bar);
        bar.management_ack(Some(1), &completion(&request));
        for _ in 0..6 {
            let Some(pending) = bar.pending_management.get_mut(&request) else {
                break;
            };
            pending.next_check = Instant::now() - Duration::from_secs(1);
            let generation = pending.generation;
            bar.management_tick(generation);
        }
        assert!(bar.pending_management.is_empty());
        assert_eq!(bar.management_reads, 6);
        assert_eq!(
            bar.intents
                .iter()
                .filter(|i| matches!(i, Intent::Manage(..)))
                .count(),
            1
        );
    }
    #[test]
    fn sidebar_management_disconnect_discards_pending_refreshes() {
        let mut bar = manageable();
        let request = queue_rename(&mut bar);
        let generation = bar.pending_management[&request].generation;
        bar.client_disconnected(1);
        bar.management_ack(Some(1), &completion(&request));
        bar.management_tick(generation);
        assert!(bar.pending_management.is_empty());
        assert_eq!(bar.management_reads, 0);
    }
    #[test]
    fn sidebar_management_client_timers_only_wake_the_owning_clients_due_work() {
        let mut bar = manageable();
        bar.send_management(
            2,
            "alpha".into(),
            "aaaaaaaaaaaa".into(),
            SessionManagementCommand::RenameTab {
                tab_id: 42,
                name: "confirmed".into(),
            },
        );
        let request = bar.pending_management.keys().next().unwrap().clone();
        let context = |client| EventContext {
            client_id: Some(client),
            slot_id: None,
        };
        assert_eq!(
            bar.update(&Event::ClientTimer(0.1), context(2)),
            RenderResponse::Nothing
        );
        assert_eq!(
            bar.management_reads, 0,
            "early timers must not poll metadata"
        );
        bar.pending_management.get_mut(&request).unwrap().deadline =
            Instant::now() - Duration::from_secs(1);
        assert_eq!(
            bar.update(&Event::ClientTimer(5.0), context(1)),
            RenderResponse::Nothing
        );
        assert!(bar.pending_management.contains_key(&request));
        assert_eq!(
            bar.update(&Event::ClientTimer(5.0), context(2)),
            RenderResponse::Client(2)
        );
        assert!(bar.pending_management.is_empty());
        assert_eq!(bar.management_reads, 0);
    }
    #[test]
    fn sidebar_management_coalesces_only_refreshes_and_reports_failed_ack() {
        let mut bar = manageable();
        let old = queue_rename(&mut bar);
        let old_generation = bar.pending_management[&old].generation;
        let new = queue_rename(&mut bar);
        assert_ne!(old, new);
        bar.management_ack(Some(1), &completion(&old));
        bar.management_tick(old_generation);
        assert!(bar.pending_management.contains_key(&new));
        assert_eq!(bar.management_reads, 0);
        assert_eq!(
            bar.intents
                .iter()
                .filter(|i| matches!(i, Intent::Manage(..)))
                .count(),
            2,
            "coalescing must not remove either write"
        );
        let mut error = completion(&new);
        error.insert("session_management_status".into(), "error".into());
        bar.management_ack(Some(1), &error);
        assert!(bar.pending_management.is_empty());
        assert_eq!(bar.management_reads, 0);
        assert!(
            matches!(bar.intents.last(),Some(Intent::Notice(m)) if m.contains("Could not confirm"))
        );
    }
    #[test]
    fn sidebar_shortcuts_resolve_advisory_identity_without_retargeting_replacements() {
        let mut bar = ready();
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("alpha".into(), 42));
        assert_eq!(bar.shortcut_availability(1), (false, false));
        let mut fresh = bar.browser.sessions.clone();
        fresh[0].session_id = Some("aaaaaaaaaaaa".into());
        assert!(bar.accept_management_snapshot(1, fresh));
        assert_eq!(bar.shortcut_availability(1), (true, true));
        assert_eq!(bar.clients[&1].cursor, Some(Node::Tab("alpha".into(), 42)));
        let mut replaced = bar.browser.sessions.clone();
        replaced[0].session_id = Some("bbbbbbbbbbbb".into());
        assert!(!bar.accept_management_snapshot(1, replaced));
        assert!(!bar.intents.iter().any(|i| matches!(i, Intent::Manage(..))));
        assert!(matches!(bar.intents.last(), Some(Intent::Notice(_))));
    }
    #[test]
    fn sidebar_shortcuts_freeze_targets_and_keep_clients_independent() {
        let mut bar = manageable();
        bar.client_connected(2);
        bar.clients.get_mut(&2).unwrap().mode.session_name = Some("alpha".into());
        for (client, node) in [
            (1, Node::Tab("alpha".into(), 42)),
            (2, Node::Pane("alpha".into(), 42, PaneId::Terminal(7))),
        ] {
            bar.clients.get_mut(&client).unwrap().cursor = Some(node);
            press(&mut bar, client, "r");
        }
        assert_eq!(bar.pending_renames.len(), 2);
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Session("alpha".into()));
        bar.rename_result(
            1,
            &PromptResult::Answered(PromptValue::Text("編集中".into())),
        );
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Manage(
                "alpha".into(),
                "aaaaaaaaaaaa".into(),
                SessionManagementCommand::RenameTab {
                    tab_id: 42,
                    name: "編集中".into()
                }
            ))
        );
        assert_eq!(bar.pending_renames.len(), 1);
        bar.rename_result(2, &PromptResult::Cancelled);
        assert!(bar.pending_renames.is_empty());
    }
    #[test]
    fn sidebar_shortcuts_reject_stale_and_replaced_targets() {
        for replaced in [false, true] {
            let mut bar = manageable();
            bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("alpha".into(), 42));
            press(&mut bar, 1, "r");
            if replaced {
                bar.browser.sessions[0].session_id = Some("bbbbbbbbbbbb".into());
            } else {
                bar.browser.sessions[0].tabs.clear();
            }
            bar.rename_result(
                1,
                &PromptResult::Answered(PromptValue::Text("must-not-land".into())),
            );
            assert!(!bar.intents.iter().any(|i| matches!(i, Intent::Manage(..))));
            assert!(matches!(bar.intents.last(), Some(Intent::Notice(_))));
        }
    }
    #[test]
    fn sidebar_shortcuts_respect_modes_and_require_live_identity() {
        let mut bar = manageable();
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Session("alpha".into()));
        assert_eq!(bar.shortcut_availability(1), (true, true));
        bar.clients.get_mut(&1).unwrap().mode.mode = InputMode::Tmux;
        press(&mut bar, 1, "r");
        press(&mut bar, 1, "c");
        assert!(bar.pending_renames.is_empty());
        assert!(bar.intents.is_empty());
        assert_eq!(bar.shortcut_availability(1), (false, false));
        bar.clients.get_mut(&1).unwrap().mode.mode = InputMode::Normal;
        press(&mut bar, 1, "c");
        assert!(
            matches!(bar.intents.last(),Some(Intent::Manage(_,id,SessionManagementCommand::NewTab)) if id=="aaaaaaaaaaaa")
        );
        bar.browser.sessions[0].session_id = None;
        assert_eq!(bar.shortcut_availability(1), (false, false));
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Inbox);
        press(&mut bar, 1, "r");
        assert!(matches!(bar.intents.last(), Some(Intent::Notice(_))));
    }
    #[test]
    fn sidebar_rename_shortcut_opens_a_targeted_prompt() {
        let mut bar = ready();
        bar.browser.sessions[0].session_id = Some("aaaaaaaaaaaa".into());
        bar.clients.get_mut(&1).unwrap().cursor = Some(Node::Tab("alpha".into(), 42));
        bar.update(
            &Event::Key(KeyWithModifier::new(BareKey::Char('r'))),
            EventContext {
                client_id: Some(1),
                slot_id: Some(1),
            },
        );
        assert_eq!(
            bar.pending_renames.len(),
            1,
            "r must open a rename prompt for the selected tab"
        );
    }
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
        bar.browser.sessions = vec![session];
        bar.clients.entry(1).or_default().mode.session_name = Some("alpha".into());
        bar
    }
    #[test]
    fn global_session_rename_keeps_identity_and_renders_draft() {
        let mut bar = example();
        bar.clients.get_mut(&1).unwrap().mode.mode = InputMode::RenameSession;
        for draft in ["", "計画"] {
            bar.clients.get_mut(&1).unwrap().mode.session_name = Some(draft.into());
            let rows = bar.build_rows(1, false);
            let sessions: Vec<_> = rows
                .iter()
                .filter(|r| matches!(r.node, Some(Node::Session(_))))
                .collect();
            assert_eq!(sessions.len(), 1, "draft must not create a phantom session");
            assert_eq!(sessions[0].node, Some(Node::Session("alpha".into())));
            assert!(sessions[0].text.contains(if draft.is_empty() {
                "Enter name..."
            } else {
                draft
            }));
            assert_eq!(bar.browser.sessions[0].name, "alpha");
        }
    }
    #[test]
    fn global_tab_rename_placeholder_is_client_local_and_not_saved() {
        let mut bar = example();
        bar.clients.get_mut(&1).unwrap().mode.mode = InputMode::RenameTab;
        bar.clients.entry(2).or_default().mode.session_name = Some("alpha".into());
        bar.browser.sessions[0].tabs[0].name.clear();
        assert!(bar
            .build_rows(1, false)
            .iter()
            .any(|r| r.text.contains("Enter name...")));
        assert!(!bar
            .build_rows(2, false)
            .iter()
            .any(|r| r.text.contains("Enter name...")));
        assert!(bar.browser.sessions[0].tabs[0].name.is_empty());
    }
    fn working_bar() -> Sidebar {
        let mut bar = ready();
        bar.browser.sessions[0].panes.panes.get_mut(&0).unwrap()[0]
            .attention
            .status = AttentionStatus::Working;
        bar
    }
    #[test]
    fn animation_advances_visible_markers_without_rebuilding_or_querying() {
        let mut bar = working_bar();
        crate::output::take_captured();
        bar.render(24, 22, 1, 1);
        let mut output = crate::output::take_captured();
        assert!(
            output.contains(session_manager::attention::frame(
                0,
                !bar.clients[&1].mode.capabilities.arrow_fonts
            )),
            "raw ANSI sidebar must display the working glyph, not protocol byte numbers: {output}"
        );
        let builds = bar.row_builds.get();
        let queries = bar.focus_queries.get();
        bar.intents.clear();
        let mut requests = bar.take_animation_timer_requests();
        assert_eq!(
            requests.len(),
            1,
            "visible work needs exactly one animation timer"
        );
        let mut frames = BTreeSet::new();
        for now in [100, 200, 300] {
            assert!(
                output.contains("shell"),
                "a timer frame must replay the complete sidebar"
            );
            frames.insert(output.clone());
            let ticket = requests.pop().unwrap().ticket;
            assert_eq!(
                bar.animation_tick(ticket, now),
                RenderResponse::Slots(vec![1])
            );
            bar.render(24, 22, 1, 1);
            output = crate::output::take_captured();
            requests = bar.take_animation_timer_requests();
            assert_eq!(requests.len(), 1);
            assert_eq!(
                bar.row_builds.get(),
                builds,
                "animation must reuse the tree cache"
            );
            assert_eq!(
                bar.focus_queries.get(),
                queries,
                "animation must not query focus"
            );
            assert!(
                bar.intents.is_empty(),
                "animation must not request previews or host actions"
            );
            assert!(
                bar.take_timer_requests().is_empty(),
                "animation must not create inventory timers"
            );
        }
        assert_eq!(
            frames.len(),
            3,
            "unchanging status must still produce different visible frames"
        );
    }
    #[test]
    fn animation_replays_idle_sibling_clients_without_formatting() {
        let mut bar = working_bar();
        for id in 8..40 {
            bar.browser.sessions[0]
                .panes
                .panes
                .get_mut(&0)
                .unwrap()
                .push(PaneInfo {
                    id,
                    title: format!("idle-{id}"),
                    ..Default::default()
                });
        }
        bar.render(24, 22, 1, 1);
        bar.render(12, 22, 1, 2);
        press(&mut bar, 2, "End");
        bar.render(12, 22, 1, 2);
        assert!(bar.animation_views.contains(&(1, 1)));
        assert!(!bar.animation_views.contains(&(1, 2)));
        let paints = bar.full_paints;
        let timer = bar.take_animation_timer_requests().pop().unwrap();
        bar.animation_tick(timer.ticket, 100);
        bar.render(24, 22, 1, 1);
        bar.render(12, 22, 1, 2);
        assert_eq!(
            bar.full_paints, paints,
            "slot-wide animation must replay idle sibling frames too"
        );
    }
    #[test]
    fn visibility_for_other_bar_roles_keeps_sidebar_state_and_cache() {
        let mut bar = working_bar();
        bar.render(24, 22, 1, 1);
        let response = bar.update(
            &Event::Visible(false),
            EventContext {
                slot_id: Some(99),
                client_id: Some(1),
            },
        );
        assert_eq!(response, RenderResponse::Nothing);
        assert!(
            bar.invisible_views.is_empty(),
            "sibling bar slots must not accumulate visibility state"
        );
        assert!(
            bar.animation_frames.contains_key(&(1, 1)),
            "sibling visibility must preserve cached sidebar frames"
        );
    }
    #[test]
    fn animation_stops_while_hidden_and_late_tickets_cannot_restart_removed_views() {
        let mut bar = working_bar();
        bar.render(24, 22, 1, 1);
        let first = bar
            .take_animation_timer_requests()
            .pop()
            .expect("working view arms animation");
        bar.update(
            &Event::Visible(false),
            EventContext {
                slot_id: Some(1),
                client_id: Some(1),
            },
        );
        assert_eq!(
            bar.animation_tick(first.ticket, 100),
            RenderResponse::Nothing
        );
        assert!(bar.take_animation_timer_requests().is_empty());
        bar.update(
            &Event::Visible(true),
            EventContext {
                slot_id: Some(1),
                client_id: Some(1),
            },
        );
        bar.render(24, 22, 1, 1);
        let second = bar
            .take_animation_timer_requests()
            .pop()
            .expect("visible already-working view restarts");
        assert_ne!(first.ticket, second.ticket);
        bar.slot_removed(1);
        assert_eq!(
            bar.animation_tick(second.ticket, 200),
            RenderResponse::Nothing
        );
        assert!(bar.take_animation_timer_requests().is_empty());
        bar.reset();
        bar.slots.insert(1, SlotConfig::new(&BTreeMap::new()));
        bar.client_connected(1);
        assert_eq!(
            bar.animation_tick(first.ticket, 300),
            RenderResponse::Nothing
        );
    }
    #[test]
    fn animation_preserves_full_compact_labels_and_changes_their_style() {
        for (name, cols) in [("z", 3), ("z", 4), ("界", 3), ("界", 4)] {
            let mut bar = ready();
            bar.clients.get_mut(&1).unwrap().mode.session_name = None;
            bar.browser.sessions = (1..=10)
                .map(|i| SessionInfo {
                    name: if i == 10 {
                        name.into()
                    } else {
                        format!("a{i:02}")
                    },
                    tabs: vec![TabInfo {
                        tab_id: 42,
                        name: "work".into(),
                        ..Default::default()
                    }],
                    panes: PaneManifest {
                        panes: [(
                            0,
                            vec![PaneInfo {
                                id: 7,
                                title: "agent".into(),
                                attention: PaneAttention {
                                    status: if i == 10 {
                                        AttentionStatus::Working
                                    } else {
                                        AttentionStatus::Idle
                                    },
                                    ..Default::default()
                                },
                                ..Default::default()
                            }],
                        )]
                        .into_iter()
                        .collect(),
                    },
                    ..Default::default()
                })
                .collect();
            crate::output::take_captured();
            bar.render(48, cols, 1, 1);
            let before = crate::output::take_captured();
            let ticket = bar
                .take_animation_timer_requests()
                .pop()
                .expect("compact work must animate even with no free glyph cell")
                .ticket;
            bar.animation_tick(ticket, 100);
            bar.render(48, cols, 1, 1);
            let after = crate::output::take_captured();
            let label = compact_label(name, 10);
            let capture = |raw: &str| {
                let grid = zellij_server::styled_snapshot::plugin_grid(
                    raw,
                    48,
                    cols,
                    Style::default(),
                    false,
                );
                let lines = grid.as_character_lines();
                let styled = zellij_server::styled_snapshot::styled_cells(&lines);
                let row = styled
                    .iter()
                    .find(|row| {
                        row.iter()
                            .map(|cell| cell.text.as_str())
                            .collect::<String>()
                            .starts_with(&label)
                    })
                    .expect("compact identity label remains intact");
                (
                    row.iter()
                        .map(|cell| cell.text.as_str())
                        .collect::<String>(),
                    row.iter()
                        .map(|cell| cell.style.clone())
                        .collect::<Vec<_>>(),
                )
            };
            let a = capture(&before);
            let b = capture(&after);
            assert_eq!(a.0, b.0, "animation cannot replace compact identity text");
            assert_ne!(
                a.1, b.1,
                "a full compact label must visibly animate its style"
            );
        }
    }
    #[test]
    fn animation_is_idle_for_muted_disabled_and_finished_work() {
        for status in [
            AttentionStatus::Idle,
            AttentionStatus::Done,
            AttentionStatus::NeedsYou,
            AttentionStatus::Failed,
        ] {
            let mut bar = working_bar();
            bar.browser.sessions[0].panes.panes.get_mut(&0).unwrap()[0]
                .attention
                .status = status;
            bar.render(24, 22, 1, 1);
            assert!(
                bar.take_animation_timer_requests().is_empty(),
                "{status:?} must not run the working timer"
            );
        }
        let mut muted = working_bar();
        muted.browser.sessions[0].panes.panes.get_mut(&0).unwrap()[0]
            .attention
            .muted = Some(MuteScope::Pane);
        muted.render(24, 22, 1, 1);
        assert!(muted.take_animation_timer_requests().is_empty());
        let mut disabled = working_bar();
        disabled.update(
            &Event::GlobalAttentionUpdate(GlobalAttention {
                attention_disabled: true,
                ..Default::default()
            }),
            EventContext {
                slot_id: None,
                client_id: None,
            },
        );
        disabled.render(24, 22, 1, 1);
        assert!(disabled.take_animation_timer_requests().is_empty());
        let mut stopped = working_bar();
        stopped.render(24, 22, 1, 1);
        let ticket = stopped
            .take_animation_timer_requests()
            .pop()
            .unwrap()
            .ticket;
        let mut sessions = stopped.browser.sessions.clone();
        sessions[0].panes.panes.get_mut(&0).unwrap()[0]
            .attention
            .status = AttentionStatus::Done;
        stopped.update(
            &Event::SessionUpdate(sessions, vec![]),
            EventContext {
                slot_id: None,
                client_id: None,
            },
        );
        stopped.render(24, 22, 1, 1);
        assert_eq!(stopped.animation_tick(ticket, 100), RenderResponse::Nothing);
        assert!(stopped.take_animation_timer_requests().is_empty());
    }
    #[test]
    fn animation_shares_one_timer_across_slots_and_clients_and_survives_role_replacement() {
        let mut bar = working_bar();
        bar.slots.insert(2, SlotConfig::new(&BTreeMap::new()));
        bar.client_connected(2);
        for (slot, client) in [(1, 1), (2, 1), (2, 2)] {
            bar.render(24, 22, slot, client);
        }
        let requests = bar.take_animation_timer_requests();
        assert_eq!(requests.len(), 1);
        bar.slot_removed(1);
        bar.client_disconnected(1);
        assert_eq!(
            bar.animation_tick(requests[0].ticket, 100),
            RenderResponse::Slots(vec![2])
        );
        let old = bar.take_animation_timer_requests().pop().unwrap();
        bar.slot_removed(2);
        bar.reset();
        let mut replacement = working_bar();
        replacement.animation_gate = std::mem::take(&mut bar.animation_gate);
        replacement.render(24, 22, 1, 1);
        let new = replacement.take_animation_timer_requests().pop().unwrap();
        assert_ne!(old.ticket, new.ticket);
        assert_eq!(
            replacement.animation_tick(old.ticket, 200),
            RenderResponse::Nothing
        );
        assert_eq!(
            replacement.animation_tick(new.ticket, 200),
            RenderResponse::Slots(vec![1])
        );
    }
    #[test]
    fn animation_timer_routing_does_not_poll_inventory_or_rebuild_rows() {
        let _host = crate::test_host::bind();
        let mut state = crate::State::default();
        state.slot_added(Slot {
            id: 1,
            kind: SlotKind::Pane,
            configuration: [("role".into(), "sidebar".into())].into(),
        });
        state.sidebar = working_bar();
        state.sidebar.take_timer_requests();
        state.render(24, 22, 1, 1);
        let builds = state.sidebar.row_builds.get();
        let queries = state.sidebar.focus_queries.get();
        state.sidebar.intents.clear();
        assert_eq!(
            state.dispatch_timer(
                &Event::Timer(0.1),
                EventContext {
                    slot_id: None,
                    client_id: None
                }
            ),
            RenderResponse::Slots(vec![1])
        );
        state.render(24, 22, 1, 1);
        assert_eq!(state.sidebar.row_builds.get(), builds);
        assert_eq!(state.sidebar.focus_queries.get(), queries);
        assert!(state.sidebar.intents.is_empty());
        assert!(state.sidebar.take_timer_requests().is_empty());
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
        let _host = crate::test_host::bind();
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
        let _host = crate::test_host::bind();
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
        let mut tab = bar.browser.sessions[0].tabs[0].clone();
        tab.active = false;
        tab.position = 1;
        tab.tab_id = 99;
        tab.name = "background".into();
        bar.browser.sessions[0].tabs.push(tab);
        let mut pane = bar.browser.sessions[0].panes.panes[&0][0].clone();
        pane.id = 8;
        bar.browser.sessions[0].panes.panes.insert(1, vec![pane]);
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
        let _host = crate::test_host::bind();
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
        let mut sessions = bar.browser.sessions.clone();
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
        let _host = crate::test_host::bind();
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
            bar.browser.sessions[0]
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
        let mut peer = bar.browser.sessions[0].clone();
        peer.name = "beta".into();
        peer.is_current_session = false;
        bar.browser.sessions.push(peer);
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
        bar.browser.sessions[0].panes.panes.get_mut(&0).unwrap()[0]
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
        let mut tab = bar.browser.sessions[0].tabs[0].clone();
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
        let _host = crate::test_host::bind();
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
        let mut manifest = bar.browser.sessions[0].panes.clone();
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
        let mut peer = bar.browser.sessions[0].clone();
        peer.name = "beta".into();
        peer.tabs[0].position = 3;
        bar.browser.sessions.push(peer);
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
    fn sidebar_persisted_peer_inventory_excludes_internal_plugins_but_keeps_content_plugins() {
        let mut bar = ready();
        let mut peer = bar.browser.sessions[0].clone();
        peer.name = "beta".into();
        peer.is_current_session = false;
        for (index, url) in [
            "zellij:bars",
            "zellij:tab-bar",
            "zellij:status-bar",
            "zellij:compact-bar",
            "sidebar",
        ]
        .iter()
        .enumerate()
        {
            let id = 10 + index as u32;
            peer.panes.panes.get_mut(&0).unwrap().push(PaneInfo {
                id,
                is_plugin: true,
                is_suppressed: index == 0,
                plugin_url: Some((*url).into()),
                title: format!("(.) - {url}"),
                ..Default::default()
            });
            peer.plugins.insert(
                id,
                PluginInfo {
                    location: (*url).into(),
                    configuration: [("role".into(), "link".into())].into_iter().collect(),
                },
            );
        }
        peer.panes.panes.get_mut(&0).unwrap().push(PaneInfo {
            id: 20,
            is_plugin: true,
            plugin_url: Some("zellij:strider".into()),
            title: "files".into(),
            ..Default::default()
        });
        // Peer snapshots preserve pane URLs but omit the plugin configuration map.
        let peer = SessionInfo::from_string(&peer.to_string(), "alpha").unwrap();
        assert!(peer.plugins.is_empty());
        bar.browser.sessions.push(peer);
        let rows = bar.rows(1, false);
        assert!(rows.iter().any(|row| row.text.contains("files")));
        assert!(rows.iter().any(|row| row.text.contains("shell")));
        assert!(
            !rows.iter().any(|row| row.text.contains("(.) -")),
            "persisted peer UI panes must not become selectable sidebar entries"
        );
        bar.clients.get_mut(&1).unwrap().cursor =
            Some(Node::Pane("beta".into(), 42, PaneId::Plugin(20)));
        press(&mut bar, 1, "Enter");
        assert_eq!(
            bar.intents.last(),
            Some(&Intent::Switch("beta".into(), 0, Some(PaneId::Plugin(20))))
        );
    }
    #[test]
    fn sidebar_application_plugin_ids_are_scoped_to_their_session() {
        let mut bar = ready();
        let mut peer = bar.browser.sessions[0].clone();
        peer.name = "beta".into();
        peer.panes.panes.get_mut(&0).unwrap().push(PaneInfo {
            id: 1,
            is_plugin: true,
            title: "file picker".into(),
            ..Default::default()
        });
        bar.browser.sessions.push(peer);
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
        bar.browser.sessions[0].panes.panes.clear();
        bar.reconcile(1, false);
        assert_eq!(bar.clients[&1].cursor, Some(Node::Tab("alpha".into(), 42)));
        press(&mut bar, 1, "Enter");
        assert!(!bar
            .intents
            .iter()
            .any(|intent| matches!(intent, Intent::Focus(PaneId::Terminal(7)))));
        bar.browser.sessions.clear();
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
        bar.browser.sessions[0].tabs[0].active = false;
        bar.browser.sessions[0].tabs.push(TabInfo {
            name: "logs".into(),
            tab_id: 99,
            position: 1,
            active: true,
            ..Default::default()
        });
        let mut panes = bar.browser.sessions[0].panes.clone();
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
        bar.browser.sessions[0].connected_clients = 2;
        bar.browser.sessions[0]
            .pane_history
            .insert(1, vec![PaneId::Terminal(7), PaneId::Plugin(1)]);
        bar.browser.sessions[0]
            .pane_history
            .insert(2, vec![PaneId::Terminal(8), PaneId::Plugin(1)]);
        let mut panes = bar.browser.sessions[0].panes.clone();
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
        let mut session = example().browser.sessions.remove(0);
        session.panes = PaneManifest::default();
        bar.browser.sessions = vec![session];
        bar.update(
            &Event::PaneUpdate(example().browser.sessions[0].panes.clone()),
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
        bar.browser.sessions[0]
            .pane_history
            .insert(1, vec![PaneId::Terminal(7), PaneId::Plugin(1)]);
        bar.clients.get_mut(&1).unwrap().mode.session_name = None;
        bar.apply_session_snapshot(vec![]);
        assert!(bar
            .browser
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
        let mut peer = bar.browser.sessions[0].clone();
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
        bar.browser.sessions.push(peer);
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
                bar.browser.sessions.push(SessionInfo {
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
