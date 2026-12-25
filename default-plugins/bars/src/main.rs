mod bar_prefix;
mod click_actions;
mod compact_bar;
mod contextual_help;
mod double_click;
mod keybinds;
mod link;
mod mode_hints;
mod output;
mod painting;
mod session_indicator;
mod sidebar;
mod status_bar;
mod tab_bar;
mod tab_drag;
mod tab_marker;
mod tab_ribbon;
mod timers;

#[cfg(test)]
mod render_tests;

use std::collections::BTreeMap;
use zellij_tile::prelude::*;

use compact_bar::CompactBar;
use contextual_help::ContextualHelp;
use keybinds::{take_keybinds, KeybindStore};
use link::Link;
use mode_hints::ModeHints;
use status_bar::StatusBar;
use tab_bar::TabBar;
use timers::{TimerOwner, Timers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    TabBar,
    Sidebar,
    StatusBar,
    CompactBar,
    Link,
    ModeHints,
    ContextualHelp,
}

impl Role {
    fn from_configuration(configuration: &BTreeMap<String, String>) -> Role {
        match configuration.get("role").map(|r| r.as_str()) {
            Some("sidebar") => Role::Sidebar,
            Some("status-bar") => Role::StatusBar,
            Some("compact-bar") => Role::CompactBar,
            Some("link") => Role::Link,
            Some("mode-hints") => Role::ModeHints,
            Some("contextual-help") => Role::ContextualHelp,
            _ => Role::TabBar,
        }
    }
}

pub fn displayed_session_name(mode_info: &ModeInfo) -> Option<String> {
    if mode_info.mode == InputMode::RenameSession {
        return match mode_info.session_name.as_deref() {
            Some(name) if !name.is_empty() => Some(name.to_owned()),
            _ => Some("Enter name...".to_owned()),
        };
    }
    mode_info.session_name.clone()
}

pub fn session_name_hidden(mode_info: &ModeInfo) -> bool {
    mode_info.style.hide_session_name && mode_info.mode != InputMode::RenameSession
}

#[derive(Debug, Clone, Default)]
pub struct ClientSeed {
    pub mode_info: ModeInfo,
    pub tabs: Vec<TabInfo>,
}

impl ClientSeed {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::ModeUpdate(mode_info) => {
                self.mode_info = mode_info.clone();
            },
            Event::TabUpdate(tabs) if tabs.iter().any(|t| t.active) => {
                self.tabs = tabs.clone();
            },
            _ => {},
        }
    }
}

#[derive(Default)]
struct State {
    slots: BTreeMap<SlotId, Role>,
    pending: BTreeMap<ClientId, ClientSeed>,
    tab_bar: TabBar,
    sidebar: sidebar::Sidebar,
    status_bar: StatusBar,
    compact_bar: CompactBar,
    link: Link,
    mode_hints: ModeHints,
    contextual_help: ContextualHelp,
    keybinds: KeybindStore,
    timers: Timers,
}

register_shared_plugin!(State);

impl State {
    fn refresh_sidebar_focus(&mut self, client: ClientId) {
        if let Some(focused) = self.sidebar.focused_for_client(client) {
            self.compact_bar
                .set_sidebar_focused(client, focused, &mut self.keybinds);
            self.contextual_help
                .set_sidebar_focused(client, focused, timers::now_ms());
        }
    }
    fn role_has_slots(&self, role: Role) -> bool {
        match role {
            Role::Sidebar => self.sidebar.has_slots(),
            Role::TabBar => self.tab_bar.has_slots(),
            Role::StatusBar => self.status_bar.has_slots(),
            Role::CompactBar => self.compact_bar.has_slots(),
            Role::Link => self.link.has_slots(),
            Role::ModeHints => self.mode_hints.has_slots(),
            Role::ContextualHelp => self.contextual_help.has_slots(),
        }
    }

