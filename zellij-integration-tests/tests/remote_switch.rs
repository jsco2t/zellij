#![cfg(unix)]

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zellij_integration_tests::inbox::{ATTENTION_CONFIG, SESSIONS_HELP};
use zellij_integration_tests::{keys, wait_for, Size, TestRunner, TestSession};
use zellij_utils::remote_http::Trust;

const SIZE: Size = Size {
    cols: 140,
    rows: 40,
};
const MACHINE: &str = "machine-B";
const HOME: &str = "A-laptop";
const REMOTE: &str = "B-main";
const OUTPUT: &str = "output from an external remote session";
const QUESTION: &str = "Continue the deploy?";
const PREVIEW: &str = "deploying to production";
const LOGIN_TOKEN: &str = "external-login-token";
const SESSION_TOKEN: &str = "external-session-token";
const REMOTE_POLLING_QUIET: Duration = Duration::from_secs(30);
static SERIAL: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Observations {
    login_requests: Vec<Value>,
    session_requests: Vec<String>,
    terminal_queries: Vec<HashMap<String, String>>,
    control_queries: Vec<HashMap<String, String>>,
    control_messages: Vec<Value>,
    terminal_input: Vec<u8>,
    attention_enabled: bool,
    mirror_input: Vec<u8>,
    failures: Vec<String>,
}

type Shared = Arc<Mutex<Observations>>;

// This fixture implements only an external peer's documented wire endpoints. It
// does not call any Tessera server, token administration or session hosting code.
struct ExternalRemote {
    url: String,
    observed: Shared,
    _runtime: tokio::runtime::Runtime,
}

fn authenticated(headers: &HeaderMap, state: &Shared) -> bool {
    let cookie = headers.get("cookie").and_then(|h| h.to_str().ok());
    let ok = cookie
        .map(|cookie| {
            cookie
                .split(';')
                .any(|pair| pair.trim() == "session_token=external-session-token")
        })
        .unwrap_or(false);
    if !ok {
        state
            .lock()
            .unwrap()
            .failures
            .push(format!("missing session cookie: {cookie:?}"));
    }
    ok
}

async fn login(State(state): State<Shared>, Json(body): Json<Value>) -> Response {
    state.lock().unwrap().login_requests.push(body.clone());
    if body["auth_token"] != LOGIN_TOKEN {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    (
        [(
            "set-cookie",
            "session_token=external-session-token; Path=/; HttpOnly",
        )],
        "{}",
    )
        .into_response()
}

async fn new_client(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if !authenticated(&headers, &state) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut observed = state.lock().unwrap();
    observed
        .session_requests
        .push(query.get("session").cloned().unwrap_or_default());
    let id = format!("external-client-{}", observed.session_requests.len());
    Json(json!({ "web_client_id": id, "is_read_only": false })).into_response()
}

async fn sessions(State(state): State<Shared>, headers: HeaderMap) -> Response {
    if !authenticated(&headers, &state) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({
        "read_only": false,
        "sessions": [{
            "name": "B-main", "web_clients_allowed": true, "tab_count": 1,
            "pane_count": 1, "connected_clients": 1, "creation_secs_ago": 0,
            "tabs": [{ "position": 0, "name": "remote tab", "active": true,
                "panes": [{ "id": 1, "title": "remote shell", "is_plugin": false,
                    "is_focused": true, "is_floating": false }] }]
        }]
    }))
    .into_response()
}

async fn attention(State(state): State<Shared>, headers: HeaderMap) -> Response {
    if !authenticated(&headers, &state) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !state.lock().unwrap().attention_enabled {
        return Json(json!({ "read_only": false, "sessions": [] })).into_response();
    }
    let item = json!({
        "pane_id": {"Terminal": 1}, "tab_id": 0, "tab_name": "remote tab", "pane_title": "remote shell",
        "attention": {"status":"NeedsYou", "source":null, "text":"Continue the deploy?",
            "detail": {"kind":null,"progress":null,"app":null,"title":null,"body":null,
                "exit_code":null,"duration_ms":null,"command":null},
            "since_ms":1,"changed_ms":1,"seen":false,"muted":null,"ignore_output":false,
            "watched":false,"from_watch":false,"remembered":null}
    });
    Json(json!({"read_only":false,"sessions":[["B-main",{
        "status":"NeedsYou", "counts":{"needs_you":1,"failed":0,"done":0,"working":0,
            "quiet":0,"new_output":0,"muted":0},"muted":false,"top":item,"items":[item]
    }]]}))
    .into_response()
}

