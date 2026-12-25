use crate::launch::starting_folder;
use crate::launch::{configured_client, configured_target};
use crate::session::connection::{Capabilities, Geometry, Opening};
use crate::{remote, session};
use anyhow::{anyhow, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;
use zellij_client::session_resolution::{self, AttachTarget, ResolutionFailure};
use zellij_client::{first_message, ClientInfo};
use zellij_utils::cli::{AttachArgs, CliArgs, TerminalArgs};
use zellij_utils::data::ConnectToSession;
use zellij_utils::input::actions::initial_panes_from_cli;
use zellij_utils::input::options::Options as SessionOptions;
use zellij_utils::sessions::generate_unique_session_name;

pub(crate) enum Reach {
    Local(Box<ClientInfo>),
    Remote(Box<AttachArgs>),
}

pub(crate) struct Target {
    pub(crate) reach: Reach,
    pub(crate) opening: Opening,
}

pub(crate) struct Refusal {
    pub(crate) text: String,
}

impl Refusal {
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Refusal { text: text.into() }
    }
}

impl From<ResolutionFailure> for Refusal {
    fn from(failure: ResolutionFailure) -> Self {
        Refusal {
            text: failure.text(),
        }
    }
}

pub(crate) fn resolve(
    args: &TerminalArgs,
    config_options: &SessionOptions,
    capabilities: Capabilities,
) -> Result<Target, Refusal> {
    let attach = &args.attach;
    if attach.remote_url().is_some() {
        return remote::target(args, capabilities);
    }
    if args.watch {
        let info =
            session_resolution::resolve_watch(attach.session_name.clone(), config_options.clone())?;
        return Ok(Target {
            reach: Reach::Local(Box::new(info)),
            opening: Opening::Watcher,
        });
    }
    let current_dir = starting_folder(args);
    let chosen_folder = args.working_directory.as_ref().map(|_| current_dir.clone());
    let initial_panes = initial_panes_from_cli(
        attach.initial_command.clone(),
        None,
        Some(current_dir.clone()),
        current_dir,
        attach.close_on_exit,
        attach.start_suspended,
    );
    let info = if let Some(configured) = configured_target(args, config_options)? {
        configured_client(
            &configured.name,
            configured.attach,
            config_options,
            chosen_folder,
        )
        .map_err(Refusal::new)?
    } else if attach.session_name.is_none() && attach.index.is_none() {
        let Some(name) = generate_unique_session_name() else {
            return Err(Refusal::new(
                "Failed to generate a unique session name, giving up",
            ));
        };
        ClientInfo::New(name, None, chosen_folder, initial_panes)
    } else {
        let mut resolved = session_resolution::resolve_attach(
            AttachTarget::from(attach),
            config_options.clone(),
            chosen_folder.clone(),
        )?;
        if let Some(initial_panes) = initial_panes {
            resolved.client.set_initial_panes(initial_panes);
        }
        if let (Some(folder), ClientInfo::New(..)) = (chosen_folder, &resolved.client) {
            resolved.client.set_cwd(folder);
        }
        resolved.client
    };
    Ok(Target {
        reach: Reach::Local(Box::new(info)),
        opening: Opening::Participant(capabilities),
    })
}

pub(crate) fn connect(
    target: &Target,
    opts: &CliArgs,
    config_options: &SessionOptions,
    geometry: Geometry,
    focus: zellij_client::SessionFocus,
    local_config: remote::LocalConfig,
    launch_env: Option<&BTreeMap<String, String>>,
) -> Result<session::connection::Connection> {
    let info = match &target.reach {
        Reach::Local(info) => info,
        Reach::Remote(attach) => {
            let came_from =
                zellij_client::remote_attach::came_from_label(focus.switch_context.as_ref());
            return remote::connect(
                attach,
                geometry,
                local_config,
                focus.pane_id_to_focus,
                came_from,
            );
        },
    };
    let handshake = first_message(
        info,
        opts,
        config_options,
        geometry.size(),
        session::spawn::attaching_host_terminal_env(),
        focus,
    );
    let session_name = info.get_session_name().to_owned();
    let socket_path = if handshake.starts_server {
        start_server(&session_name, launch_env)?
    } else {
        session::connection::socket_path(&session_name)?
    };
    session::connection::open_at(
        &socket_path,
        &session_name,
        geometry,
        target.opening,
        handshake.message,
        handshake.starts_server,
    )
}

pub(crate) fn switch_target(
    to: &ConnectToSession,
    config_options: &SessionOptions,
    capabilities: Capabilities,
) -> Result<(Target, SessionOptions)> {
    if let Some(session_url) = to.remote_session_url() {
        let attach = AttachArgs {
            session_name: Some(session_url),
            ..AttachArgs::default()
        };
        return Ok((
            Target {
                reach: Reach::Remote(Box::new(attach)),
                opening: Opening::Participant(capabilities),
            },
            config_options.clone(),
        ));
    }
    let name = match to.name.clone() {
        Some(name) => name,
        None => generate_unique_session_name()
            .ok_or_else(|| anyhow!("Failed to generate a unique session name, giving up"))?,
    };
    let target = AttachTarget {
        session_name: Some(name),
        create: true,
        ..AttachTarget::default()
    };
    let mut resolved =
        session_resolution::resolve_attach(target, config_options.clone(), to.cwd.clone())
            .map_err(|failure| anyhow!("{}", failure.text()))?;
    if let Some(layout) = &to.layout {
        resolved.client.set_layout_info(layout.clone());
    }
    if let Some(cwd) = &to.cwd {
        resolved.client.set_cwd(cwd.clone());
    }
    Ok((
        Target {
            reach: Reach::Local(Box::new(resolved.client)),
            opening: Opening::Participant(capabilities),
        },
        resolved.config_options,
    ))
}

pub(crate) fn switch(
    to: &ConnectToSession,
    opts: &CliArgs,
    config_options: &SessionOptions,
    geometry: Geometry,
    capabilities: Capabilities,
) -> Result<session::connection::Connection> {
    let (target, resolved_options) = switch_target(to, config_options, capabilities)?;
    connect(
        &target,
        opts,
        &resolved_options,
        geometry,
        {
            let (tab_position_to_focus, pane_id_to_focus) = (to.tab_position, to.pane_id);
            zellij_client::SessionFocus {
                tab_position_to_focus,
                pane_id_to_focus,
                switch_context: to.switch_context.clone(),
            }
        },
        Default::default(),
        None,
    )
}

// Returns the new session's socket path, which is named by a freshly registered session id.
pub(crate) fn start_server(
    session_name: &str,
    launch_env: Option<&BTreeMap<String, String>>,
) -> Result<PathBuf> {
    let cwd = session::spawn::resolve_cwd(None)?;
    let program = session::spawn::resolve_program()?;
    session::spawn::prepare_socket_dir()?;
    let socket_path = session::connection::new_session_socket_path(session_name)?;
    if let Some(parent) = socket_path.parent() {
        zellij_utils::consts::prepare_private_dir(parent)
            .map_err(|e| anyhow!("failed to create {:?}: {}", parent, e))?;
    }
    let mut launch = session::spawn::server_command(program, &socket_path, session_name, &cwd);
    if let Some(launch_env) = launch_env {
        session::spawn::inherit_launcher_env(&mut launch, launch_env);
    }
    session::spawn::spawn(&launch)?;
    Ok(socket_path)
}
