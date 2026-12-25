use super::error_log::{self, crash_message};
use super::plugin_map::RunningPlugin;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use zellij_utils::components::Callback;
use zellij_utils::diagnostics::PluginErrorKind;
use zellij_utils::errors::prelude::*;

pub struct RunningWorker {
    running: RunningPlugin,
    name: String,
}
impl RunningWorker {
    pub fn new(running: RunningPlugin, name: &str) -> Self {
        Self {
            running,
            name: name.into(),
        }
    }
    pub fn send_message(&mut self, message: String, payload: String) -> Result<()> {
        if let Err(error) = self
            .running
            .invoke(Callback::WorkerMessage(message, payload))
        {
            let env = self.running.context.env();
            error_log::report(
                &env.senders,
                env.plugin_id,
                PluginErrorKind::Crashed,
                None,
                None,
                crash_message(&format!("worker {}: {error:?}", self.name)),
            );
            return Err(error);
        }
        Ok(())
    }
}
pub enum MessageToWorker {
    Message(String, String),
    Exit,
}
pub fn plugin_worker(mut worker: RunningWorker) -> UnboundedSender<MessageToWorker> {
    let (sender, mut receiver) = unbounded_channel();
    // Host calls can wait for other threads; never block an async runtime worker.
    std::thread::Builder::new()
        .name(format!("component-worker-{}", worker.name))
        .spawn(move || {
            while let Some(message) = receiver.blocking_recv() {
                match message {
                    MessageToWorker::Message(message, payload) => {
                        if let Err(error) = worker.send_message(message, payload) {
                            log::error!("{error:#}");
                        }
                    },
                    MessageToWorker::Exit => break,
                }
            }
        })
        .expect("failed to start component worker coordinator");
    sender
}
