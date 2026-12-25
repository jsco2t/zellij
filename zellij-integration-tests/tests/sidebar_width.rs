#![cfg(unix)]

use std::time::Duration;
use zellij_integration_tests::{keys, FakePtyHandle, LayoutInfo, Size, TestRunner, TestSession};
use zellij_utils::{
    data::{Direction, InputMode},
    input::actions::Action,
};

fn inventory(session: &TestSession) -> Vec<serde_json::Value> {
    use zellij_utils::{
        ipc::{ClientToServerMsg, ServerToClientMsg},
        session_link::SessionLink,
    };
    let mut link = SessionLink::open_path(&zellij_utils::consts::session_id_socket_path(
        &session.session_id(),
    ))
    .unwrap();
    link.send(ClientToServerMsg::Action {
        action: Action::ListPanes {
            show_tab: false,
            show_command: false,
            show_state: false,
            show_geometry: false,
            show_all: true,
            output_json: true,
        },
        terminal_id: None,
        client_id: None,
        is_cli_client: true,
    })
    .unwrap();
    let mut lines = vec![];
    loop {
        match link.recv(Duration::from_secs(2)).unwrap() {
            ServerToClientMsg::Log { lines: output } => lines.extend(output),
            ServerToClientMsg::LogError { lines } => panic!("{lines:?}"),
            ServerToClientMsg::UnblockInputThread => break,
            _ => {},
        }
    }
    link.send(ClientToServerMsg::ClientExited).unwrap();
    serde_json::from_str(&lines.join("\n")).unwrap()
}

fn sidebars(session: &TestSession) -> Vec<serde_json::Value> {
    inventory(session)
        .into_iter()
        .filter(|p| {
            p["is_plugin"] == true
                && p["is_suppressed"] == false
                && p["pane_x"] == 0
                && p["pane_y"] == 0
                && p["pane_rows"] == 24
        })
        .collect()
}

