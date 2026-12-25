use zellij_utils::{
    cli::Command,
    data::ContextMenuAction,
    input::{actions::Action, options::Options},
};

#[test]
fn command_options_preserve_the_json_tag_and_payload() {
    let options = Options {
        mouse_mode: Some(false),
        default_shell: Some("/bin/contract-shell".into()),
        ..Options::default()
    };
    let payload = serde_json::to_value(&options).unwrap();
    let command = Command::Options(Box::new(options));
    let json = serde_json::to_value(&command).unwrap();
    assert_eq!(json, serde_json::json!({"Options": payload}));
    let restored: Command = serde_json::from_value(json).unwrap();
    let Command::Options(options) = restored else {
        panic!("the command tag changed")
    };
    assert_eq!(options.mouse_mode, Some(false));
    assert_eq!(
        options.default_shell.as_deref(),
        Some(std::path::Path::new("/bin/contract-shell"))
    );
}

#[test]
fn context_menu_actions_preserve_the_json_and_routing_contract() {
    let menu = ContextMenuAction::from(Action::Quit);
    let json = serde_json::to_value(&menu).unwrap();
    assert_eq!(json, serde_json::json!({"Action":"Quit"}));
    let restored: ContextMenuAction = serde_json::from_value(json).unwrap();
    assert_eq!(restored.into_action(None, None), Some(Action::Quit));
}

#[test]
fn owned_requests_do_not_inline_large_configuration_or_action_payloads() {
    assert!(
        std::mem::size_of::<Command>() <= 512,
        "command size: {}",
        std::mem::size_of::<Command>()
    );
    assert!(
        std::mem::size_of::<ContextMenuAction>() <= 128,
        "menu action size: {}",
        std::mem::size_of::<ContextMenuAction>()
    );
}

#[test]
fn desktop_status_keeps_its_json_envelope_and_payload() {
    use zellij_utils::desktop_integration::{Environment, IntegrationState, Response, Status};
    let status = Status {
        environment: Environment::default(),
        items: vec![],
        notes: vec!["keep this note".into()],
        repair: None,
        state: IntegrationState::default(),
    };
    let payload = serde_json::to_value(&status).unwrap();
    let response = Response::Status(Box::new(status.clone()));
    let json = response.to_json();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&json).unwrap(),
        serde_json::json!({"Status":payload})
    );
    assert_eq!(Response::from_json(&format!("\n{json}\n")), response);
}

#[test]
fn desktop_completion_keeps_its_full_state_json_and_roundtrip() {
    use zellij_utils::desktop_integration::{Flag, IntegrationState, Response};
    let mut state = IntegrationState {
        icons: vec!["/tmp/icon.svg".into()],
        missing_services: vec!["launcher".into()],
        ..IntegrationState::default()
    };
    state.set(Flag::SetupApproved);
    let payload = serde_json::to_value(&state).unwrap();
    let response = Response::Done(Box::new(state));
    let json = response.to_json();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&json).unwrap(),
        serde_json::json!({"Done":payload})
    );
    assert_eq!(Response::from_json(&format!("\n {json} \n")), response);
}

#[test]
fn desktop_replies_keep_completed_state_out_of_other_variants() {
    use zellij_utils::desktop_integration::Response;
    assert!(
        std::mem::size_of::<Response>() <= 256,
        "desktop response size: {}",
        std::mem::size_of::<Response>()
    );
}
