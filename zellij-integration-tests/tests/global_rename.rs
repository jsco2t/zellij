#![cfg(unix)]

use std::time::Duration;
use zellij_integration_tests::{
    keys, FakePtyHandle, GridSnapshot, LayoutInfo, Size, TestRunner, TestSession,
};
use zellij_utils::{data::InputMode, input::actions::Action};

const SIDEBAR: &str = r#"layout {
    default_tab_template {
        pane split_direction="vertical" {
            pane size=22 borderless=true {
                plugin location="zellij:bars" { role "sidebar"; }
            }
            children
        }
    }
    tab name="work" { pane name="shell-one" focus=true; }
}"#;

fn start(layout: &str, config: &str, cols: usize) -> (TestSession, FakePtyHandle) {
    zellij_utils::input::layout::Layout::from_layout_info(
        &None,
        LayoutInfo::Stringified(layout.to_owned()),
    )
    .expect("global rename layout fixture must parse");
    let session = TestRunner::new(Size { cols, rows: 24 })
        .with_config(config)
        .with_config(
            r#"keybinds {
 renamepane {
  bind "Ctrl c" { UndoRenamePane; SwitchToMode "Normal"; }
 }
 renametab {
  bind "Ctrl c" { UndoRenameTab; SwitchToMode "Normal"; }
 }
 renamesession {
  bind "Ctrl c" { UndoRenameSession; SwitchToMode "Normal"; }
 }
}"#,
        )
        .with_layout(LayoutInfo::Stringified(layout.to_owned()))
        .start();
    let terminal = session.expect_pty_spawn();
    terminal.disable_echo();
    terminal.output(b"CONTENT READY");
    session.wait_until("content ready", |g| g.contains("CONTENT READY"));
    assert_eq!(
        tabs(&session)[0]["name"],
        "work",
        "requested layout must be active"
    );
    (session, terminal)
}
fn has_cue_text(grid: &GridSnapshot, text: &str) -> bool {
    fn normalized(text: &str) -> String {
        text.chars()
            .filter(|c| !c.is_whitespace() && !('\u{2500}'..='\u{257f}').contains(c))
            .collect()
    }
    normalized(&grid.text).contains(&normalized(text))
}
fn collapse_in_content(session: &TestSession, terminal: &FakePtyHandle, columns: usize) {
    session.wait_until("expanded sidebar is initialized before collapse", |g| {
        g.contains("Inbox") && g.contains("shell-one")
    });
    let initial = panes(session);
    let sidebar_id = initial
        .as_array()
        .unwrap()
        .iter()
        .find(|p| {
            p["is_plugin"] == true
                && p["is_suppressed"] == false
                && p["pane_x"] == 0
                && p["pane_y"] == 0
        })
        .unwrap()["id"]
        .clone();
    let width = panes(session)
        .as_array()
        .unwrap()
        .iter()
        .find(|p| {
            p["is_plugin"] == true
                && p["is_suppressed"] == false
                && p["pane_x"] == 0
                && p["pane_y"] == 0
        })
        .unwrap()["pane_columns"]
        .as_u64()
        .unwrap();
    if width != 4 {
        session.main_client().send_action(Action::MoveFocus {
            direction: zellij_utils::data::Direction::Left,
        });
        session.wait_until("sidebar takes focus for real collapse", |g| {
            g.cursor.is_none()
        });
        session.send_stdin(&keys::TAB);
        terminal.wait_for_size("real sidebar collapse returns columns", |cols, _| {
            usize::from(cols) == columns - 4
        });
    }
    session.main_client().send_action(Action::MoveFocus {
        direction: zellij_utils::data::Direction::Right,
    });
    session.wait_until("content owns focus after collapse", |g| g.cursor.is_some());
    session.wait_until("collapsed Normal rail is visibly present", |g| {
        g.lines()
            .first()
            .is_some_and(|line| line.starts_with("[N]│"))
    });
    let after = panes(session);
    assert_eq!(
        after
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["is_plugin"] == true && p["id"] == sidebar_id)
            .unwrap()["pane_columns"],
        4,
        "sidebar inventory={after}, screen={}",
        session.snapshot().text
    );
}
fn begin(session: &TestSession, mode: InputMode) {
    let client = session.main_client();
    client.send_action(Action::SwitchToMode { input_mode: mode });
    client.send_action(match mode {
        InputMode::RenameTab => Action::TabNameInput { input: vec![0] },
        InputMode::RenamePane => Action::PaneNameInput { input: vec![0] },
        InputMode::RenameSession => Action::SessionNameInput { input: vec![0] },
        _ => unreachable!(),
    });
}
fn inventory(session: &TestSession, action: Action) -> serde_json::Value {
    use zellij_utils::{
        ipc::{ClientToServerMsg, ServerToClientMsg},
        session_link::SessionLink,
    };
    let mut link = SessionLink::open_path(&zellij_utils::consts::session_id_socket_path(
        &session.session_id(),
    ))
    .unwrap();
    link.send(ClientToServerMsg::Action {
        action,
        terminal_id: None,
        client_id: None,
        is_cli_client: true,
    })
    .unwrap();
    let mut output = vec![];
    loop {
        match link.recv(Duration::from_secs(2)).unwrap() {
            ServerToClientMsg::Log { lines } => output.extend(lines),
            ServerToClientMsg::UnblockInputThread => break,
            ServerToClientMsg::LogError { lines } => panic!("{lines:?}"),
            _ => {},
        }
    }
    link.send(ClientToServerMsg::ClientExited).unwrap();
    serde_json::from_str(&output.join("\n")).unwrap()
}
fn tabs(session: &TestSession) -> serde_json::Value {
    inventory(
        session,
        Action::ListTabs {
            show_state: false,
            show_dimensions: false,
            show_panes: false,
            show_layout: false,
            show_all: true,
            output_json: true,
        },
    )
}
fn panes(session: &TestSession) -> serde_json::Value {
    inventory(
        session,
        Action::ListPanes {
            show_tab: false,
            show_command: false,
            show_state: false,
            show_geometry: false,
            show_all: true,
            output_json: true,
        },
    )
}