async fn terminal(
    Path(session): Path<String>,
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !authenticated(&headers, &state) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if session != REMOTE {
        return StatusCode::NOT_FOUND.into_response();
    }
    state.lock().unwrap().terminal_queries.push(query);
    ws.on_upgrade(move |socket| terminal_socket(socket, state))
}

async fn terminal_socket(mut socket: WebSocket, state: Shared) {
    if socket
        .send(Message::Binary(
            format!("\x1b[2J\x1b[H{OUTPUT}").into_bytes().into(),
        ))
        .await
        .is_err()
    {
        return;
    }
    while let Some(Ok(message)) = socket.next().await {
        if let Message::Binary(bytes) = message {
            state
                .lock()
                .unwrap()
                .terminal_input
                .extend_from_slice(&bytes);
            // A peer may close its session at any time. The terminal client must
            // use its saved way back, including when connected a second time.
            if bytes
                .windows(b"disconnect".len())
                .any(|part| part == b"disconnect")
            {
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
            if socket.send(Message::Binary(bytes)).await.is_err() {
                return;
            }
        }
    }
}

async fn control(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !authenticated(&headers, &state) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    state.lock().unwrap().control_queries.push(query);
    ws.on_upgrade(move |mut socket| async move {
        let _ = socket
            .send(Message::Text(r#"{"type":"QueryTerminalSize"}"#.into()))
            .await;
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Text(text) = message {
                match serde_json::from_str(&text) {
                    Ok(message) => state.lock().unwrap().control_messages.push(message),
                    Err(error) => state.lock().unwrap().failures.push(error.to_string()),
                }
            }
        }
    })
}

async fn mirror(State(state): State<Shared>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !authenticated(&headers, &state) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.on_upgrade(move |mut socket| async move {
        use zellij_utils::pane_mirror::{MirrorInput, SourceMessage, ViewerMessage};
        use zellij_utils::structured_render::{FrameBuilder, WireCell};
        let Some(Ok(Message::Binary(bytes))) = socket.next().await else {
            return;
        };
        let ViewerMessage::Attach(attach) = ViewerMessage::decode(&bytes).unwrap() else {
            panic!("first mirror request must attach")
        };
        assert_eq!(attach.version, 1);
        assert_eq!(
            attach.target_pane_id,
            zellij_utils::data::PaneId::Terminal(1)
        );
        let cols = attach.viewer_size.cols.max(PREVIEW.len()).min(1000);
        let rows = attach.viewer_size.rows.clamp(1, 500);
        let attached = SourceMessage::Attached {
            version: 1,
            capabilities: vec![
                "structured-frame".to_owned(),
                "bytes".to_owned(),
                "key".to_owned(),
            ],
            pane_size: Size { cols, rows },
        };
        let _ = socket.send(Message::Binary(attached.encode().into())).await;
        let mut frame = FrameBuilder::new(cols as u16, rows as u16, 0);
        frame.set_full_repaint(true);
        frame.set_clear(true);
        let cells: Vec<_> = PREVIEW
            .chars()
            .map(|ch| WireCell {
                ch: ch as u32,
                ..Default::default()
            })
            .collect();
        frame.push_row(0, 0, &cells);
        let frame = SourceMessage::Frame {
            frame: frame.finish(),
            alternate_screen: false,
        };
        let _ = socket.send(Message::Binary(frame.encode().into())).await;
        while let Some(Ok(Message::Binary(bytes))) = socket.next().await {
            match ViewerMessage::decode(&bytes).unwrap() {
                ViewerMessage::Input(MirrorInput::Bytes(bytes) | MirrorInput::Paste(bytes)) => {
                    state.lock().unwrap().mirror_input.extend(bytes)
                },
                ViewerMessage::Input(MirrorInput::Key { raw_bytes, .. }) => {
                    state.lock().unwrap().mirror_input.extend(raw_bytes)
                },
                ViewerMessage::Detach => return,
                _ => {},
            }
        }
    })
}

impl ExternalRemote {
    fn new() -> Self {
        zellij_integration_tests::test_env::init();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let observed = Shared::default();
        let app = Router::new()
            .route("/info/version", get(|| async { "0.47.0" }))
            .route("/command/login", post(login))
            .route("/session", post(new_client))
            .route("/session-list", get(sessions))
            .route("/attention", get(attention))
            .route("/ws/terminal/{session}", get(terminal))
            .route("/ws/control", get(control))
            .route("/ws/mirror/{session}", get(mirror))
            .with_state(observed.clone());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let _guard = runtime.enter();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });
        drop(_guard);
        Self {
            url,
            observed,
            _runtime: runtime,
        }
    }

    fn save_login(&self) {
        let prepared =
            zellij_utils::remote_servers::prepare_server(&self.url, None, false).unwrap();
        zellij_utils::remote_servers::finish_server(&prepared, MACHINE, LOGIN_TOKEN, true).unwrap();
        assert_eq!(
            zellij_utils::remote_session_tokens::get_session_token(&self.url)
                .unwrap()
                .as_deref(),
            Some(SESSION_TOKEN)
        );
    }

    fn assert_no_failures(&self) {
        let failures = self.observed.lock().unwrap().failures.clone();
        assert!(failures.is_empty(), "{failures:?}");
    }
}

