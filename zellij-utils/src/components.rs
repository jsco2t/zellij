//! Native component contracts shared by the host, bundled UI crates and distributions.
use crate::data::*;
use std::{any::Any, collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Default)]
pub struct ComponentPaths {
    pub host: PathBuf,
    pub cwd: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub tmp: PathBuf,
}

#[derive(Debug, Default)]
pub enum HostResponse {
    #[default]
    None,
    PluginIds(PluginIds),
    Text(String),
    TextResult(Result<String, String>),
    UnitResult(Result<(), String>),
    Pane(Option<PaneId>),
    Tab(Option<usize>),
    Tabs(Vec<usize>),
    PaneInNewTab(OpenPaneInNewTabResponse),
    FocusedPane(Result<(usize, PaneId), String>),
    PaneInfo(Option<Box<PaneInfo>>),
    TabInfo(Option<TabInfo>),
    LastSaved(Option<u64>),
    Environment(BTreeMap<String, String>),
    NestedKeybinds(NestedSessionKeybindsResponse),
    SessionLayout(Result<(String, Option<LayoutMetadata>), String>),
    ParsedLayout(Result<LayoutMetadata, LayoutParsingError>),
    Config(Box<ConfigSnapshot>),
    Scrollback(Result<PaneContents, String>),
    Pid(Result<i32, String>),
    Command(Result<Vec<String>, String>),
    SessionList(Result<SessionListSnapshot, String>),
    Cwd(Result<PathBuf, String>),
    Bool(Result<bool, String>),
}

/// A host environment moves into an invocation and returns to its owner afterwards.
pub trait Host: Any + Send {
    fn command(&mut self, command: PluginCommand) -> HostResponse;
    fn paths(&self) -> ComponentPaths;
    fn log(&mut self, message: &str) {
        log::error!("{message}");
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any + Send>;
}

#[derive(Debug)]
pub enum Callback {
    Load(BTreeMap<String, String>),
    Update(Box<Event>, EventContext),
    Pipe(PipeMessage, EventContext),
    Render {
        rows: usize,
        cols: usize,
        slot_id: SlotId,
        client_id: ClientId,
    },
    SlotAdded(Slot),
    SlotRemoved(SlotId),
    ClientConnected(ClientId),
    ClientDisconnected(ClientId),
    WorkerMessage(String, String),
}

/// State is created and retained on its actor thread; it need not implement Send.
pub trait Component {
    fn call(&mut self, callback: Callback) -> RenderResponse;
}
pub type Factory = fn() -> Box<dyn Component>;
#[derive(Clone, Copy, Debug)]
pub struct WorkerDescriptor {
    pub name: &'static str,
    pub factory: Factory,
}
#[derive(Clone, Copy, Debug)]
pub struct ComponentDescriptor {
    pub factory: Factory,
    pub shared: bool,
    pub workers: &'static [WorkerDescriptor],
}

#[allow(unused_variables)]
pub trait ZellijPlugin {
    fn load(&mut self, configuration: BTreeMap<String, String>) {}
    fn update(&mut self, event: Event) -> bool {
        false
    }
    fn pipe(&mut self, message: PipeMessage) -> bool {
        false
    }
    fn render(&mut self, rows: usize, cols: usize) {}
}
#[allow(unused_variables)]
pub trait ZellijSharedPlugin {
    fn load(&mut self, configuration: BTreeMap<String, String>) {}
    fn slot_added(&mut self, slot: Slot) {}
    fn slot_removed(&mut self, slot_id: SlotId) {}
    fn client_connected(&mut self, client_id: ClientId) {}
    fn client_disconnected(&mut self, client_id: ClientId) {}
    fn update(&mut self, event: Event, context: EventContext) -> RenderResponse {
        RenderResponse::Nothing
    }
    fn pipe(&mut self, message: PipeMessage, context: EventContext) -> RenderResponse {
        RenderResponse::Nothing
    }
    fn render(&mut self, rows: usize, cols: usize, slot_id: SlotId, client_id: ClientId) {}
}
#[allow(unused_variables)]
pub trait ZellijWorker {
    fn on_message(&mut self, message: String, payload: String) {}
}

impl PartialEq for WorkerDescriptor {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && std::ptr::fn_addr_eq(self.factory, other.factory)
    }
}
impl Eq for WorkerDescriptor {}
impl PartialEq for ComponentDescriptor {
    fn eq(&self, other: &Self) -> bool {
        self.shared == other.shared
            && self.workers == other.workers
            && std::ptr::fn_addr_eq(self.factory, other.factory)
    }
}
impl Eq for ComponentDescriptor {}

thread_local! {
    static CONTAINED_PANIC: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}
/// Whether the current thread has an active component panic boundary.
/// The process panic hook leaves these failures to their component owner.
pub fn panic_is_contained() -> bool {
    CONTAINED_PANIC
        .try_with(|active| active.get())
        .unwrap_or(false)
}
/// Catch a component failure without invoking the application's fatal panic path.
/// Nested boundaries restore their previous state when unwinding or returning.
pub fn catch_component_panic<T>(callback: impl FnOnce() -> T) -> std::thread::Result<T> {
    struct Boundary(bool);
    impl Drop for Boundary {
        fn drop(&mut self) {
            CONTAINED_PANIC.with(|active| active.set(self.0));
        }
    }
    let _boundary = Boundary(CONTAINED_PANIC.with(|active| active.replace(true)));
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback))
}
