//! Construction of statically linked components and their owned native actors.
use super::native_bridge::LoadingContext;
use super::plugin_map::{PluginEnv, PluginMap, PluginMetadata, RunningPlugin, SharedEnv};
use super::plugin_worker::{plugin_worker, RunningWorker};
use crate::{thread_bus::ThreadSenders, ClientId};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use zellij_utils::components::{Callback, ComponentDescriptor};
use zellij_utils::errors::prelude::*;
use zellij_utils::input::layout::RunPluginLocation;
use zellij_utils::input::plugins::PluginConfig;

/// Resolve explicit distribution overrides first; stock implementation crates stay
/// outside the API crate so components cannot depend on the server.
pub fn descriptor(config: &PluginConfig) -> Result<ComponentDescriptor> {
    let RunPluginLocation::Zellij(tag) = &config.location else {
        return Err(anyhow!(
            "Only statically linked native components are supported"
        ));
    };
    let name = tag.to_string();
    if let Some(descriptor) = zellij_utils::distribution::builtin_component_descriptor(&name) {
        return Ok(descriptor);
    }
    Ok(match name.as_str() {
        "bars" => bars::component_descriptor(),
        "strider" => strider::component_descriptor(),
        "session-manager" => session_manager::component_descriptor(),
        "configuration" => configuration::component_descriptor(),
        "plugin-manager" => plugin_manager::component_descriptor(),
        "about" => about::component_descriptor(),
        "multiple-select" => multiple_select::component_descriptor(),
        "layout-manager" => layout_manager::component_descriptor(),
        "prompt" => prompt::component_descriptor(),
        "context-menu" => context_menu::component_descriptor(),
        "devtools" => devtools::component_descriptor(),
        #[cfg(test)]
        "fixture-plugin-for-tests" => fixture_plugin_for_tests::component_descriptor(),
        #[cfg(test)]
        "fixture-shared-plugin-for-tests" => {
            fixture_plugin_for_tests::shared_component_descriptor()
        },
        _ => {
            return Err(anyhow!(
                "Native component '{name}' is not linked into this executable"
            ))
        },
    })
}