fn geometry(
    session: &TestSession,
    terminal: &FakePtyHandle,
    columns: usize,
    width: usize,
    count: usize,
) -> Vec<serde_json::Value> {
    if width == 22 {
        session.wait_until(
            "sidebar initialized before accepting default or rejected width",
            |grid| {
                let panel = grid
                    .lines()
                    .iter()
                    .map(|line| line.chars().take(22).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n");
                panel.contains("Inbox") && panel.contains("NORMAL")
            },
        );
    }
    terminal.wait_for_size(
        "configured sidebar leaves the exact terminal remainder",
        |c, _| usize::from(c) == columns - width,
    );
    zellij_integration_tests::wait_for(
        "visible full-height sidebar panes use configured width",
        || {
            let panes = sidebars(session);
            panes.len() == count && panes.iter().all(|p| p["pane_columns"] == width)
        },
    );
    sidebars(session)
}

fn start(columns: usize, options: &str) -> (TestSession, FakePtyHandle) {
    zellij_utils::input::layout::Layout::from_layout_info(
        &None,
        LayoutInfo::BuiltIn("sidebar".into()),
    )
    .expect("the actual bundled sidebar layout must parse");
    let config = format!("pane_frames false\nplugins {{\n sidebar location=\"zellij:bars\" {{\n role \"sidebar\"\n {options}\n }}\n}}\n");
    let session = TestRunner::new(Size {
        cols: columns,
        rows: 24,
    })
    .with_config(&config)
    .with_layout(LayoutInfo::BuiltIn("sidebar".into()))
    .start();
    let terminal = session.expect_pty_spawn();
    terminal.disable_echo();
    terminal.output(b"WIDTH CONTENT");
    session.wait_until("bundled sidebar content starts", |g| {
        g.contains("WIDTH CONTENT")
    });
    (session, terminal)
}

fn focus_sidebar(session: &TestSession) {
    session.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    session.main_client().send_action(Action::MoveFocus {
        direction: Direction::Left,
    });
    session.wait_until("sidebar has keyboard focus", |g| g.cursor.is_none());
}

fn rail(session: &TestSession, width: usize) {
    session.wait_until("actual compact sidebar rail is painted", |g| {
        g.lines()
            .iter()
            .any(|line| line.chars().take(width).collect::<String>().contains("[N]"))
    });
}

#[test]
fn configured_width_applies_to_bundled_startup_and_new_tabs_without_layout_edits() {
    let (mut session, first) = start(120, "width \"30\"");
    let original = geometry(&session, &first, 120, 30, 1)[0]["id"].clone();
    session.send_stdin(&keys::ctrl('t'));
    session.send_stdin(b"n");
    let second = session.expect_pty_spawn();
    second.disable_echo();
    second.output(b"SECOND CONTENT");
    session.wait_until("new bundled sidebar tab is visible", |g| {
        g.contains("SECOND CONTENT")
    });
    let panes = geometry(&session, &second, 120, 30, 2);
    assert!(panes.iter().any(|p| p["id"] == original));
    assert_ne!(panes[0]["id"], panes[1]["id"]);
    session.quit();
}

#[test]
fn configured_width_defaults_validation_minimum_and_custom_values() {
    for (option, width) in [
        ("", 22),
        ("width \"bad\"", 22),
        ("width \"0\"", 22),
        ("width \"4\"", 22),
        ("width \"999999999999999999999999999999\"", 22),
        ("width \"5\"", 5),
        ("width \"38\"", 38),
    ] {
        let (mut session, terminal) = start(120, option);
        geometry(&session, &terminal, 120, width, 1);
        session.quit();
    }
}

#[test]
fn impossible_initial_width_keeps_bundled_geometry_and_content_usable() {
    let (mut session, terminal) = start(120, "width \"500\"");
    let initial = geometry(&session, &terminal, 120, 22, 1)[0]["id"].clone();
    session.send_stdin(b"width-probe");
    terminal.wait_for_stdin("rejected sidebar size keeps content input usable", |b| {
        b.ends_with(b"width-probe")
    });
    assert_eq!(geometry(&session, &terminal, 120, 22, 1)[0]["id"], initial);
    session.quit();
}

#[test]
fn custom_expansion_width_coexists_with_rail_width_and_automatic_collapsed_opening() {
    let (mut session, terminal) = start(120, "width \"30\"\n collapsed_width \"3\"");
    let original = geometry(&session, &terminal, 120, 30, 1)[0]["id"].clone();
    focus_sidebar(&session);
    session.send_stdin(&keys::TAB);
    assert_eq!(geometry(&session, &terminal, 120, 3, 1)[0]["id"], original);
    rail(&session, 3);
    session.send_stdin(&keys::TAB);
    assert_eq!(geometry(&session, &terminal, 120, 30, 1)[0]["id"], original);
    session.quit();

    let (mut session, terminal) = start(52, "width \"30\"\n auto_collapse_below \"80\"");
    let original = geometry(&session, &terminal, 52, 4, 1)[0]["id"].clone();
    rail(&session, 4);
    focus_sidebar(&session);
    session.send_stdin(&keys::TAB);
    assert_eq!(geometry(&session, &terminal, 52, 30, 1)[0]["id"], original);
    session.quit();
}

#[test]
fn attached_clients_share_the_configured_sidebar_geometry() {
    let (mut session, terminal) = start(120, "width \"30\"");
    let original = geometry(&session, &terminal, 120, 30, 1)[0]["id"].clone();
    let peer = session.attach_client(Size {
        cols: 120,
        rows: 24,
    });
    peer.wait_until("attached client sees content", |g| {
        g.contains("WIDTH CONTENT")
    });
    assert_eq!(geometry(&session, &terminal, 120, 30, 1)[0]["id"], original);
    focus_sidebar(&session);
    session.send_stdin(&keys::TAB);
    assert_eq!(geometry(&session, &terminal, 120, 4, 1)[0]["id"], original);
    rail(&session, 4);
    peer.wait_until("attached client sees the same applied compact rail", |g| {
        g.lines().iter().any(|line| line.starts_with("[N]"))
    });
    session.send_stdin(&keys::TAB);
    assert_eq!(geometry(&session, &terminal, 120, 30, 1)[0]["id"], original);
    // A terminal-size change can reapply the existing layout. Observe its
    // actual shared width rather than promise continuous width enforcement.
    peer.resize(Size {
        cols: 100,
        rows: 24,
    });
    let mut resized_width = 0;
    zellij_integration_tests::wait_for("resized shared geometry leaves usable content", || {
        let panes = sidebars(&session);
        let Some(pane) = panes.first().filter(|_| panes.len() == 1) else {
            return false;
        };
        let width = pane["pane_columns"].as_u64().unwrap() as usize;
        let Some((content, _)) = terminal.size() else {
            return false;
        };
        if width > 0 && width + usize::from(content) == 100 && content > 0 && pane["id"] == original
        {
            resized_width = width;
            true
        } else {
            false
        }
    });
    for client in [session.main_client(), &peer] {
        client.wait_until(
            "both clients paint the actual resized sidebar width",
            |grid| {
                grid.lines().iter().any(|line| {
                    line.starts_with('│') && line.chars().nth(resized_width - 1) == Some('│')
                })
            },
        );
    }
    session.main_client().send_action(Action::MoveFocus {
        direction: Direction::Right,
    });
    session.wait_until("content owns input after leaving resized sidebar", |grid| {
        grid.cursor.is_some()
    });
    session.send_stdin(b"resize-content-probe");
    terminal.wait_for_stdin("resized content remains usable", |b| {
        b.ends_with(b"resize-content-probe")
    });
    focus_sidebar(&session);
    session.send_stdin(&keys::TAB);
    assert_eq!(geometry(&session, &terminal, 100, 4, 1)[0]["id"], original);
    rail(&session, 4);
    session.send_stdin(&keys::TAB);
    assert_eq!(geometry(&session, &terminal, 100, 30, 1)[0]["id"], original);
    peer.detach();
    session.quit();
}
