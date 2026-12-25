//! Owned native component execution and callback-local host/output context.
use std::{cell::RefCell, fmt, sync::mpsc, thread};
pub use zellij_utils::components::*;

struct Frame {
    host: Box<dyn Host>,
    output: Vec<u8>,
}
thread_local! { static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) }; }

pub fn command(command: zellij_utils::data::PluginCommand) -> HostResponse {
    FRAME.with(|frame| {
        frame
            .borrow_mut()
            .as_mut()
            .expect("component host used outside a callback")
            .host
            .command(command)
    })
}
pub fn log(args: fmt::Arguments<'_>) {
    let message = args.to_string();
    FRAME.with(|frame| {
        frame
            .borrow_mut()
            .as_mut()
            .expect("component log used outside a callback")
            .host
            .log(&message);
    });
}
pub fn paths() -> ComponentPaths {
    FRAME.with(|frame| {
        frame
            .borrow()
            .as_ref()
            .expect("component paths used outside a callback")
            .host
            .paths()
    })
}
pub fn emit(args: fmt::Arguments<'_>) {
    use std::io::Write;
    FRAME.with(|frame| {
        if let Some(frame) = frame.borrow_mut().as_mut() {
            frame.output.write_fmt(args).expect("writing render buffer");
        }
    });
}

pub struct Invocation {
    pub host: Box<dyn Host>,
    pub result: Result<zellij_utils::data::RenderResponse, String>,
    pub output: Vec<u8>,
}

enum Request {
    Invoke(Callback, Box<dyn Host>, mpsc::SyncSender<Invocation>),
    Stop,
}

