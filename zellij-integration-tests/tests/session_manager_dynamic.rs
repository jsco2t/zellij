#![cfg(unix)]

use std::cell::RefCell;
use std::collections::BTreeSet;
use zellij_integration_tests::attention::{program_status, wait_for_counted};
use zellij_integration_tests::inbox::{shows_inbox, ATTENTION_CONFIG, SESSIONS_HELP};
use zellij_integration_tests::{keys, GridSnapshot, LayoutInfo, Size, TestRunner, TestSession};

const SIZE: Size = Size {
    cols: 140,
    rows: 44,
};
const AGENT_LAYOUT: &str = r#"
layout {
    tab name="agent-tab" {
        pane name="agent-pane" focus=true;
    }
}
"#;
const VIEWER_LAYOUT: &str = r#"
layout {
    tab name="viewer-tab" {
        pane name="viewer-shell" focus=true;
    }
}
"#;
const FRAMES: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏|/-\\";

fn validate(layout: &str) {
    zellij_utils::input::layout::Layout::from_kdl(
        layout,
        Some("dynamic session manager fixture".into()),
        None,
        None,
    )
    .expect("manager animation fixtures must parse without a default-layout fallback");
}

fn tree_marker(grid: &GridSnapshot, label: &str) -> Option<char> {
    // The existing manager splits its tree and live preview across the pane.
    // Inspect only the tree, so a preview title can never satisfy this assertion.
    grid.lines().iter().find_map(|line| {
        let tree: String = line.chars().take(SIZE.cols / 2).collect();
        let label_start = tree.find(label)?;
        tree[..label_start]
            .chars()
            .rev()
            .find(|c| !c.is_whitespace())
            .filter(|c| FRAMES.contains(*c))
    })
}

fn assert_animates_without_source_updates(viewer: &TestSession, label: &str) {
    let frames = RefCell::new(BTreeSet::new());
    viewer.wait_until(
        "three distinct owned manager tree frames without source updates",
        |grid| {
            if let Some(frame) = tree_marker(grid, label) {
                frames.borrow_mut().insert(frame);
            }
            frames.borrow().len() >= 3
        },
    );
}

#[test]
fn existing_manager_tree_animates_a_background_working_pane_without_source_updates() {
    validate(AGENT_LAYOUT);
    validate(VIEWER_LAYOUT);
    let background = TestRunner::new(SIZE)
        .with_config(ATTENTION_CONFIG)
        .with_layout(LayoutInfo::Stringified(AGENT_LAYOUT.into()))
        .skip_concurrency_slot()
        .start_in_background();
    let agent = background.expect_pty_spawn();
    agent.disable_echo();
    agent.output(b"AGENT-ALIVE");
    agent.output(&program_status("state=working"));
    wait_for_counted(background.session_name(), 1);

    let mut viewer = TestRunner::new(SIZE)
        .with_config(ATTENTION_CONFIG)
        .with_layout(LayoutInfo::Stringified(VIEWER_LAYOUT.into()))
        .start();
    let shell = viewer.expect_pty_spawn();
    shell.disable_echo();
    shell.output(b"VIEWER-READY");
    viewer.wait_until("validated viewer layout is drawn", |grid| {
        grid.contains("VIEWER-READY")
    });
    viewer.send_stdin(&keys::INBOX_KEY);
    viewer.wait_until("the existing full manager opens", |grid| {
        grid.contains("Sessions (") && (grid.contains(SESSIONS_HELP) || shows_inbox(grid))
    });
    // The initial auto view can change when the first attention update arrives.
    // A real help-key round trip settles user choice before selecting Sessions.
    viewer.send_stdin(&keys::F1);
    viewer.wait_until("the manager accepts the help key", |grid| {
        grid.contains("All keys")
    });
    viewer.send_stdin(&keys::ESC);
    let settled = viewer.wait_until("the manager returns to its settled browser", |grid| {
        !grid.contains("All keys") && (grid.contains(SESSIONS_HELP) || shows_inbox(grid))
    });
    if !settled.contains(SESSIONS_HELP) {
        viewer.send_stdin(&keys::TAB);
    }
    viewer.wait_until(
        "the manager sessions tree lists the background session",
        |grid| grid.contains(SESSIONS_HELP) && grid.contains(background.session_name()),
    );
    // Search isolates the background session, then use the manager's real tree
    // expansion controls to reveal its tab and terminal pane.
    viewer.send_stdin(background.session_name().as_bytes());
    viewer.send_stdin(b"\x1b[H");
    viewer.send_stdin(&keys::RIGHT);
    viewer.wait_until("the background session expands to its real tab", |grid| {
        tree_marker(grid, "agent-tab").is_some()
    });
    viewer.send_stdin(&keys::DOWN);
    viewer.send_stdin(&keys::RIGHT);
    let shown = viewer.wait_until("the working pane is in the manager tree", |grid| {
        tree_marker(grid, "agent-pane").is_some()
    });
    assert!(shown.contains(SESSIONS_HELP), "{}", shown.text);
    // There are no more PTY writes, status changes, title updates, or input
    // events between this point and the three distinct animation frames.
    assert_animates_without_source_updates(&viewer, "agent-pane");
    viewer.quit();
    let mut cleanup = background.attach(SIZE);
    cleanup.wait_until("the viewer did not close the working source pane", |grid| {
        grid.contains("AGENT-ALIVE")
    });
    cleanup.quit();
}