    fn any_bar_has_slots(&self) -> bool {
        self.tab_bar.has_slots()
            || self.status_bar.has_slots()
            || self.compact_bar.has_slots()
            || self.sidebar.has_slots()
    }

    fn snapshot_for(&self, role: Role) -> BTreeMap<ClientId, ClientSeed> {
        if role != Role::TabBar && self.tab_bar.has_slots() {
            self.tab_bar.snapshot()
        } else if role != Role::StatusBar && self.status_bar.has_slots() {
            self.status_bar.snapshot()
        } else if role != Role::CompactBar && self.compact_bar.has_slots() {
            self.compact_bar.snapshot()
        } else if role != Role::Sidebar && self.sidebar.has_slots() {
            self.sidebar.snapshot()
        } else {
            self.pending.clone()
        }
    }

    fn store_keybinds(&mut self, event: &mut Event, client_id: Option<ClientId>) {
        let Some(keybinds) = take_keybinds(event) else {
            return;
        };
        match client_id {
            Some(client_id) => self.keybinds.set(client_id, keybinds),
            None => {
                let mut client_ids: Vec<ClientId> = self.keybinds.client_ids().collect();
                client_ids.extend(self.pending.keys().copied());
                client_ids.extend(self.tab_bar.client_ids());
                client_ids.extend(self.sidebar.client_ids());
                client_ids.extend(self.status_bar.client_ids());
                client_ids.extend(self.compact_bar.client_ids());
                client_ids.sort_unstable();
                client_ids.dedup();
                for client_id in client_ids {
                    self.keybinds.set(client_id, keybinds.clone());
                }
            },
        }
    }

    fn start_sidebar_animation_timers(&mut self) {
        for request in self.sidebar.take_animation_timer_requests() {
            self.timers.start(
                TimerOwner::SidebarAnimation(request.ticket),
                request.seconds,
            );
        }
    }
    fn start_requested_timers(&mut self) {
        // These are queued and flushed within the initiating client's event.
        for (_, seconds) in self.sidebar.take_management_timers() {
            set_timeout_for_client(seconds);
        }
        self.start_sidebar_animation_timers();
        for seconds in self.sidebar.take_frame_timer_requests() {
            self.timers.start(TimerOwner::SidebarFrame, seconds);
        }
        for seconds in self.sidebar.take_timer_requests() {
            self.timers.start(TimerOwner::Sidebar, seconds);
        }
        for seconds in self.tab_bar.take_timer_requests() {
            self.timers.start(TimerOwner::TabBar, seconds);
        }
        for seconds in self.status_bar.take_timer_requests() {
            self.timers.start(TimerOwner::StatusBar, seconds);
        }
        for seconds in self.contextual_help.take_timers() {
            set_timeout_for_client(seconds);
        }
    }

    fn dispatch_timer(&mut self, event: &Event, context: EventContext) -> RenderResponse {
        match self.timers.fired() {
            Some(TimerOwner::Sidebar) => self.sidebar.update(event, context),
            Some(TimerOwner::SidebarFrame) => self.sidebar.flush_pending_frame(),
            Some(TimerOwner::SidebarAnimation(ticket)) => {
                self.sidebar.animation_tick(ticket, timers::now_ms())
            },
            Some(TimerOwner::TabBar) => {
                let render = self.tab_bar.update(event, context);
                if self.tab_bar.has_slots() {
                    render
                } else {
                    RenderResponse::Nothing
                }
            },
            Some(TimerOwner::StatusBar) if self.status_bar.has_slots() => {
                self.status_bar.update(event, context)
            },
            _ => RenderResponse::Nothing,
        }
    }