#[test]
fn global_rename_modes_show_empty_type_delete_and_commit_without_persisting_the_cue() {
    for (mode, kind) in [
        (InputMode::RenameTab, "tab"),
        (InputMode::RenamePane, "pane"),
        (InputMode::RenameSession, "session"),
    ] {
        let (mut session, _) = start(SIDEBAR, "", 120);
        begin(&session, mode);
        session.wait_until("target identified with empty draft", |g| {
            g.contains(match kind {
                "tab" => "Rename tab #",
                "pane" => "Rename pane terminal_",
                _ => "Rename session ",
            }) && has_cue_text(g, "Enter name...")
        });
        session.send_stdin("計画".as_bytes());
        session.wait_until("Unicode proposed name visible", |g| {
            g.contains("計画") && g.contains(&format!("Rename {kind}"))
        });
        session.send_stdin(b"\x7f\x7f");
        session.wait_until("deleting restores prompt", |g| {
            has_cue_text(g, "Enter name...")
        });
        session.send_stdin(b"committed-name");
        session.wait_until("the complete commit draft is rendered", |g| {
            g.contains(&format!("Rename {kind}")) && has_cue_text(g, "committed-name")
        });
        session.send_stdin(&keys::ENTER);
        session.wait_until("commit removes editing cue", |g| {
            !g.contains(&format!("Rename {kind}"))
        });
        if kind == "tab" {
            zellij_integration_tests::wait_for("the tab commit reaches inventory", || {
                tabs(&session)[0]["name"] == "committed-name"
            });
            assert_eq!(tabs(&session)[0]["name"], "committed-name");
        }
        if kind == "pane" {
            zellij_integration_tests::wait_for("the pane commit reaches inventory", || {
                panes(&session).to_string().contains("committed-name")
            });
            assert!(panes(&session).to_string().contains("committed-name"));
            assert!(!panes(&session).to_string().contains("Enter name"));
        }
        if kind == "session" {
            zellij_integration_tests::wait_for("the session commit reaches its index", || {
                zellij_utils::sessions::resolve_session_socket_path("committed-name").is_some()
            });
            assert!(
                zellij_utils::sessions::resolve_session_socket_path("committed-name").is_some()
            );
        }
        session.quit();
    }
}

#[test]
fn collapsed_frame_free_sidebar_keeps_client_owned_cue_and_cancellation() {
    let layout = SIDEBAR.to_owned();
    let (mut session, terminal) = start(&layout, "pane_frames false", 80);
    collapse_in_content(&session, &terminal, 80);
    let peer = session.attach_client(Size { cols: 80, rows: 24 });
    peer.wait_until("peer ready", |g| g.contains("CONTENT READY"));
    for (mode, kind) in [
        (InputMode::RenamePane, "pane"),
        (InputMode::RenameTab, "tab"),
        (InputMode::RenameSession, "session"),
    ] {
        begin(&session, mode);
        session.wait_until("collapsed hidden target has full cue", |g| {
            g.contains(&format!("Rename {kind}")) && has_cue_text(g, "Enter name...")
        });
        assert!(!peer.snapshot().contains(&format!("Rename {kind}")));
        peer.send_stdin(b"PEER INPUT");
        terminal.wait_for_stdin("cue never takes content focus from other client", |b| {
            b.ends_with(b"PEER INPUT")
        });
        assert!(!peer.snapshot().contains(&format!("Rename {kind}")));
        session.send_stdin(b"cancel-me");
        session.wait_until("the complete cancellation draft is rendered", |g| {
            g.contains(&format!("Rename {kind}")) && has_cue_text(g, "cancel-me")
        });
        session.send_stdin(&keys::ESC);
        session.wait_until("escape closes cue", |g| {
            !g.contains(&format!("Rename {kind}"))
        });
        zellij_integration_tests::wait_for("cancellation restores authoritative names", || {
            tabs(&session)[0]["name"] == "work"
                && !panes(&session).to_string().contains("cancel-me")
        });
        assert_eq!(tabs(&session)[0]["name"], "work");
        assert!(!panes(&session).to_string().contains("cancel-me"));
        assert!(panes(&session)
            .as_array()
            .unwrap()
            .iter()
            .any(|p| { p["is_plugin"] == false && p["title"] == "shell-one" }));
    }
    peer.detach();
    session.quit();
}

