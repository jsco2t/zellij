//! Wire messages exchanged by outbound remote clients with an external server.
//! Presentation-only replies are decoded opaquely and ignored by terminal clients.

use serde::{Deserialize, Serialize};
use zellij_utils::{
    data::{HostTerminalThemeMode, KeyWithModifier},
    input::mouse::MouseEvent,
    ipc::ExitReason,
    pane_size::Size,
};

#[derive(Serialize, Deserialize, Debug, Clone)]

pub struct ClientToServerControlMessage {
    pub web_client_id: String,
    pub payload: ClientToServerControlPayload,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type")]
pub enum ClientToServerControlPayload {
    TerminalResize(Size),
    TerminalMetrics(TerminalMetricsPayload),
    NestedSessionFrameFromHost {
        payload_bytes: Vec<u8>,
    },
    RenderFrameAck {
        seq: u64,
    },
    ForwardedReplyFromHost {
        token: u32,
        reply_bytes: Vec<u8>,
    },
    Key {
        key: KeyWithModifier,
        raw_bytes: Vec<u8>,
        is_kitty_keyboard_protocol: bool,
    },
    Mouse {
        event: MouseEvent,
    },
    Paste {
        chars: String,
    },
    Text {
        chars: String,
    },
    Detach,
    Quit,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TerminalMetricsPayload {
    pub cell_pixel_width: usize,
    pub cell_pixel_height: usize,
    pub text_area_pixel_width: usize,
    pub text_area_pixel_height: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type")]
pub enum ServerToClientControlMessage {
    SetConfig(serde_json::Value),
    QueryTerminalSize,
    Log {
        lines: Vec<String>,
    },
    LogError {
        lines: Vec<String>,
    },
    SwitchedSession {
        new_session_name: String,
    },
    SetSoftKeyboard {
        on: bool,
    },
    MobileState {
        payload: serde_json::Value,
    },
    HostTerminalThemeChanged {
        mode: HostTerminalThemeMode,
    },
    ForwardQueryToHost {
        token: u32,
        query_bytes: Vec<u8>,
        resolve_async: bool,
    },
    Exit {
        #[serde(deserialize_with = "deserialize_remote_exit_reason")]
        reason: ExitReason,
    },
    NestedSessionFrame {
        payload_bytes: Vec<u8>,
    },
}

fn deserialize_remote_exit_reason<'de, D>(deserializer: D) -> Result<ExitReason, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let reason = serde_json::Value::deserialize(deserializer)?;
    // Older external servers use this unit variant when a session forbids remote access.
    if reason.as_str() == Some("WebClientsForbidden") {
        return Ok(ExitReason::Error(
            "Remote access to this session is not allowed.".to_owned(),
        ));
    }
    serde_json::from_value(reason).map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_external_exit_reasons_keep_their_wire_meaning() {
        let cases = [
            (r#""Normal""#, ExitReason::Normal),
            (r#""NormalDetached""#, ExitReason::NormalDetached),
            (r#""ForceDetached""#, ExitReason::ForceDetached),
            (r#""CannotAttach""#, ExitReason::CannotAttach),
            (r#""Disconnect""#, ExitReason::Disconnect),
            (r#""KickedByHost""#, ExitReason::KickedByHost),
            (r#"{"CustomExitStatus":9}"#, ExitReason::CustomExitStatus(9)),
            (
                r#"{"Error":"external failure"}"#,
                ExitReason::Error("external failure".to_owned()),
            ),
        ];
        for (wire_reason, expected) in cases {
            let wire = format!(r#"{{"type":"Exit","reason":{wire_reason}}}"#);
            let decoded: ServerToClientControlMessage = serde_json::from_str(&wire).unwrap();
            let ServerToClientControlMessage::Exit { reason } = decoded else {
                panic!("the peer sent an exit message");
            };
            assert_eq!(reason, expected, "{wire}");
            assert_eq!(
                serde_json::to_value(ServerToClientControlMessage::Exit { reason }).unwrap(),
                serde_json::from_str::<serde_json::Value>(&wire).unwrap(),
            );
        }
    }

    #[test]
    fn unknown_or_malformed_external_exit_reasons_are_rejected() {
        for wire in [
            r#"{"type":"Exit","reason":"UnknownExit"}"#,
            r#"{"type":"Exit","reason":false}"#,
            r#"{"type":"Exit","reason":{"CustomExitStatus":"9"}}"#,
        ] {
            assert!(
                serde_json::from_str::<ServerToClientControlMessage>(wire).is_err(),
                "{wire}"
            );
        }
    }
}