    fn update_bars(&mut self, event: &Event, context: EventContext) -> RenderResponse {
        match event {
            Event::Timer(_) => self.dispatch_timer(event, context),
            Event::Mouse(_) | Event::Key(_) => {
                let role = context
                    .slot_id
                    .and_then(|slot_id| self.slots.get(&slot_id).copied());
                match role {
                    Some(Role::Sidebar) => self.sidebar.update(event, context),
                    Some(Role::TabBar) => self.tab_bar.update(event, context),
                    Some(Role::StatusBar) => self.status_bar.update(event, context),
                    Some(Role::CompactBar) => {
                        self.compact_bar.update(event, context, &mut self.keybinds)
                    },
                    _ => RenderResponse::Nothing,
                }
            },
            _ => {
                let mut render = RenderResponse::Nothing;
                if !self.any_bar_has_slots() {
                    if let Some(client_id) = context.client_id {
                        if matches!(
                            event,
                            Event::ModeUpdate(_) | Event::TabUpdate(_) | Event::InitialKeybinds(_)
                        ) {
                            self.pending.entry(client_id).or_default().apply(event);
                        }
                    }
                }
                if self.sidebar.has_slots() {
                    render = render.merge(self.sidebar.update(event, context));
                }
                if self.tab_bar.has_slots() {
                    render = render.merge(self.tab_bar.update(event, context));
                }
                if self.status_bar.has_slots() {
                    render = render.merge(self.status_bar.update(event, context));
                }
                if self.compact_bar.has_slots() {
                    render =
                        render.merge(self.compact_bar.update(event, context, &mut self.keybinds));
                }
                if self.link.has_slots() {
                    self.link.update(event);
                }
                render = render.merge(self.mode_hints.update(event, context));
                render
            },
        }
    }

    fn snapshot_of(&self, role: Role) -> BTreeMap<ClientId, ClientSeed> {
        match role {
            Role::Sidebar => self.sidebar.snapshot(),
            Role::TabBar => self.tab_bar.snapshot(),
            Role::StatusBar => self.status_bar.snapshot(),
            Role::CompactBar => self.compact_bar.snapshot(),
            Role::Link | Role::ModeHints | Role::ContextualHelp => BTreeMap::new(),
        }
    }
}

impl ZellijSharedPlugin for State {
    fn slot_added(&mut self, slot: Slot) {
        let role = Role::from_configuration(&slot.configuration);
        if slot.kind == SlotKind::Pane
            && !matches!(role, Role::Sidebar | Role::ModeHints | Role::ContextualHelp)
        {
            set_selectable(false);
        }
        if !matches!(role, Role::Link | Role::ModeHints | Role::ContextualHelp)
            && !self.role_has_slots(role)
        {
            let seeds = self.snapshot_for(role);
            match role {
                Role::Sidebar => self.sidebar.seed(&seeds),
                Role::TabBar => self.tab_bar.seed(&seeds),
                Role::StatusBar => self.status_bar.seed(&seeds),
                Role::CompactBar => self.compact_bar.seed(&seeds),
                Role::Link | Role::ModeHints | Role::ContextualHelp => {},
            }
        }
        self.slots.insert(slot.id, role);
        self.contextual_help.slot_added(&slot);
        if role == Role::Sidebar {
            subscribe(&[EventType::ResolvedKeybinds, EventType::ClientTimer]);
        }
        if role == Role::CompactBar {
            subscribe(&[EventType::PluginConfigurationChanged]);
            if slot
                .configuration
                .get("contextual_help")
                .map(String::as_str)
                == Some("true")
            {
                subscribe(&[EventType::ResolvedKeybinds, EventType::ClientTimer]);
            }
        }
        if role == Role::ModeHints {
            subscribe(&[EventType::HintText]);
        }
        if role == Role::ContextualHelp {
            subscribe(&[
                EventType::ModeUpdate,
                EventType::TabUpdate,
                EventType::PaneUpdate,
                EventType::ResolvedKeybinds,
                EventType::Mouse,
                EventType::ActionComplete,
                EventType::ClientTimer,
            ]);
        }
        match role {
            Role::Sidebar => self.sidebar.slot_added(&slot),
            Role::TabBar => self.tab_bar.slot_added(&slot),
            Role::StatusBar => self.status_bar.slot_added(&slot),
            Role::CompactBar => self.compact_bar.slot_added(&slot),
            Role::Link => self.link.slot_added(&slot),
            Role::ModeHints => self.mode_hints.slot_added(&slot),
            Role::ContextualHelp => {},
        }
        if self.any_bar_has_slots() {
            self.pending.clear();
        }
        self.contextual_help.flush();
    }

