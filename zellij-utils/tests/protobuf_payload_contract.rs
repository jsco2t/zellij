use prost::Message;
use zellij_utils::client_server_contract::client_server_contract as ipc;
use zellij_utils::plugin_api::generated_api::api::{action, event};

fn assert_wire<M: Message + Default + PartialEq + std::fmt::Debug>(message: M, bytes: &[u8]) {
    assert_eq!(message.encode_to_vec(), bytes);
    assert_eq!(M::decode(bytes).unwrap(), message);
}

#[test]
fn ipc_large_payloads_preserve_their_field_tags_and_bytes() {
    assert_wire(
        ipc::Action {
            action_type: Some(ipc::action::ActionType::NewTab(Default::default())),
        },
        &[210, 2, 0],
    );
    assert_wire(
        ipc::AppControlRequest {
            request: Some(ipc::app_control_request::Request::OpenWindow(
                Default::default(),
            )),
        },
        &[10, 0],
    );
}

#[test]
fn plugin_large_payloads_preserve_their_field_tags_and_bytes() {
    assert_wire(
        action::Action {
            name: action::ActionName::NewTab as i32,
            optional_payload: Some(action::action::OptionalPayload::NewTabPayload(
                Default::default(),
            )),
        },
        &[8, 38, 154, 3, 0],
    );
    assert_wire(
        event::Event {
            name: event::EventType::ModeUpdate as i32,
            payload: Some(event::event::Payload::ModeUpdatePayload(Default::default())),
        },
        &[18, 0],
    );
    assert_wire(
        event::ContextMenuAction {
            action: Some(event::context_menu_action::Action::Plain(Default::default())),
        },
        &[10, 0],
    );
}