impl Drop for ExternalRemote {
    fn drop(&mut self) {
        let _ = zellij_utils::remote_servers::forget_server(&self.url);
    }
}

fn start_home() -> TestSession {
    let zellij = TestRunner::new(SIZE)
        .with_session_name(HOME)
        .with_config(ATTENTION_CONFIG)
        .start();
    zellij.expect_pty_spawn().output(b"$ ");
    zellij.wait_until("the home session is drawn", |grid| {
        grid.contains(&format!("Tessera ({HOME})"))
    });
    zellij
}

fn remote_key() -> String {
    format!("{MACHINE}/{REMOTE}")
}

fn show_the_sessions_list(zellij: &TestSession) {
    zellij.send_stdin(&keys::INBOX_KEY);
    let opened = zellij.wait_until("the session manager shows a tab", |grid| {
        grid.contains(SESSIONS_HELP) || grid.contains("Nothing in the inbox")
    });
    if !opened.contains(SESSIONS_HELP) {
        zellij.send_stdin(&keys::TAB);
    }
    zellij.wait_until_quiet_for_up_to(
        "the sessions list shows the external session",
        REMOTE_POLLING_QUIET,
        |grid| grid.contains("Session:") && grid.contains(&remote_key()),
    );
}

fn open_remote(zellij: &mut TestSession) {
    show_the_sessions_list(zellij);
    zellij.send_stdin(remote_key().as_bytes());
    zellij.wait_until("search finds the external session", |grid| {
        grid.contains(&format!("Session: {}", remote_key()))
    });
    zellij.send_stdin(&keys::DOWN);
    zellij.wait_until("the external session is previewed", |grid| {
        grid.contains(REMOTE)
    });
    zellij.send_stdin(&keys::ENTER);
    let target = zellij.follow_switch_with(|os, target| {
        zellij_client::start_remote_client_switch(Box::new(os), &target, None)
            .ok()
            .flatten()
    });
    assert_eq!(target.name.as_deref(), Some(REMOTE));
    assert!(target.remote_url.is_some());
    zellij.wait_until("the external terminal output is drawn", |grid| {
        grid.contains(OUTPUT)
    });
}