    fn slot_removed(&mut self, slot_id: SlotId) {
        let Some(role) = self.slots.remove(&slot_id) else {
            return;
        };
        self.contextual_help.slot_removed(slot_id);
        match role {
            Role::Sidebar => self.sidebar.slot_removed(slot_id),
            Role::TabBar => self.tab_bar.slot_removed(slot_id),
            Role::StatusBar => self.status_bar.slot_removed(slot_id),
            Role::CompactBar => self.compact_bar.slot_removed(slot_id),
            Role::Link => self.link.slot_removed(slot_id),
            Role::ModeHints => self.mode_hints.slot_removed(slot_id),
            Role::ContextualHelp => {},
        }
        if !matches!(role, Role::Link | Role::ModeHints | Role::ContextualHelp)
            && !self.role_has_slots(role)
        {
            if !self.any_bar_has_slots() {
                self.pending = self.snapshot_of(role);
            }
            match role {
                Role::Sidebar => self.sidebar.reset(),
                Role::TabBar => self.tab_bar.reset(),
                Role::StatusBar => self.status_bar.reset(),
                Role::CompactBar => self.compact_bar.reset(),
                Role::Link | Role::ModeHints | Role::ContextualHelp => {},
            }
        }
        self.contextual_help.flush();
    }

    fn client_connected(&mut self, client_id: ClientId) {
        if self.sidebar.has_slots() {
            self.sidebar.client_connected(client_id);
        }
        if self.tab_bar.has_slots() {
            self.tab_bar.client_connected(client_id);
        }
        if self.status_bar.has_slots() {
            self.status_bar.client_connected(client_id);
        }
        if self.compact_bar.has_slots() {
            self.compact_bar.client_connected(client_id);
        }
    }

    fn client_disconnected(&mut self, client_id: ClientId) {
        self.pending.remove(&client_id);
        self.keybinds.remove(client_id);
        self.sidebar.client_disconnected(client_id);
        self.tab_bar.client_disconnected(client_id);
        self.status_bar.client_disconnected(client_id);
        self.compact_bar.client_disconnected(client_id);
        self.mode_hints.client_disconnected(client_id);
        self.contextual_help.client_disconnected(client_id);
        self.contextual_help.flush();
    }

    fn update(&mut self, mut event: Event, context: EventContext) -> RenderResponse {
        self.sidebar.invalidate_focus(&event);
        if let (Event::TabUpdate(tabs), Some(client)) = (&event, context.client_id) {
            self.sidebar.prime_tab_focus(client, tabs);
        }
        if let Event::PluginConfigurationChanged(config) = &event {
            if let Some(slot) = context.slot_id {
                let enabled = config.get("contextual_help").map(String::as_str) == Some("true");
                self.compact_bar.set_contextual_help(slot, enabled);
                if enabled {
                    subscribe(&[EventType::ResolvedKeybinds, EventType::ClientTimer]);
                }
            }
        }
        if matches!(
            event,
            Event::ModeUpdate(_) | Event::TabUpdate(_) | Event::PaneUpdate(_) | Event::Visible(_)
        ) {
            if let Some(client) = context.client_id {
                self.refresh_sidebar_focus(client);
            }
        }
        self.store_keybinds(&mut event, context.client_id);
        let contextual = self
            .contextual_help
            .update(&event, context, timers::now_ms());
        if !context
            .client_id
            .map(|client| self.contextual_help.enabled(client))
            .unwrap_or(false)
        {
            self.compact_bar.ensure_toggle_keybinds(context.client_id);
        }
        let mut render = self.update_bars(&event, context).merge(contextual);
        if matches!(
            event,
            Event::Key(_)
                | Event::Mouse(_)
                | Event::ActionComplete(_, _, _)
                | Event::ClientTimer(_)
                | Event::ModeUpdate(_)
                | Event::TabUpdate(_)
                | Event::PaneUpdate(_)
                | Event::SessionUpdate(_, _)
                | Event::SessionPreview(_)
                | Event::SessionSuggestions(_)
        ) {
            let clients = context
                .client_id
                .map(|client| vec![client])
                .unwrap_or_else(|| self.sidebar.client_ids());
            for client in clients {
                if self
                    .contextual_help
                    .set_sidebar_actions(client, self.sidebar.shortcut_availability(client))
                {
                    render = render.merge(RenderResponse::Client(client));
                }
            }
        }
        self.start_requested_timers();
        self.contextual_help.flush();
        render
    }