/// A serialized execution lane whose component never leaves its owning thread.
pub struct Actor {
    sender: mpsc::Sender<Request>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Actor {
    pub fn new(factory: Factory) -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(0);
        let thread = thread::Builder::new()
            .name("native-component".into())
            .spawn(move || {
                let mut component = match catch_component_panic(factory) {
                    Ok(component) => component,
                    Err(panic) => {
                        let _ = ready.send(Err(panic_message(panic)));
                        return;
                    },
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Ok(request) = receiver.recv() {
                    match request {
                        Request::Invoke(callback, host, reply) => {
                            let invocation = with_host(host, || component.call(callback));
                            if reply.send(invocation).is_err() {
                                break;
                            }
                        },
                        Request::Stop => break,
                    }
                }
                let _ = catch_component_panic(|| drop(component));
            })
            .map_err(|error| error.to_string())?;
        match started.recv() {
            Ok(Ok(())) => Ok(Self {
                sender,
                thread: Some(thread),
            }),
            result => {
                let _ = thread.join();
                Err(match result {
                    Ok(Err(error)) => error,
                    _ => "component actor failed to start".into(),
                })
            },
        }
    }
    pub fn invoke(&self, callback: Callback, host: Box<dyn Host>) -> Invocation {
        let (reply, result) = mpsc::sync_channel(0);
        if let Err(mpsc::SendError(request)) =
            self.sender.send(Request::Invoke(callback, host, reply))
        {
            let Request::Invoke(_, host, _) = request else {
                unreachable!()
            };
            return Invocation {
                host,
                result: Err("component actor stopped".into()),
                output: vec![],
            };
        }
        // Component panics are caught while the invocation still owns the host.
        // A disconnected reply therefore indicates an internal executor failure.
        result
            .recv()
            .expect("component actor lost its owned invocation")
    }
}
impl Drop for Actor {
    fn drop(&mut self) {
        let _ = self.sender.send(Request::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn panic_message(panic: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = panic.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = panic.downcast_ref::<&str>() {
        (*message).into()
    } else {
        "component panicked".into()
    }
}

/// A callback-local binding. Dropping it restores the previous host and render buffer.
/// Keep nested bindings in lexical scopes so they are dropped in reverse order.
pub struct HostScope {
    previous: Option<Frame>,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl HostScope {
    pub fn new(host: Box<dyn Host>) -> Self {
        Self {
            previous: FRAME.with(|frame| {
                frame.replace(Some(Frame {
                    host,
                    output: vec![],
                }))
            }),
            _thread: std::marker::PhantomData,
        }
    }
    pub fn finish(self) -> (Box<dyn Host>, Vec<u8>) {
        let frame = FRAME
            .with(|frame| frame.take())
            .expect("owned component invocation");
        drop(self);
        (frame.host, frame.output)
    }
}
impl Drop for HostScope {
    fn drop(&mut self) {
        FRAME.with(|frame| {
            frame.replace(self.previous.take());
        });
    }
}
/// Bind one owned host and output buffer for an invocation, restoring a nested caller.
pub fn with_host(
    host: Box<dyn Host>,
    callback: impl FnOnce() -> zellij_utils::data::RenderResponse,
) -> Invocation {
    let scope = HostScope::new(host);
    let result = catch_component_panic(callback).map_err(panic_message);
    let (host, output) = scope.finish();
    Invocation {
        host,
        result,
        output,
    }
}

pub struct Regular<T>(pub T);
pub struct Shared<T>(pub T);
pub struct Worker<T>(pub T);
fn normalize_event(event: zellij_utils::data::Event) -> zellij_utils::data::Event {
    use zellij_utils::data::Event;
    match event {
        Event::MouseWithModifiers(mouse, modifiers) => {
            crate::shim::set_mouse_modifiers(modifiers);
            Event::Mouse(mouse)
        },
        event => {
            crate::shim::set_mouse_modifiers(Default::default());
            event
        },
    }
}
impl<T: ZellijPlugin> Component for Regular<T> {
    fn call(&mut self, callback: Callback) -> zellij_utils::data::RenderResponse {
        use zellij_utils::data::RenderResponse;
        let render = match callback {
            Callback::Load(config) => {
                self.0.load(config);
                false
            },
            Callback::Update(event, _) => self.0.update(normalize_event(*event)),
            Callback::Pipe(message, _) => self.0.pipe(message),
            Callback::Render { rows, cols, .. } => {
                self.0.render(rows, cols);
                false
            },
            _ => false,
        };
        if render {
            RenderResponse::All
        } else {
            RenderResponse::Nothing
        }
    }
}
impl<T: ZellijSharedPlugin> Component for Shared<T> {
    fn call(&mut self, callback: Callback) -> zellij_utils::data::RenderResponse {
        use zellij_utils::data::RenderResponse;
        match callback {
            Callback::Load(config) => self.0.load(config),
            Callback::Update(event, context) => {
                return self.0.update(normalize_event(*event), context)
            },
            Callback::Pipe(message, context) => return self.0.pipe(message, context),
            Callback::Render {
                rows,
                cols,
                slot_id,
                client_id,
            } => self.0.render(rows, cols, slot_id, client_id),
            Callback::SlotAdded(slot) => self.0.slot_added(slot),
            Callback::SlotRemoved(slot) => self.0.slot_removed(slot),
            Callback::ClientConnected(client) => self.0.client_connected(client),
            Callback::ClientDisconnected(client) => self.0.client_disconnected(client),
            Callback::WorkerMessage(..) => {},
        }
        RenderResponse::Nothing
    }
}
impl<T: ZellijWorker> Component for Worker<T> {
    fn call(&mut self, callback: Callback) -> zellij_utils::data::RenderResponse {
        if let Callback::WorkerMessage(message, payload) = callback {
            self.0.on_message(message, payload);
        }
        zellij_utils::data::RenderResponse::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{any::Any, cell::Cell, rc::Rc};
    use zellij_utils::data::*;
    #[derive(Default)]
    struct TestHost {
        commands: usize,
        logs: Vec<String>,
    }
    impl Host for TestHost {
        fn command(&mut self, _: PluginCommand) -> HostResponse {
            self.commands += 1;
            HostResponse::Text("native".into())
        }
        fn paths(&self) -> ComponentPaths {
            ComponentPaths::default()
        }
        fn log(&mut self, message: &str) {
            self.logs.push(message.into());
        }
        fn into_any(self: Box<Self>) -> Box<dyn Any + Send> {
            self
        }
    }
    struct Counter(Rc<Cell<usize>>);
    impl Component for Counter {
        fn call(&mut self, callback: Callback) -> RenderResponse {
            match callback {
                Callback::Load(_) => panic!("contained"),
                Callback::Update(_, _) => {
                    self.0.set(self.0.get() + 1);
                    let HostResponse::Text(value) = command(PluginCommand::GetZellijVersion) else {
                        panic!("wrong response")
                    };
                    emit(format_args!("{}:{}", value, self.0.get()));
                },
                _ => emit(format_args!("{}", self.0.get())),
            }
            RenderResponse::All
        }
    }
    fn factory() -> Box<dyn Component> {
        Box::new(Counter(Rc::new(Cell::new(0))))
    }
    #[test]
    fn actors_keep_non_send_state_and_output_isolated() {
        let a = Actor::new(factory).unwrap();
        let b = Actor::new(factory).unwrap();
        let one = a.invoke(
            Callback::Update(Box::new(Event::Timer(0.0)), EventContext::default()),
            Box::<TestHost>::default(),
        );
        assert_eq!(one.output, b"native:1");
        assert_eq!(
            one.host.into_any().downcast::<TestHost>().unwrap().commands,
            1
        );
        let two = b.invoke(
            Callback::Render {
                rows: 1,
                cols: 10,
                slot_id: 0,
                client_id: 1,
            },
            Box::<TestHost>::default(),
        );
        assert_eq!(two.output, b"0");
        let three = a.invoke(
            Callback::Render {
                rows: 1,
                cols: 10,
                slot_id: 0,
                client_id: 1,
            },
            Box::<TestHost>::default(),
        );
        assert_eq!(three.output, b"1");
    }
    #[test]
    fn callback_panic_returns_host_and_next_callback_can_run() {
        let actor = Actor::new(factory).unwrap();
        let failed = actor.invoke(
            Callback::Load(Default::default()),
            Box::<TestHost>::default(),
        );
        assert!(failed.result.as_ref().unwrap_err().contains("contained"));
        assert!(failed.host.into_any().downcast::<TestHost>().is_ok());
        let next = actor.invoke(
            Callback::Render {
                rows: 1,
                cols: 1,
                slot_id: 0,
                client_id: 1,
            },
            Box::<TestHost>::default(),
        );
        assert_eq!(next.output, b"0");
    }
    #[test]
    fn nested_host_scopes_restore_output_after_inner_panic() {
        let outer = with_host(Box::<TestHost>::default(), || {
            emit(format_args!("before"));
            let inner = with_host(Box::<TestHost>::default(), || {
                emit(format_args!("inner"));
                panic!("nested");
            });
            assert_eq!(inner.output, b"inner");
            assert!(inner.result.is_err());
            emit(format_args!("after"));
            RenderResponse::Nothing
        });
        assert_eq!(outer.output, b"beforeafter");
        assert!(outer.result.is_ok());
    }
    #[test]
    fn workers_keep_independent_native_state() {
        #[derive(Default)]
        struct State(Rc<Cell<usize>>);
        impl ZellijWorker for State {
            fn on_message(&mut self, name: String, payload: String) {
                self.0.set(self.0.get() + 1);
                emit(format_args!("{name}:{payload}:{}", self.0.get()));
            }
        }
        fn factory() -> Box<dyn Component> {
            Box::new(Worker(State::default()))
        }
        let actor = Actor::new(factory).unwrap();
        let other = Actor::new(factory).unwrap();
        for count in 1..=2 {
            let result = actor.invoke(
                Callback::WorkerMessage("scan".into(), "files".into()),
                Box::<TestHost>::default(),
            );
            assert_eq!(result.output, format!("scan:files:{count}").as_bytes());
        }
        let result = other.invoke(
            Callback::WorkerMessage("scan".into(), "files".into()),
            Box::<TestHost>::default(),
        );
        assert_eq!(result.output, b"scan:files:1");
    }
    #[test]
    fn dropping_actor_destroys_state_on_its_owner_thread() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static DROPPED: AtomicBool = AtomicBool::new(false);
        struct Owned(thread::ThreadId);
        impl Component for Owned {
            fn call(&mut self, _: Callback) -> RenderResponse {
                RenderResponse::Nothing
            }
        }
        impl Drop for Owned {
            fn drop(&mut self) {
                assert_eq!(thread::current().id(), self.0);
                DROPPED.store(true, Ordering::SeqCst);
            }
        }
        fn factory() -> Box<dyn Component> {
            Box::new(Owned(thread::current().id()))
        }
        let actor = Actor::new(factory).unwrap();
        assert!(!DROPPED.load(Ordering::SeqCst));
        drop(actor);
        assert!(DROPPED.load(Ordering::SeqCst));
    }
    #[test]
    fn component_stderr_uses_the_host_and_not_the_render_buffer() {
        let result = with_host(Box::<TestHost>::default(), || {
            log(format_args!("component message {}", 7));
            emit(format_args!("frame"));
            RenderResponse::Nothing
        });
        assert_eq!(result.output, b"frame");
        let host = result.host.into_any().downcast::<TestHost>().unwrap();
        assert_eq!(host.logs, vec!["component message 7"]);
    }
    #[test]
    fn real_process_hook_keeps_component_panics_local() {
        const CHILD: &str = "ZELLIJ_NATIVE_PANIC_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "native::tests::real_process_hook_keeps_component_panics_local",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "child failed: {} {}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        #[derive(Clone)]
        struct ProcessError;
        impl zellij_utils::errors::ErrorInstruction for ProcessError {
            fn error(_: String) -> Self {
                Self
            }
        }
        let (sender, receiver) = zellij_utils::channels::unbounded();
        let sender = zellij_utils::channels::SenderWithContext::<ProcessError>::new(sender);
        std::panic::set_hook(Box::new(move |info| {
            zellij_utils::errors::handle_panic(info, Some(&sender))
        }));
        let actor = Actor::new(factory).unwrap();
        let failed = actor.invoke(
            Callback::Load(Default::default()),
            Box::<TestHost>::default(),
        );
        assert!(failed.result.is_err());
        assert!(
            receiver.is_empty(),
            "caught component panic became a process-wide error"
        );
        fn bad_factory() -> Box<dyn Component> {
            panic!("bad factory")
        }
        assert!(Actor::new(bad_factory).is_err());
        assert!(
            receiver.is_empty(),
            "caught factory panic became a process-wide error"
        );
    }
    #[test]
    fn factory_panics_are_reported() {
        fn factory() -> Box<dyn Component> {
            panic!("factory failed")
        }
        assert_eq!(Actor::new(factory).err().as_deref(), Some("factory failed"));
    }
}