#[test]
fn external_session_switch_returns_home_and_can_be_opened_again() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let remote = ExternalRemote::new();
    remote.save_login();
    let mut zellij = start_home();
    open_remote(&mut zellij);
    zellij.send_stdin(b"typed at external peer");
    zellij.wait_until("the external peer echoes input", |grid| {
        grid.contains("typed at external peer")
    });
    wait_for(
        "the initial terminal resize reaches the control socket",
        || !remote.observed.lock().unwrap().control_messages.is_empty(),
    );
    zellij.send_stdin(b"disconnect");
    zellij.follow_switch_back_here();
    zellij.wait_until("the client returns home", |grid| {
        grid.contains(&format!("Tessera ({HOME})"))
    });

    zellij.send_stdin(&keys::ctrl('o'));
    zellij.wait_until("session mode offers the external session", |grid| {
        grid.contains("SESSION") && (grid.contains(REMOTE) || grid.contains("Back"))
    });
    zellij.send_stdin(&keys::TAB);
    let target = zellij.follow_switch_with(|os, target| {
        zellij_client::start_remote_client_switch(Box::new(os), &target, None)
            .ok()
            .flatten()
    });
    assert_eq!(target.name.as_deref(), Some(REMOTE));
    zellij.wait_until("the external terminal reconnects", |grid| {
        grid.contains(OUTPUT)
    });
    zellij.send_stdin(b"disconnect");
    zellij.follow_switch_back_here();
    zellij.wait_until("the reconnected client returns home", |grid| {
        grid.contains(&format!("Tessera ({HOME})"))
    });
    zellij.quit();

    let observed = remote.observed.lock().unwrap();
    assert_eq!(
        observed.login_requests,
        vec![json!({"auth_token": LOGIN_TOKEN, "remember_me": true})]
    );
    assert_eq!(observed.session_requests, vec![REMOTE, REMOTE]);
    assert_eq!(observed.terminal_queries.len(), 2);
    assert_eq!(observed.control_queries.len(), 2);
    for (index, query) in observed.terminal_queries.iter().enumerate() {
        assert_eq!(
            query.get("web_client_id"),
            Some(&format!("external-client-{}", index + 1))
        );
        assert_eq!(
            query.get("web_client_id"),
            observed.control_queries[index].get("web_client_id")
        );
        assert_eq!(query.get("rows").map(String::as_str), Some("40"));
        assert_eq!(query.get("cols").map(String::as_str), Some("140"));
        assert!(query.get("came_from").unwrap().starts_with(HOME));
    }
    assert!(observed.control_messages.iter().any(
        |message| message["payload"] == json!({"type":"TerminalResize", "rows":40, "cols":140})
    ));
    assert!(observed
        .terminal_input
        .windows(b"typed at external peer".len())
        .any(|bytes| bytes == b"typed at external peer"));
    drop(observed);
    remote.assert_no_failures();
}

#[test]
fn external_sessions_are_counted_and_the_machine_is_coloured_separately() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let remote = ExternalRemote::new();
    remote.save_login();
    let mut zellij = start_home();
    show_the_sessions_list(&zellij);
    let grid = zellij.wait_until_quiet_for_up_to(
        "local and external sessions are counted",
        REMOTE_POLLING_QUIET,
        |grid| grid.contains("Sessions (2)"),
    );
    let (column, line) = grid.position_of(&remote_key()).unwrap();
    assert_ne!(
        grid.cell_foreground(column, line),
        grid.cell_foreground(column + MACHINE.len() + 1, line)
    );
    zellij.quit();
    remote.assert_no_failures();
}