    fn pipe(&mut self, pipe_message: PipeMessage, context: EventContext) -> RenderResponse {
        if let Some(client) = context.client_id {
            self.refresh_sidebar_focus(client);
            if (pipe_message.name.contains("tooltip")
                || pipe_message.name == "contextual_help_toggle")
                && self.sidebar.focused_for_client(client) == Some(true)
            {
                self.sidebar.refresh_management_snapshot(client);
            }
            self.contextual_help
                .set_sidebar_actions(client, self.sidebar.shortcut_availability(client));
        }
        let sidebar_render = self.sidebar.pipe(&pipe_message);
        if pipe_message.name == sidebar::TOGGLE_PIPE {
            return sidebar_render;
        }
        if self
            .contextual_help
            .pipe(&pipe_message, context, timers::now_ms())
        {
            self.start_requested_timers();
            self.contextual_help.flush();
            return context
                .client_id
                .map(RenderResponse::Client)
                .unwrap_or_default();
        }
        if !context
            .client_id
            .map(|client| self.contextual_help.enabled(client))
            .unwrap_or(false)
        {
            self.compact_bar.ensure_toggle_keybinds(context.client_id);
        }
        if pipe_message.name == session_indicator::PANEL_SIZE_PIPE {
            let mut render = RenderResponse::Nothing;
            if self.tab_bar.has_slots() {
                render = render.merge(self.tab_bar.pipe(&pipe_message));
            }
            if self.compact_bar.has_slots() {
                render = render.merge(self.compact_bar.session_indicator_pipe(&pipe_message));
            }
            return render.merge(sidebar_render);
        }
        if self.compact_bar.has_slots() {
            self.compact_bar
                .pipe(pipe_message, context, &mut self.keybinds)
        } else {
            RenderResponse::Nothing
        }
    }

    fn render(&mut self, rows: usize, cols: usize, slot_id: SlotId, client_id: ClientId) {
        self.refresh_sidebar_focus(client_id);
        self.contextual_help.flush();
        match self.slots.get(&slot_id) {
            Some(Role::Sidebar) => {
                let output = self.sidebar.render_output(rows, cols, slot_id, client_id);
                self.start_sidebar_animation_timers();
                crate::output::emit(&output);
            },
            Some(Role::TabBar) => {
                self.tab_bar
                    .render(rows, cols, slot_id, client_id, &mut self.keybinds)
            },
            Some(Role::StatusBar) => {
                self.status_bar
                    .render(rows, cols, slot_id, client_id, &mut self.keybinds)
            },
            Some(Role::CompactBar) => {
                self.compact_bar
                    .render(rows, cols, slot_id, client_id, &mut self.keybinds)
            },
            Some(Role::ModeHints) => {
                self.mode_hints
                    .render(rows, cols, slot_id, client_id, &mut self.keybinds)
            },
            Some(Role::ContextualHelp) => {
                self.contextual_help.render(rows, cols, slot_id, client_id)
            },
            _ => {},
        }
    }
}

#[cfg(test)]
#[path = "../../native_test_host.rs"]
mod test_host;
