#![cfg(unix)]
use zellij_integration_tests::{keys, GridSnapshot, LayoutInfo, Size, TestRunner};
use zellij_utils::{
    data::{Direction, InputMode, SessionInfo},
    input::actions::Action,
};
const SIZE: Size = Size {
    cols: 120,
    rows: 24,
};
const LAYOUT: &str = r#"layout {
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
fn panel(grid: &GridSnapshot) -> String {
    grid.lines()
        .iter()
        .map(|l| l.chars().take(22).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn sidebar_manages_a_foreign_live_session_without_switching_the_viewer() {
    let config = "session_indicator true\ndisable_session_metadata false";
    let mut viewer = TestRunner::new(SIZE)
        .with_config(config)
        .with_layout(LayoutInfo::Stringified(LAYOUT.into()))
        .start();
    let source = viewer.expect_pty_spawn();
    source.output(b"VIEWER-READY");
    viewer.wait_until("viewer inventory owner starts first", |g| {
        g.contains("VIEWER-READY") && panel(g).contains("Inbox:")
    });
    let mut peer = TestRunner::new(SIZE)
        .with_config(config)
        .with_layout(LayoutInfo::Stringified(
            LAYOUT.replace("shell-one", "peer-shell"),
        ))
        .skip_concurrency_slot()
        .start();
    let remote = peer.expect_pty_spawn();
    remote.output(b"PEER-READY");
    let metadata = zellij_utils::consts::session_info_cache_file_name(&peer.session_id());
    zellij_integration_tests::wait_for("peer metadata publishes immutable identity", || {
        std::fs::read_to_string(&metadata)
            .ok()
            .and_then(|s| SessionInfo::from_string(&s, viewer.session_name()).ok())
            .is_some_and(|s| s.session_id.as_deref() == Some(peer.session_id().as_str()))
    });
    viewer.wait_until("viewer lists foreign content", |g| {
        panel(g).contains("peer-shell")
    });
    viewer.main_client().send_action(Action::MoveFocus {
        direction: Direction::Left,
    });
    viewer.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    viewer.wait_until("viewer sidebar focused", |g| g.cursor.is_none());
    viewer.send_stdin(b"\x1b[H");
    let tree = panel(&viewer.snapshot());
    let lines: Vec<_> = tree.lines().collect();
    let heading = lines.iter().position(|l| l.contains("Sessions (")).unwrap();
    let target = lines.iter().position(|l| l.contains("peer-shell")).unwrap();
    let steps = lines[heading + 1..=target]
        .iter()
        .filter(|l| !l.trim_matches('│').trim().is_empty())
        .count();
    for _ in 0..steps {
        viewer.send_stdin(&keys::DOWN);
    }
    viewer.send_stdin(b"r");
    viewer.wait_until("foreign pane rename prompt appears", |g| {
        g.contains("New pane name")
    });
    for _ in "peer-shell".chars() {
        viewer.send_stdin(b"\x7f");
    }
    viewer.send_stdin(b"remote-edited");
    viewer.send_stdin(&keys::ENTER);
    peer.wait_until("foreign pane renamed through sidebar", |g| {
        g.contains("remote-edited")
    });
    viewer.wait_until("viewer keeps own content after foreign rename", |g| {
        g.contains("VIEWER-READY") && panel(g).contains("remote-edited") && g.cursor.is_none()
    });
    viewer.send_stdin(&keys::UP);
    viewer.send_stdin(b"r");
    viewer.wait_until("foreign tab rename prompt appears", |g| {
        g.contains("New tab name")
    });
    for _ in "work".chars() {
        viewer.send_stdin(b"\x7f");
    }
    viewer.send_stdin(b"remote-tab");
    viewer.send_stdin(&keys::ENTER);
    peer.wait_until("foreign tab renamed through sidebar", |g| {
        panel(g).contains("remote-tab")
    });
    viewer.wait_until("viewer observes renamed foreign tab", |g| {
        panel(g).contains("remote-tab") && g.cursor.is_none()
    });
    viewer.send_stdin(&keys::UP);
    viewer.send_stdin(b"r");
    viewer.wait_until("foreign session rename prompt appears", |g| {
        g.contains("New session name")
    });
    for _ in peer.session_name().chars() {
        viewer.send_stdin(b"\x7f");
    }
    viewer.send_stdin(b"remote-renamed");
    viewer.send_stdin(&keys::ENTER);
    viewer.wait_until("viewer observes renamed foreign session", |g| {
        panel(g).contains("remote-renamed") && g.contains("VIEWER-READY") && g.cursor.is_none()
    });
    viewer.send_stdin(b"\x1b[H");
    let tree = panel(&viewer.snapshot());
    let lines: Vec<_> = tree.lines().collect();
    let heading = lines.iter().position(|l| l.contains("Sessions (")).unwrap();
    let target = lines
        .iter()
        .position(|l| l.contains("remote-renamed"))
        .unwrap();
    let steps = lines[heading + 1..=target]
        .iter()
        .filter(|l| !l.trim_matches('│').trim().is_empty())
        .count();
    for _ in 0..steps {
        viewer.send_stdin(&keys::DOWN);
    }
    viewer.send_stdin(b"c");
    let created = peer.expect_pty_spawn();
    created.output(b"FOREIGN-CREATED");
    peer.wait_until(
        "foreign tab layout is installed without moving peer focus",
        |g| {
            g.contains("PEER-READY")
                && panel(g).contains("* remote-tab")
                && panel(g).contains("Tab #2")
        },
    );
    viewer.wait_until("viewer confirms new foreign tab inventory", |g| {
        panel(g).contains("Tab #2") && g.contains("VIEWER-READY") && g.cursor.is_none()
    });
    peer.main_client().send_action(Action::GoToTab { index: 2 });
    peer.wait_until("created tab belongs to peer", |g| {
        g.contains("FOREIGN-CREATED")
    });
    assert!(viewer.snapshot().contains("VIEWER-READY"));
    viewer.quit();
    peer.quit();
}