pub struct PluginLoader<'a> {
    loading: LoadingContext,
    senders: ThreadSenders,
    plugin_map: &'a mut PluginMap,
    connected_clients: Option<Arc<Mutex<Vec<ClientId>>>>,
}
impl<'a> PluginLoader<'a> {
    pub fn new(
        _skip_cache: bool,
        loading: LoadingContext,
        senders: ThreadSenders,
        plugin_map: &'a mut PluginMap,
        connected_clients: Arc<Mutex<Vec<ClientId>>>,
    ) -> Self {
        Self {
            loading,
            senders,
            plugin_map,
            connected_clients: Some(connected_clients),
        }
    }
    pub fn without_connected_clients(mut self) -> Self {
        self.connected_clients = None;
        self
    }
    pub fn start_plugin(&mut self) -> Result<()> {
        self.record_plugin_metadata();
        self.start_instance(false)?;
        if let Some(clients) = self.connected_clients.take() {
            let clients = clients.lock().unwrap().clone();
            let initial_client = self.loading.client_id;
            for client in clients {
                if client != initial_client {
                    self.loading.client_id = client;
                    self.start_instance(false)?;
                }
            }
        }
        Ok(())
    }
    pub fn start_shared_plugin(&mut self) -> Result<Arc<Mutex<RunningPlugin>>> {
        self.start_instance(true)
    }
    fn record_plugin_metadata(&mut self) {
        let l = &self.loading;
        self.plugin_map.insert_metadata(
            l.plugin_id,
            PluginMetadata {
                plugin_config: l.plugin_config.clone(),
                tab_index: l.tab_index,
                rows: l.size.rows,
                columns: l.size.cols,
                cwd: l.plugin_cwd.clone(),
                is_background: l.tab_index.is_none(),
            },
        );
    }
    fn environment(
        &self,
        shared: bool,
        worker: bool,
        lifetime: super::ComponentLifetime,
    ) -> Result<PluginEnv> {
        let l = &self.loading;
        for dir in [
            &l.plugin_own_data_dir,
            &l.plugin_own_cache_dir,
            &*zellij_utils::consts::ZELLIJ_TMP_DIR,
        ] {
            std::fs::create_dir_all(dir).with_context(|| {
                format!("failed to create component directory {}", dir.display())
            })?;
        }
        Ok(PluginEnv {
            lifetime,
            response: Default::default(),
            plugin_id: l.plugin_id,
            client_id: l.client_id,
            plugin: l.plugin_config.clone(),
            permissions: Arc::new(Mutex::new(None)),
            senders: self.senders.clone(),
            plugin_own_data_dir: l.plugin_own_data_dir.clone(),
            plugin_own_cache_dir: l.plugin_own_cache_dir.clone(),
            path_to_default_shell: l.path_to_default_shell.clone(),
            default_shell: l.default_shell.clone(),
            layout_dir: l.layout_dir.clone(),
            plugin_cwd: l.plugin_cwd.clone(),
            session_env_vars: l.session_env_vars.clone(),
            input_pipes_to_unblock: Arc::new(Mutex::new(HashSet::new())),
            input_pipes_to_block: Arc::new(Mutex::new(HashSet::new())),
            default_mode: l.default_mode,
            subscriptions: Arc::new(Mutex::new(HashSet::new())),
            keybinds: l.keybinds.clone(),
            intercepting_key_presses: false,
            pending_popup_size: None,
            shared: shared.then(SharedEnv::default),
            is_worker: worker,
            error_reports: Default::default(),
            api_trace: l.api_trace.clone(),
            panic_reported: Default::default(),
        })
    }
    fn start_instance(&mut self, shared: bool) -> Result<Arc<Mutex<RunningPlugin>>> {
        let descriptor = descriptor(&self.loading.plugin_config)?;
        if descriptor.shared != shared {
            return Err(anyhow!("component lifecycle kind mismatch"));
        }
        let lifetime = super::ComponentLifetime::default();
        let env = self.environment(shared, false, lifetime.clone())?;
        let subscriptions = env.subscriptions.clone();
        let blocking = env.shared.as_ref().map(|s| s.in_blocking_call.clone());
        let mut workers = HashMap::new();
        for worker in descriptor.workers {
            let running = RunningPlugin::new(
                self.environment(false, true, lifetime.clone())?,
                worker.factory,
                0,
                0,
            )?;
            workers.insert(
                worker.name.to_owned(),
                plugin_worker(RunningWorker::new(running, worker.name)),
            );
        }
        let mut running = RunningPlugin::new(
            env,
            descriptor.factory,
            self.loading.size.rows,
            self.loading.size.cols,
        )?;
        running.invoke(Callback::Load(
            self.loading
                .plugin_config
                .initial_userspace_configuration
                .inner()
                .clone(),
        ))?;
        let running = Arc::new(Mutex::new(running));
        if shared {
            self.plugin_map.insert_shared(
                self.loading.plugin_id,
                (running.clone(), subscriptions, workers),
                blocking,
            );
        } else {
            self.plugin_map.insert(
                self.loading.plugin_id,
                self.loading.client_id,
                running.clone(),
                subscriptions,
                workers,
            );
        }
        Ok(running)
    }
}

pub fn config_from_run(run: &zellij_utils::input::layout::RunPlugin) -> Option<PluginConfig> {
    #[cfg(test)]
    if let RunPluginLocation::Zellij(tag) = &run.location {
        if matches!(
            tag.to_string().as_str(),
            "fixture-plugin-for-tests" | "fixture-shared-plugin-for-tests"
        ) {
            return Some(PluginConfig {
                path: std::path::PathBuf::from(tag.to_string()),
                location: run.location.clone(),
                _allow_exec_host_cmd: run._allow_exec_host_cmd,
                initial_userspace_configuration: run.configuration.clone(),
                initial_cwd: run.initial_cwd.clone(),
            });
        }
    }
    PluginConfig::from_run_plugin(run)
}

#[cfg(test)]
mod native_registry_tests {
    use super::*;
    use zellij_utils::input::layout::RunPlugin;

    #[test]
    fn every_stock_component_has_an_owned_native_factory() {
        for name in zellij_utils::distribution::ZELLIJ_BUILTIN_PLUGIN_NAMES {
            let run = RunPlugin::from_url(&format!("zellij:{name}")).unwrap();
            let config = config_from_run(&run).expect("stock component is registered");
            let descriptor = descriptor(&config).expect("stock component links a native factory");
            assert_eq!(descriptor.shared, *name == "bars", "{name} lifecycle");
            let actor = zellij_tile::native::Actor::new(descriptor.factory).unwrap();
            drop(actor);
        }
    }
}