#[test]
fn remote_login_creates_both_sockets_and_saved_credentials_reconnect_without_login() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let remote = ExternalRemote::new();
    let session_url = format!("{}/{REMOTE}", remote.url);
    for token in [Some(LOGIN_TOKEN.to_owned()), None] {
        let mut sockets = zellij_client::remote_attach::attach_to_remote_session(
            remote._runtime.handle().clone(),
            &session_url,
            zellij_client::remote_attach::RemoteAttachOptions {
                token,
                remember: true,
                forget: false,
                ca_cert: None,
                insecure: false,
                prompting: zellij_client::remote_attach::Prompting::Never,
            },
            zellij_client::remote_attach::ClientDeclaration {
                size: Some(SIZE),
                ..Default::default()
            },
        )
        .unwrap();
        remote._runtime.block_on(async {
            let frame = tokio::time::timeout(Duration::from_secs(5), sockets.terminal_ws.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert!(frame
                .into_data()
                .windows(OUTPUT.len())
                .any(|part| part == OUTPUT.as_bytes()));
            sockets
                .terminal_ws
                .send(tokio_tungstenite::tungstenite::Message::Binary(
                    b"wire echo".to_vec().into(),
                ))
                .await
                .unwrap();
            let echoed = tokio::time::timeout(Duration::from_secs(5), sockets.terminal_ws.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(echoed.into_data().as_ref(), b"wire echo");
            let control = tokio::time::timeout(Duration::from_secs(5), sockets.control_ws.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(
                control.into_text().unwrap(),
                r#"{"type":"QueryTerminalSize"}"#
            );
            let _ = sockets.terminal_ws.close(None).await;
            let _ = sockets.control_ws.close(None).await;
        });
    }
    let observed = remote.observed.lock().unwrap();
    assert_eq!(observed.login_requests.len(), 1);
    assert_eq!(observed.session_requests, vec![REMOTE, REMOTE]);
    assert_eq!(observed.terminal_queries.len(), 2);
    assert_eq!(observed.control_queries.len(), 2);
    drop(observed);
    assert!(zellij_utils::remote_http::create_web_client(
        &remote.url,
        &Trust::System,
        "wrong-session-token",
        REMOTE,
        false,
        "terminal"
    )
    .is_err());
    // The final negative request intentionally lacked the accepted credential.
    assert_eq!(remote.observed.lock().unwrap().failures.len(), 1);
}

#[test]
fn external_notification_is_previewed_typed_into_and_switched_to() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let remote = ExternalRemote::new();
    remote.observed.lock().unwrap().attention_enabled = true;
    remote.save_login();
    let mut zellij = start_home();
    zellij_integration_tests::inbox::open_inbox(&zellij);
    zellij.wait_until_quiet_for_up_to(
        "the external notification and pane preview arrive",
        REMOTE_POLLING_QUIET,
        |grid| grid.contains(QUESTION) && grid.contains(PREVIEW) && grid.contains("Remote (1)"),
    );
    zellij.send_stdin(&keys::ALT_ENTER);
    zellij.wait_until("typing into the external preview", |grid| {
        grid.contains(zellij_integration_tests::inbox::TYPING_INTO)
    });
    zellij.send_stdin(b"yes");
    wait_for("typed input reaches the external mirror socket", || {
        remote
            .observed
            .lock()
            .unwrap()
            .mirror_input
            .windows(3)
            .any(|bytes| bytes == b"yes")
    });
    zellij.send_stdin(&keys::INBOX_KEY);
    zellij.wait_until("typing stops", |grid| {
        grid.contains(zellij_integration_tests::inbox::GO_KEY)
    });
    zellij.send_stdin(&keys::ENTER);
    let target = zellij.follow_switch_with(|os, target| {
        zellij_client::start_remote_client_switch(Box::new(os), &target, None)
            .ok()
            .flatten()
    });
    assert_eq!(target.name.as_deref(), Some(REMOTE));
    zellij.wait_until("the external terminal is drawn", |grid| {
        grid.contains(OUTPUT)
    });
    zellij.send_stdin(b"disconnect");
    zellij.follow_switch_back_here();
    zellij.wait_until(
        "the client returns from the external notification",
        |grid| grid.contains(&format!("Tessera ({HOME})")),
    );
    zellij.quit();
    remote.assert_no_failures();
}
