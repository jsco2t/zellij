#![cfg(unix)]

use zellij_integration_tests::{keys, GridSnapshot, LayoutInfo, Size, TestRunner, TestSession};
use zellij_utils::{data::InputMode, input::actions::Action};

// SessionScanState is process-global. Keep this real persisted-inventory
// regression in its own test binary and start its inventory-owning viewer first.

const SIZE: Size = Size {
    cols: 120,
    rows: 24,
};
const LAYOUT: &str = r#"
layout {
 default_tab_template {
  pane split_direction="vertical" {
   pane size=22 borderless=true {
    plugin location="zellij:bars" { role "sidebar"; }
   }
   children
  }
 }
 tab name="work" { pane name="shell-one" focus=true; }
}
"#;

#[test]
fn refreshing_persisted_peer_inventory_keeps_background_plugins_out_of_the_sidebar() {
    use zellij_utils::data::SessionInfo;

    let config = r#"
session_indicator true
disable_session_metadata false
load_plugins { "zellij:bars" { role "link"; }; }
"#;
    let peer_layout = LAYOUT.replace("shell-one", "peer-shell");
    validate(&peer_layout);
    validate(LAYOUT);
    let mut viewer = TestRunner::new(SIZE)
        .with_config(config)
        .with_layout(LayoutInfo::Stringified(LAYOUT.into()))
        .start();
    let source = viewer.expect_pty_spawn();
    source.disable_echo();
    source.output(b"VIEWER-READY");
    viewer.wait_until("the viewer is ready before the peer starts", |grid| {
        grid.contains("VIEWER-READY") && panel(grid).contains("Inbox:")
    });
    let mut peer = TestRunner::new(SIZE)
        .with_config(config)
        .with_layout(LayoutInfo::Stringified(peer_layout))
        .skip_concurrency_slot()
        .start();
    let agent = peer.expect_pty_spawn();
    agent.disable_echo();
    agent.output(b"PEER-ALIVE");
    viewer.wait_until("both real sessions are present in the sidebar", |grid| {
        grid.contains("VIEWER-READY")
            && panel(grid).contains("Inbox:")
            && panel(grid).contains("peer-shell")
            && panel(grid).contains(viewer.session_name())
    });

    let peer_id = peer.session_id();
    let metadata_path = zellij_utils::consts::session_info_cache_file_name(&peer_id);
    zellij_integration_tests::wait_for(
        "persisted peer inventory includes the hidden link plugin",
        || {
            std::fs::read_to_string(&metadata_path)
                .ok()
                .and_then(|raw| SessionInfo::from_string(&raw, viewer.session_name()).ok())
                .is_some_and(|session| {
                    session.plugins.is_empty()
                        && session.panes.panes.values().flatten().any(|pane| {
                            pane.is_plugin
                                && pane.is_suppressed
                                && pane.plugin_url.as_deref() == Some("zellij:bars")
                        })
                })
        },
    );
    focus_sidebar(&viewer);
    viewer.send_stdin(b"\x1b[H");
    let tree_text = panel(&viewer.snapshot());
    let lines: Vec<_> = tree_text.lines().collect();
    let heading = lines
        .iter()
        .position(|row| row.contains("Sessions ("))
        .unwrap();
    let target = lines
        .iter()
        .position(|row| row.contains(viewer.session_name()))
        .unwrap();
    let steps = lines[heading + 1..=target]
        .iter()
        .filter(|row| !row.trim_matches('│').trim().is_empty())
        .count();
    for _ in 0..steps {
        viewer.send_stdin(&keys::DOWN);
    }
    // Activation synchronously refreshes the full saved inventory; initial live
    // suggestions alone already omit background plugins and cannot expose this bug.
    viewer.send_stdin(&keys::ENTER);
    viewer.wait_until("activation returns to the current content pane", |grid| {
        grid.cursor.is_some() && grid.contains("VIEWER-READY")
    });
    // Focus restoration can arrive before the refreshed plugin frame. Force a
    // subsequent sidebar key/render round trip so stale initial rows cannot pass.
    focus_sidebar(&viewer);
    viewer.wait_until(
        "the activated session row is selected before Home",
        |grid| grid.cell_style(2, 3).background == grid.cell_style(2, 2).background,
    );
    viewer.send_stdin(b"\x1b[H");
    let activated = viewer.wait_until(
        "Home selection is painted after inventory refresh",
        |grid| {
            grid.cursor.is_none()
                && grid.cell_style(2, 3).background != grid.cell_style(2, 2).background
        },
    );
    let panel = panel(&activated);
    assert!(panel.contains("peer-shell"), "{panel}");
    assert!(
        !panel.contains("(.) -"),
        "hidden background plugin leaked: {panel}"
    );
    assert!(
        !panel.contains("zellij:bars"),
        "remote sidebar leaked: {panel}"
    );
    viewer.quit();
    peer.wait_until("the peer process survives inventory refresh", |grid| {
        grid.contains("PEER-ALIVE")
    });
    peer.quit();
}

fn validate(layout: &str) {
    zellij_utils::input::layout::Layout::from_kdl(
        layout,
        Some("dynamic sidebar fixture".into()),
        None,
        None,
    )
    .expect("dynamic fixtures must parse; do not fall back to the default layout");
}
fn panel(grid: &GridSnapshot) -> String {
    grid.lines()
        .iter()
        .map(|line| line.chars().take(22).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn focus_sidebar(zellij: &TestSession) {
    zellij.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    zellij.main_client().send_action(Action::MoveFocus {
        direction: zellij_utils::data::Direction::Left,
    });
    zellij.wait_until("sidebar has keyboard focus", |grid| grid.cursor.is_none());
}
