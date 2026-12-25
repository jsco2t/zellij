//! Explicit inert host for unit tests of component state and rendering.
use std::any::Any;
use zellij_tile::native::{ComponentPaths, Host, HostResponse, HostScope};
use zellij_tile::prelude::*;
struct TestHost {
    commands: Option<std::sync::Arc<std::sync::Mutex<Vec<PluginCommand>>>>,
}
impl Host for TestHost {
    fn command(&mut self, command: PluginCommand) -> HostResponse {
        if let Some(commands) = &self.commands {
            commands.lock().unwrap().push(command.clone());
        }
        match command {
            PluginCommand::GetPluginIds => HostResponse::PluginIds(PluginIds {
                plugin_id: 0,
                zellij_pid: 0,
                initial_cwd: std::env::current_dir().unwrap(),
                client_id: 1,
            }),
            PluginCommand::GetZellijVersion => HostResponse::Text(VERSION.into()),
            PluginCommand::GenerateRandomName => HostResponse::Text("TestNative".into()),
            PluginCommand::ReadConfig => HostResponse::Config(Box::default()),
            PluginCommand::GetSessionEnvironmentVariables => {
                HostResponse::Environment(Default::default())
            },
            PluginCommand::GetLayoutDir => HostResponse::Text(String::new()),
            PluginCommand::SetSelectableSlot(..)
            | PluginCommand::HideSlot(..)
            | PluginCommand::ShowSlot(..)
            | PluginCommand::CloseSlot(..)
            | PluginCommand::SetCollapsedSlot(..) => HostResponse::UnitResult(Ok(())),
            _ => HostResponse::None,
        }
    }
    fn paths(&self) -> ComponentPaths {
        ComponentPaths::default()
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any + Send> {
        self
    }
}
pub fn bind() -> HostScope {
    HostScope::new(Box::new(TestHost { commands: None }))
}

#[allow(dead_code)]
pub fn recording() -> (
    HostScope,
    std::sync::Arc<std::sync::Mutex<Vec<PluginCommand>>>,
) {
    let commands = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    (
        HostScope::new(Box::new(TestHost {
            commands: Some(commands.clone()),
        })),
        commands,
    )
}
