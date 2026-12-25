use crate::plugins::api_trace::Reader as TraceReader;
use crate::plugins::plugin_worker::MessageToWorker;
use crate::plugins::PluginId;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use crate::{thread_bus::ThreadSenders, ClientId, SharedKeybinds};

use tokio::sync::mpsc::UnboundedSender;
use zellij_utils::{
    data::InputMode,
    data::{Event, EventType, RenderResponse, SlotKind},
    input::command::TerminalAction,
    input::layout::{PluginUserConfiguration, RunPlugin, RunPluginLocation},
    input::plugins::PluginConfig,
};
use zellij_utils::{data::PermissionType, errors::prelude::*};

// the idea here is to provide atomicity when adding/removing plugins from the map (eg. when a new
// client connects) but to also allow updates/renders not to block each other
// so when adding/removing from the map - everything is halted, that's life
// but when cloning the internal RunningPlugin and Subscriptions atomics, we can call methods on
// them without blocking other instances
/// Identity of one native instance and its asynchronous replies.
#[derive(Clone, Debug)]
pub struct ComponentLifetime(Arc<AtomicBool>);
impl PartialEq for ComponentLifetime {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ComponentLifetime {}
impl std::hash::Hash for ComponentLifetime {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&Arc::as_ptr(&self.0), state);
    }
}
impl Default for ComponentLifetime {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
}
impl ComponentLifetime {
    pub fn is_active(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn invalidate(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
    pub fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
pub type PluginKey = (PluginId, ClientId);
pub type PluginAssets = (
    Arc<Mutex<RunningPlugin>>,
    Arc<Mutex<Subscriptions>>,
    HashMap<String, UnboundedSender<MessageToWorker>>,
);
pub type RemovedPluginAssets = HashMap<PluginKey, PluginAssets>;

#[derive(Clone, Debug)]
pub struct PluginMetadata {
    pub plugin_config: PluginConfig,
    pub tab_index: Option<usize>,
    pub rows: usize,
    pub columns: usize,
    pub cwd: PathBuf,
    pub is_background: bool,
}

#[derive(Default)]
pub struct PluginMap {
    plugin_assets: HashMap<PluginKey, PluginAssets>,
    plugin_metadata: HashMap<PluginId, PluginMetadata>,
    shared_assets: HashMap<PluginId, PluginAssets>,
    shared_blocking_calls: HashMap<PluginId, Arc<AtomicBool>>,
    lifetimes: HashMap<PluginKey, ComponentLifetime>,
    shared_lifetimes: HashMap<PluginId, ComponentLifetime>,
}

impl PluginMap {
    pub fn invalidate_plugin(&self, plugin_id: PluginId) {
        for ((id, _), lifetime) in &self.lifetimes {
            if *id == plugin_id {
                lifetime.invalidate();
            }
        }
        if let Some(lifetime) = self.shared_lifetimes.get(&plugin_id) {
            lifetime.invalidate();
        }
    }
    pub fn shared_lifetime(&self, plugin_id: PluginId) -> Option<ComponentLifetime> {
        self.shared_lifetimes.get(&plugin_id).cloned()
    }
    pub fn remove_plugins(&mut self, pid: PluginId) -> RemovedPluginAssets {
        self.plugin_metadata.remove(&pid);
        let mut removed = HashMap::new();
        let ids_in_plugin_map: Vec<PluginKey> = self.plugin_assets.keys().copied().collect();
        for (plugin_id, client_id) in ids_in_plugin_map {
            if pid == plugin_id {
                if let Some(lifetime) = self.lifetimes.remove(&(plugin_id, client_id)) {
                    lifetime.invalidate();
                }
                if let Some(plugin_asset) = self.plugin_assets.remove(&(plugin_id, client_id)) {
                    removed.insert((plugin_id, client_id), plugin_asset);
                }
            }
        }
        removed
    }
    pub fn remove_plugin_clients(&mut self, client_id: ClientId) -> RemovedPluginAssets {
        let mut removed = HashMap::new();
        let ids_in_plugin_map: Vec<PluginKey> = self.plugin_assets.keys().copied().collect();
        for key in ids_in_plugin_map {
            if key.1 == client_id {
                if let Some(lifetime) = self.lifetimes.remove(&key) {
                    lifetime.invalidate();
                }
                if let Some(plugin_asset) = self.plugin_assets.remove(&key) {
                    removed.insert(key, plugin_asset);
                }
            }
        }
        removed
    }
    pub fn insert_shared(
        &mut self,
        instance_id: PluginId,
        assets: PluginAssets,
        in_blocking_call: Option<Arc<AtomicBool>>,
    ) {
        let lifetime = assets.0.lock().unwrap().lifetime.clone();
        if let Some(old) = self.shared_lifetimes.insert(instance_id, lifetime) {
            old.invalidate();
        }
        self.shared_assets.insert(instance_id, assets);
        match in_blocking_call {
            Some(in_blocking_call) => {
                self.shared_blocking_calls
                    .insert(instance_id, in_blocking_call);
            },
            None => {
                self.shared_blocking_calls.remove(&instance_id);
            },
        }
    }
    pub fn remove_shared(&mut self, instance_id: PluginId) -> Option<PluginAssets> {
        if let Some(lifetime) = self.shared_lifetimes.remove(&instance_id) {
            lifetime.invalidate();
        }
        self.shared_blocking_calls.remove(&instance_id);
        self.shared_assets.remove(&instance_id)
    }
    pub fn shared_instance_in_blocking_call(&self, instance_id: PluginId) -> bool {
        self.shared_blocking_calls
            .get(&instance_id)
            .map(|in_blocking_call| in_blocking_call.load(Ordering::SeqCst))
            .unwrap_or(false)
    }
    pub fn shared_running_plugin(
        &self,
        instance_id: PluginId,
    ) -> Option<RunningPluginAndSubscriptions> {
        self.shared_assets
            .get(&instance_id)
            .map(|(running_plugin, subscriptions, _)| {
                (running_plugin.clone(), subscriptions.clone())
            })
    }
    pub fn remove_metadata(&mut self, plugin_id: PluginId) {
        self.plugin_metadata.remove(&plugin_id);
    }
    pub fn insert_metadata(&mut self, plugin_id: PluginId, metadata: PluginMetadata) {
        self.plugin_metadata.insert(plugin_id, metadata);
    }
    pub fn metadata(&self, plugin_id: PluginId) -> Option<&PluginMetadata> {
        self.plugin_metadata.get(&plugin_id)
    }
    pub fn set_tab_index(&mut self, plugin_id: PluginId, tab_index: usize) {
        if let Some(metadata) = self.plugin_metadata.get_mut(&plugin_id) {
            if !metadata.is_background {
                metadata.tab_index = Some(tab_index);
            }
        }
    }
    pub fn set_size(&mut self, plugin_id: PluginId, rows: usize, columns: usize) {
        if let Some(metadata) = self.plugin_metadata.get_mut(&plugin_id) {
            metadata.rows = rows;
            metadata.columns = columns;
        }
    }
    pub fn set_cwd(&mut self, plugin_id: PluginId, cwd: PathBuf) {
        if let Some(metadata) = self.plugin_metadata.get_mut(&plugin_id) {
            metadata.cwd = cwd;
        }
    }
    pub fn plugin_ids(&self) -> Vec<PluginId> {
        self.plugin_metadata.keys().copied().collect()
    }
    pub fn running_plugins(&mut self) -> Vec<(PluginId, ClientId, Arc<Mutex<RunningPlugin>>)> {
        self.plugin_assets
            .iter()
            .map(|((plugin_id, client_id), (running_plugin, _, _))| {
                (*plugin_id, *client_id, running_plugin.clone())
            })
            .collect()
    }
    pub fn running_plugins_and_subscriptions(&mut self) -> Vec<RunningPluginEntry> {
        self.plugin_assets
            .iter()
            .map(
                |((plugin_id, client_id), (running_plugin, subscriptions, _))| {
                    (
                        *plugin_id,
                        *client_id,
                        running_plugin.clone(),
                        subscriptions.clone(),
                    )
                },
            )
            .collect()
    }
    pub fn get_running_plugin_and_subscriptions(
        &self,
        plugin_id: PluginId,
        client_id: ClientId,
    ) -> Option<RunningPluginAndSubscriptions> {
        self.plugin_assets
            .get(&(plugin_id, client_id))
            .map(|(running_plugin, subscriptions, _)| {
                (running_plugin.clone(), subscriptions.clone())
            })
    }
    pub fn get_running_plugin(
        &self,
        plugin_id: PluginId,
        client_id: Option<ClientId>,
    ) -> Option<Arc<Mutex<RunningPlugin>>> {
        match client_id {
            Some(client_id) => self
                .plugin_assets
                .get(&(plugin_id, client_id))
                .map(|(running_plugin, _, _)| running_plugin.clone()),
            None => self
                .plugin_assets
                .iter()
                .find(|((p_id, _), _)| *p_id == plugin_id)
                .map(|(_, (running_plugin, _, _))| running_plugin.clone()),
        }
    }
    pub fn worker_sender(
        &self,
        plugin_id: PluginId,
        client_id: ClientId,
        worker_name: &str,
    ) -> Option<UnboundedSender<MessageToWorker>> {
        if let Some((_, _, workers)) = self.shared_assets.get(&plugin_id) {
            return workers.get(&format!("{}_worker", worker_name)).cloned();
        }
        self.plugin_assets
            .iter()
            .find(|((p_id, c_id), _)| p_id == &plugin_id && c_id == &client_id)
            .and_then(|(_, (_running_plugin, _subscriptions, workers))| {
                workers.get(&format!("{}_worker", worker_name)).cloned()
            })
            .clone()
    }
    pub fn all_plugin_ids_for_plugin_location(
        &self,
        plugin_location: &RunPluginLocation,
        plugin_configuration: &PluginUserConfiguration,
    ) -> Result<Vec<PluginId>> {
        let err_context = || format!("Failed to get plugin ids for location {plugin_location}");
        let plugin_ids: Vec<PluginId> = self
            .plugin_metadata
            .iter()
            .filter(|(_plugin_id, metadata)| {
                &metadata.plugin_config.location == plugin_location
                    && &metadata.plugin_config.initial_userspace_configuration
                        == plugin_configuration
            })
            .map(|(plugin_id, _metadata)| *plugin_id)
            .collect();
        if plugin_ids.is_empty() {
            return Err(ZellijError::PluginDoesNotExist).with_context(err_context);
        }
        Ok(plugin_ids)
    }
    pub fn clone_plugin_assets(
        &self,
    ) -> HashMap<RunPluginLocation, HashMap<PluginUserConfiguration, Vec<(PluginId, ClientId)>>>
    {
        let mut cloned_plugin_assets: HashMap<
            RunPluginLocation,
            HashMap<PluginUserConfiguration, Vec<(PluginId, ClientId)>>,
        > = HashMap::new();
        for ((plugin_id, client_id), (running_plugin, _, _)) in self.plugin_assets.iter() {
            let running_plugin = running_plugin.lock().unwrap();
            let plugin_config = &running_plugin.context.env().plugin;
            let running_plugin_location = &plugin_config.location;
            let running_plugin_configuration = &plugin_config.initial_userspace_configuration;
            match cloned_plugin_assets.get_mut(running_plugin_location) {
                Some(location_map) => match location_map.get_mut(running_plugin_configuration) {
                    Some(plugin_instances_info) => {
                        plugin_instances_info.push((*plugin_id, *client_id));
                    },
                    None => {
                        location_map.insert(
                            running_plugin_configuration.clone(),
                            vec![(*plugin_id, *client_id)],
                        );
                    },
                },
                None => {
                    let mut location_map = HashMap::new();
                    location_map.insert(
                        running_plugin_configuration.clone(),
                        vec![(*plugin_id, *client_id)],
                    );
                    cloned_plugin_assets.insert(running_plugin_location.clone(), location_map);
                },
            }
        }
        cloned_plugin_assets
    }
    pub fn contains(&self, plugin_id: PluginId, client_id: ClientId) -> bool {
        self.plugin_assets.contains_key(&(plugin_id, client_id))
    }
    pub fn all_plugin_ids(&self) -> Vec<(PluginId, ClientId)> {
        self.plugin_assets
            .iter()
            .map(|((plugin_id, client_id), _)| (*plugin_id, *client_id))
            .collect()
    }
    pub fn insert(
        &mut self,
        plugin_id: PluginId,
        client_id: ClientId,
        running_plugin: Arc<Mutex<RunningPlugin>>,
        subscriptions: Arc<Mutex<Subscriptions>>,
        running_workers: HashMap<String, UnboundedSender<MessageToWorker>>,
    ) {
        let lifetime = running_plugin.lock().unwrap().lifetime.clone();
        if let Some(old) = self.lifetimes.insert((plugin_id, client_id), lifetime) {
            old.invalidate();
        }
        self.plugin_assets.insert(
            (plugin_id, client_id),
            (running_plugin, subscriptions, running_workers),
        );
    }
    pub fn run_plugin_of_plugin_id(&self, plugin_id: PluginId) -> Option<RunPlugin> {
        self.plugin_metadata
            .get(&plugin_id)
            .map(|metadata| RunPlugin {
                _allow_exec_host_cmd: false,
                location: metadata.plugin_config.location.clone(),
                configuration: metadata
                    .plugin_config
                    .initial_userspace_configuration
                    .clone(),
                initial_cwd: metadata.plugin_config.initial_cwd.clone(),
            })
    }
    pub fn instance_counts(&self) -> BTreeMap<PluginId, (u32, u32)> {
        let mut counts = BTreeMap::new();
        for ((plugin_id, _), (_, _, workers)) in &self.plugin_assets {
            let entry = counts.entry(*plugin_id).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += workers.len() as u32;
        }
        for (plugin_id, (_, _, workers)) in &self.shared_assets {
            counts.insert(*plugin_id, (1, workers.len() as u32));
        }
        counts
    }
    /// Whether this plugin instance is loaded and subscribes to
    /// `event_type`: a shared plugin's instance (no client), or a plugin's
    /// instance for one client. Takes no plugin's lock, only its
    /// subscriptions'.
    pub fn subscribes_to(&self, instance: TraceReader, event_type: EventType) -> bool {
        let assets = match instance {
            (plugin_id, None) => self.shared_assets.get(&plugin_id),
            (plugin_id, Some(client_id)) => self.plugin_assets.get(&(plugin_id, client_id)),
        };
        assets.is_some_and(|(_, subscriptions, _)| {
            subscriptions
                .lock()
                .map(|subscriptions| subscriptions.contains(&event_type))
                .unwrap_or(false)
        })
    }
    pub fn list_plugins(&self) -> BTreeMap<PluginId, RunPlugin> {
        let mut plugin_ids_to_cmds: BTreeMap<u32, RunPlugin> = BTreeMap::new();
        for plugin_id in self.plugin_metadata.keys() {
            let plugin_cmd = self.run_plugin_of_plugin_id(*plugin_id);
            match plugin_cmd {
                Some(plugin_cmd) => {
                    plugin_ids_to_cmds.insert(*plugin_id, plugin_cmd.clone());
                },
                None => log::error!("Plugin with id: {plugin_id} not found"),
            }
        }
        plugin_ids_to_cmds
    }
}

pub type Subscriptions = HashSet<EventType>;

pub struct PluginEnv {
    pub lifetime: ComponentLifetime,
    pub response: std::cell::RefCell<zellij_utils::components::HostResponse>,
    pub plugin_id: PluginId,
    pub plugin: PluginConfig,
    pub permissions: Arc<Mutex<Option<HashSet<PermissionType>>>>,
    pub senders: ThreadSenders,
    pub client_id: ClientId,
    #[allow(dead_code)]
    pub plugin_own_data_dir: PathBuf,
    pub plugin_own_cache_dir: PathBuf,
    pub path_to_default_shell: PathBuf,
    pub default_shell: Option<TerminalAction>,
    pub layout_dir: Option<PathBuf>,
    pub plugin_cwd: PathBuf,
    pub session_env_vars: std::collections::BTreeMap<String, String>,
    pub input_pipes_to_unblock: Arc<Mutex<HashSet<String>>>,
    pub input_pipes_to_block: Arc<Mutex<HashSet<String>>>,
    pub default_mode: InputMode,
    pub subscriptions: Arc<Mutex<Subscriptions>>,
    pub keybinds: SharedKeybinds,
    pub intercepting_key_presses: bool,
    pub pending_popup_size: Option<(usize, usize)>,
    pub shared: Option<SharedEnv>,
    /// A worker's environment: it shares its plugin's id and client, but
    /// receives no events.
    pub is_worker: bool,
    /// The errors this instance's commands run into, on their way to the
    /// plugin thread.
    pub error_reports: crate::plugins::error_log::ErrorReports,
    /// The session's plugin API trace, shared by every plugin.
    pub api_trace: super::api_trace::ApiTrace,
    /// The plugin's panic hook reported a panic during the call running:
    /// the trap it causes is that panic, recorded once already. Each store
    /// has its own, so a panic tells only its own trap.
    pub panic_reported: std::sync::atomic::AtomicBool,
}

#[derive(Debug, Clone)]
pub struct SharedSlot {
    pub kind: SlotKind,
    pub configuration: BTreeMap<String, String>,
    pub rows: usize,
    pub columns: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SharedEnv {
    pub current_slot: Option<PluginId>,
    pub current_client: Option<ClientId>,
    pub self_commands_allowed: bool,
    pub slots: BTreeMap<PluginId, SharedSlot>,
    pub clients: BTreeSet<ClientId>,
    pub visible_slots: HashMap<ClientId, HashSet<PluginId>>,
    pub last_events: HashMap<(EventType, Option<ClientId>), (Event, Option<SharedKeybinds>)>,
    pub in_blocking_call: Arc<AtomicBool>,
}

impl SharedEnv {
    pub fn first_pane_slot(&self) -> Option<PluginId> {
        self.slots
            .iter()
            .find(|(_, slot)| slot.kind == SlotKind::Pane)
            .map(|(id, _)| *id)
    }
    pub fn pane_slot_ids(&self) -> Vec<PluginId> {
        self.slots
            .iter()
            .filter(|(_, slot)| slot.kind == SlotKind::Pane)
            .map(|(id, _)| *id)
            .collect()
    }
    pub fn client_can_see(&self, client_id: ClientId, slot_id: PluginId) -> bool {
        match self.visible_slots.get(&client_id) {
            Some(visible) => visible.contains(&slot_id),
            None => true,
        }
    }
    pub fn renderable_slot(&self, slot_id: PluginId) -> Option<(usize, usize)> {
        self.slots.get(&slot_id).and_then(|slot| {
            if slot.kind == SlotKind::Pane && slot.rows > 0 && slot.columns > 0 {
                Some((slot.rows, slot.columns))
            } else {
                None
            }
        })
    }
    pub fn render_targets(&self, render: &RenderResponse) -> Vec<(PluginId, ClientId)> {
        let mut targets = vec![];
        for client_id in self.clients.iter() {
            for slot_id in self.slots.keys() {
                let wanted = match render {
                    RenderResponse::Nothing => false,
                    RenderResponse::All => true,
                    RenderResponse::Client(c) => c == client_id,
                    RenderResponse::Slots(slot_ids) => slot_ids.contains(slot_id),
                };
                if wanted
                    && self.renderable_slot(*slot_id).is_some()
                    && self.client_can_see(*client_id, *slot_id)
                {
                    targets.push((*slot_id, *client_id));
                }
            }
        }
        targets
    }
}

impl PluginEnv {
    // Get the name (path) of the containing plugin
    pub fn name(&self) -> String {
        format!("{} (ID {})", self.plugin.path.display(), self.plugin_id)
    }

    pub fn set_permissions(&mut self, permissions: HashSet<PermissionType>) {
        self.permissions.lock().unwrap().replace(permissions);
    }

    /// This instance as a reader of the API trace: a shared plugin's one
    /// instance reads for every client.
    pub fn trace_reader(&self) -> TraceReader {
        let client_id = self.shared.is_none().then_some(self.client_id);
        (self.plugin_id, client_id)
    }

    /// Whether the plugin may read diagnostics and the API trace: it was
    /// granted ReadDiagnostics, or it is built in.
    pub fn may_read_diagnostics(&self) -> bool {
        self.plugin.is_builtin()
            || self
                .permissions
                .lock()
                .map(|permissions| {
                    permissions.as_ref().is_some_and(|permissions| {
                        permissions.contains(&PermissionType::ReadDiagnostics)
                    })
                })
                .unwrap_or(false)
    }
}

#[derive(Eq, PartialEq, Hash)]
pub enum AtomicEvent {
    Resize,
}

/// Owned host context. It is absent only while the actor owns an invocation.
pub struct ComponentContext(Option<PluginEnv>);
impl ComponentContext {
    pub fn new(env: PluginEnv) -> Self {
        Self(Some(env))
    }
    pub fn env(&self) -> &PluginEnv {
        self.0.as_ref().expect("actor owns host context")
    }
    pub fn env_mut(&mut self) -> &mut PluginEnv {
        self.0.as_mut().expect("actor owns host context")
    }
}

pub struct RunningPlugin {
    pub lifetime: ComponentLifetime,
    pub context: ComponentContext,
    actor: zellij_tile::native::Actor,
    pub rows: usize,
    pub columns: usize,
    next_event_ids: HashMap<AtomicEvent, usize>,
    last_applied_event_ids: HashMap<AtomicEvent, usize>,
}
impl RunningPlugin {
    pub fn new(
        env: PluginEnv,
        factory: zellij_utils::components::Factory,
        rows: usize,
        columns: usize,
    ) -> Result<Self> {
        Ok(Self {
            lifetime: env.lifetime.clone(),
            context: ComponentContext::new(env),
            actor: zellij_tile::native::Actor::new(factory).map_err(|e| anyhow!(e))?,
            rows,
            columns,
            next_event_ids: HashMap::new(),
            last_applied_event_ids: HashMap::new(),
        })
    }
    pub fn invoke(
        &mut self,
        callback: zellij_utils::components::Callback,
    ) -> Result<(RenderResponse, Vec<u8>)> {
        let closing = matches!(
            &callback,
            zellij_utils::components::Callback::Update(event, _) if matches!(event.as_ref(), Event::BeforeClose)
        );
        if !self.lifetime.is_active() && !closing {
            return Ok((RenderResponse::Nothing, vec![]));
        }
        let env = self.context.0.take().expect("nested component invocation");
        let invocation = self.actor.invoke(callback, Box::new(env));
        self.context.0 = Some(
            *invocation
                .host
                .into_any()
                .downcast::<PluginEnv>()
                .expect("component returned foreign host"),
        );
        if !self.lifetime.is_active() {
            return Ok((RenderResponse::Nothing, vec![]));
        }
        invocation
            .result
            .map(|render| (render, invocation.output))
            .map_err(|e| anyhow!(e))
    }
    pub fn render(
        &mut self,
        rows: usize,
        cols: usize,
        slot_id: PluginId,
        client_id: ClientId,
    ) -> Result<Vec<u8>> {
        let (_, bytes) = self.invoke(zellij_utils::components::Callback::Render {
            rows,
            cols,
            slot_id,
            client_id,
        })?;
        // Component println output advances to the start of the next terminal line.
        let mut rendered = Vec::with_capacity(bytes.len());
        for byte in bytes {
            rendered.push(byte);
            if byte == b'\n' {
                rendered.push(b'\r');
            }
        }
        Ok(rendered)
    }
    pub fn next_event_id(&mut self, atomic_event: AtomicEvent) -> usize {
        let current_event_id = *self.next_event_ids.get(&atomic_event).unwrap_or(&0);
        if current_event_id < usize::MAX {
            let next_event_id = current_event_id + 1;
            self.next_event_ids.insert(atomic_event, next_event_id);
            current_event_id
        } else {
            let current_event_id = 0;
            let next_event_id = 1;
            self.last_applied_event_ids.remove(&atomic_event);
            self.next_event_ids.insert(atomic_event, next_event_id);
            current_event_id
        }
    }
    pub fn apply_event_id(&mut self, atomic_event: AtomicEvent, event_id: usize) -> bool {
        if &event_id >= self.last_applied_event_ids.get(&atomic_event).unwrap_or(&0) {
            self.last_applied_event_ids.insert(atomic_event, event_id);
            true
        } else {
            false
        }
    }
    pub fn update_keybinds(&mut self, keybinds: SharedKeybinds) {
        self.context.env_mut().keybinds = keybinds;
    }
    pub fn update_default_mode(&mut self, default_mode: InputMode) {
        self.context.env_mut().default_mode = default_mode;
    }
    pub fn update_default_shell(&mut self, default_shell: Option<TerminalAction>) {
        self.context.env_mut().default_shell = default_shell;
    }
    pub fn update_layout_dir(&mut self, layout_dir: Option<PathBuf>) {
        self.context.env_mut().layout_dir = layout_dir;
    }
    pub fn intercepting_key_presses(&self) -> bool {
        self.context.env().intercepting_key_presses
    }
}

impl PluginEnv {
    pub fn respond(&self, response: zellij_utils::components::HostResponse) -> Result<()> {
        *self.response.borrow_mut() = response;
        Ok(())
    }
}
impl zellij_utils::components::Host for PluginEnv {
    fn command(
        &mut self,
        command: zellij_utils::data::PluginCommand,
    ) -> zellij_utils::components::HostResponse {
        self.response.replace(Default::default());
        super::zellij_exports::run_plugin_command(self, command);
        self.response.take()
    }
    fn log(&mut self, message: &str) {
        log::info!(target: "zellij_server::components", "{}: {}", self.name(), message);
    }
    fn paths(&self) -> zellij_utils::components::ComponentPaths {
        zellij_utils::components::ComponentPaths {
            host: self
                .plugin_cwd
                .ancestors()
                .last()
                .unwrap_or(std::path::Path::new("/"))
                .to_path_buf(),
            cwd: self.plugin_cwd.clone(),
            data: self.plugin_own_data_dir.clone(),
            cache: self.plugin_own_cache_dir.clone(),
            tmp: zellij_utils::consts::ZELLIJ_TMP_DIR.to_path_buf(),
        }
    }
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any + Send> {
        self
    }
}

impl Drop for PluginMap {
    fn drop(&mut self) {
        for lifetime in self
            .lifetimes
            .values()
            .chain(self.shared_lifetimes.values())
        {
            lifetime.invalidate();
        }
    }
}

pub type RunningPluginEntry = (
    PluginId,
    ClientId,
    Arc<Mutex<RunningPlugin>>,
    Arc<Mutex<Subscriptions>>,
);

pub type RunningPluginAndSubscriptions = (Arc<Mutex<RunningPlugin>>, Arc<Mutex<Subscriptions>>);
#[cfg(test)]
mod native_lifetime_tests {
    use super::*;
    use std::time::Duration;
    use zellij_utils::channels::{self, SenderWithContext};
    use zellij_utils::components::{Callback, Component};
    struct HeldRender;
    impl Component for HeldRender {
        fn call(&mut self, callback: Callback) -> RenderResponse {
            if matches!(callback, Callback::Render { .. }) {
                let _ = zellij_tile::shim::current_session_last_saved_time();
                zellij_tile::component_print!("obsolete render");
            }
            RenderResponse::Nothing
        }
    }
    fn factory() -> Box<dyn Component> {
        Box::new(HeldRender)
    }
    #[test]
    fn retiring_during_a_host_call_discards_render_and_returns_host() {
        let (to_plugin, receiver) = channels::unbounded();
        let mut env = crate::plugins::plugin_tests::plugin_env_with_permissions(&[]);
        env.plugin.location = RunPluginLocation::Zellij(zellij_utils::data::PluginTag::new("bars"));
        env.senders.to_plugin = Some(SenderWithContext::new(to_plugin));
        let running = Arc::new(Mutex::new(RunningPlugin::new(env, factory, 1, 20).unwrap()));
        let mut map = PluginMap::default();
        map.insert(
            1,
            1,
            running.clone(),
            Default::default(),
            Default::default(),
        );
        let worker = std::thread::spawn({
            let running = running.clone();
            move || running.lock().unwrap().render(1, 20, 1, 1).unwrap()
        });
        let (instruction, _) = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        let crate::plugins::PluginInstruction::GetLastSessionSaveTime { response_channel } =
            instruction
        else {
            panic!("expected real host request")
        };
        // Invalidation finishes while the actor's host request is outstanding.
        map.invalidate_plugin(1);
        response_channel.send(None).unwrap();
        assert!(
            worker.join().unwrap().is_empty(),
            "retired in-flight output escaped"
        );
        assert_eq!(running.lock().unwrap().context.env().plugin_id, 1);
    }
}