#[test]
fn borderless_plugin_and_floating_terminal_explicit_targets_keep_content_focus() {
    use zellij_utils::data::PaneId;
    let layout=SIDEBAR.replace("pane name=\"shell-one\" focus=true;", "pane name=\"shell-one\" focus=true;\npane borderless=true name=\"file-browser\" {\n plugin location=\"zellij:strider\";\n}\n");
    let (mut session, terminal) = start(&layout, "pane_frames false", 100);
    session.wait_until("plugin ready", |g| g.contains("file-browser"));
    let rows = panes(&session);
    let plugin = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["is_plugin"] == true && p["title"] == "file-browser")
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    session
        .main_client()
        .send_action(Action::StartRenamePaneByPaneId {
            pane_id: PaneId::Plugin(plugin),
        });
    session.wait_until("nonfocused borderless plugin target identified", |g| {
        g.contains(&format!("plugin_{plugin}")) && has_cue_text(g, "Enter name...")
    });
    let content_id = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["is_plugin"] == false)
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    session
        .main_client()
        .send_action(Action::FocusPaneByPaneId {
            pane_id: PaneId::Terminal(content_id),
        });
    session.send_stdin("插件".as_bytes());
    session.wait_until("explicit plugin cue follows draft after focus moves", |g| {
        g.lines()
            .iter()
            .any(|line| line.contains(&format!("plugin_{plugin}")) && line.contains("插件"))
    });
    session.send_stdin(&keys::ctrl('c'));
    session.wait_until("ctrlc cancels plugin rename", |g| {
        !g.contains("Rename pane")
    });
    assert!(panes(&session)
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == plugin && p["is_plugin"] == true && p["title"] == "file-browser"));
    session.send_stdin(b"STILL CONTENT");
    terminal.wait_for_stdin("nonfocus cue preserves original content target", |b| {
        b.ends_with(b"STILL CONTENT")
    });
    session
        .main_client()
        .send_action(Action::TogglePaneEmbedOrFloating);
    session.wait_until("terminal floating", |g| g.contains("CONTENT READY"));
    begin(&session, InputMode::RenamePane);
    session.wait_until("floating pane cue", |g| {
        g.contains("Rename pane terminal_") && has_cue_text(g, "Enter name...")
    });
    session.send_stdin(b"floating-renamed");
    session.send_stdin(&keys::ENTER);
    session.wait_until("floating name committed", |g| {
        g.contains("floating-renamed") && !g.contains("Rename pane")
    });
    assert!(panes(&session)
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["title"] == "floating-renamed" && p["is_floating"] == true));
    session.quit();
}

#[test]
fn traditional_and_compact_bars_keep_existing_rename_prompts() {
    for bar in ["tab-bar", "compact-bar"] {
        let layout=format!("layout {{\n tab name=\"work\" {{\n pane size=1 borderless=true {{\n plugin location=\"{bar}\";\n }}\n pane name=\"shell-one\" focus=true;\n }}\n }}");
        let (mut session, _) = start(&layout, "", 100);
        for mode in [InputMode::RenameTab, InputMode::RenameSession] {
            begin(&session, mode);
            session.wait_until("traditional empty prompt remains", |g| {
                has_cue_text(g, "Enter name...")
            });
            session.send_stdin("計画".as_bytes());
            session.wait_until("traditional Unicode draft remains", |g| g.contains("計画"));
            session.send_stdin(&keys::ESC);
            session.wait_until("traditional cancel returns original", |g| {
                g.contains("work") && !g.contains("計画")
            });
            assert_eq!(tabs(&session)[0]["name"], "work");
        }
        session.quit();
    }
}

#[test]
fn narrow_rename_cue_survives_input_and_the_old_transient_hint_timeout() {
    let layout = SIDEBAR.to_owned();
    let (mut session, terminal) = start(&layout, "pane_frames false", 40);
    collapse_in_content(&session, &terminal, 40);
    begin(&session, InputMode::RenamePane);
    session.wait_until("narrow empty draft visible", |g| {
        has_cue_text(g, "Enter name...")
    });
    session.send_stdin("計画".as_bytes());
    session.wait_until("narrow proposed text visible", |g| g.contains("計画"));
    std::thread::sleep(Duration::from_millis(5200));
    assert!(
        session.snapshot().contains("計画"),
        "rename cue must follow edit lifecycle rather than transient hints expiry"
    );
    session.send_stdin(b"\x7f\x7f");
    session.wait_until("narrow delete restores empty cue", |g| {
        has_cue_text(g, "Enter name...")
    });
    session.send_stdin(&keys::ESC);
    session.wait_until("narrow cancellation tears down cue", |g| {
        !g.contains("Rename pane")
    });
    assert!(!panes(&session).to_string().contains("Enter name..."));
    session.quit();
}
