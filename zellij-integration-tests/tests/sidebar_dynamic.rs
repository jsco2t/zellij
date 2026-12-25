#![cfg(unix)]

use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use zellij_integration_tests::{
    keys, FakePtyHandle, GridSnapshot, LayoutInfo, Size, TestClient, TestRunner, TestSession,
};
use zellij_utils::{data::InputMode, input::actions::Action};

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
const FRAMES: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏|/-\\";

fn validate(layout: &str) {
    zellij_utils::input::layout::Layout::from_kdl(
        layout,
        Some("dynamic sidebar fixture".into()),
        None,
        None,
    )
    .expect("dynamic fixtures must parse; do not fall back to the default layout");
}
fn text(grid: &GridSnapshot) -> String {
    grid.lines()
        .iter()
        .map(|line| line.chars().take(22).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}
fn marker(grid: &GridSnapshot, label: &str) -> Option<char> {
    let panel = text(grid);
    let row = panel.lines().find(|line| line.contains(label))?;
    let start = row.find(label)?;
    row[..start].chars().find(|c| FRAMES.contains(*c))
}
fn assert_animates(zellij: &TestSession, label: &str) {
    let initial = zellij.snapshot();
    assert!(
        marker(&initial, label).is_some(),
        "working tree entry needs an owned dynamic marker: {}",
        text(&initial)
    );
    let observed = std::cell::RefCell::new(BTreeSet::new());
    zellij.wait_until(
        "three distinct working frames without more source title/status updates",
        |grid| {
            if let Some(frame) = marker(grid, label) {
                observed.borrow_mut().insert(frame);
            }
            observed.borrow().len() >= 3
        },
    );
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
fn start_view(layout: &str, size: Size) -> (TestSession, FakePtyHandle) {
    validate(layout);
    let zellij = TestRunner::new(size)
        .with_config("session_indicator true")
        .with_layout(LayoutInfo::Stringified(layout.into()))
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.disable_echo();
    terminal.output(b"$ ");
    zellij.wait_until("validated sidebar fixture is actually visible", |grid| {
        text(grid).contains("NORMAL") && text(grid).contains("Inbox:") && grid.contains("$ ")
    });
    (zellij, terminal)
}

#[test]
fn background_working_tree_markers_animate_without_agent_title_updates() {
    let remote_layout = LAYOUT
        .replace("\"work\"", "\"agent-tab\"")
        .replace("shell-one", "agent-pane");
    validate(&remote_layout);
    let background = TestRunner::new(SIZE)
        .with_config("session_indicator true")
        .with_layout(LayoutInfo::Stringified(remote_layout))
        .skip_concurrency_slot()
        .start_in_background();
    let agent = background.expect_pty_spawn();
    agent.disable_echo();
    agent.output(b"AGENT-ALIVE\x1b]7501;state=working\x1b\\");
    let (mut viewer, _) = start_view(LAYOUT, SIZE);
    viewer.wait_until(
        "agent state and target row are present before animation assertions",
        |grid| {
            let panel = text(grid);
            panel.contains("1 working") && panel.contains("agent-pane")
        },
    );
    assert_animates(&viewer, "agent-pane");
    let peer = viewer.attach_client(SIZE);
    let peer_frames = std::cell::RefCell::new(BTreeSet::new());
    peer.wait_until("attached client animates already-working rows", |grid| {
        if let Some(frame) = marker(grid, "agent-pane") {
            peer_frames.borrow_mut().insert(frame);
        }
        peer_frames.borrow().len() >= 3
    });
    focus_sidebar(&viewer);
    viewer.send_stdin(&keys::TAB);
    let compact_frames = std::cell::RefCell::new(BTreeSet::new());
    viewer.wait_until(
        "collapsed rail animates a working session without new metadata",
        |grid| {
            let rail: Vec<_> = grid
                .lines()
                .iter()
                .map(|line| line.chars().take(4).collect::<String>())
                .collect();
            if !rail.first().is_some_and(|row| row.contains("[N]")) {
                return false;
            }
            for row in rail.iter().skip(4) {
                for frame in row.chars().filter(|c| FRAMES.contains(*c)) {
                    compact_frames.borrow_mut().insert(frame);
                }
            }
            compact_frames.borrow().len() >= 3
        },
    );
    viewer.send_stdin(&keys::TAB);
    viewer.wait_until("expanded tree returns", |grid| {
        text(grid).contains("agent-pane")
    });
    assert_animates(&viewer, "agent-pane");
    agent.output(b"\x1b]7501;state=blocked:kind=question\x1b\\");
    viewer.wait_until(
        "blocked agent uses urgency instead of a working spinner",
        |grid| {
            let panel = text(grid);
            panel.contains("0 working")
                && panel
                    .lines()
                    .any(|row| row.contains("agent-pane") && row.contains('!'))
                && marker(grid, "agent-pane").is_none()
        },
    );
    viewer.quit();
    peer.wait_for_client_to_exit();
    let mut cleanup = background.attach(SIZE);
    cleanup.wait_until("agent survives viewer closing", |grid| {
        grid.contains("AGENT-ALIVE")
    });
    cleanup.quit();
}

#[test]
fn switching_through_the_sidebar_preserves_the_working_source_and_keeps_animation() {
    let remote_layout = LAYOUT
        .replace("\"work\"", "\"agent-tab\"")
        .replace("shell-one", "agent-pane");
    validate(&remote_layout);
    let background = TestRunner::new(SIZE)
        .with_config("session_indicator true")
        .with_layout(LayoutInfo::Stringified(remote_layout))
        .skip_concurrency_slot()
        .start_in_background();
    let target = background.expect_pty_spawn();
    target.disable_echo();
    target.output(b"TARGET-ALIVE\x1b]7501;state=working\x1b\\");
    let (mut viewer, source) = start_view(LAYOUT, SIZE);
    source.output(b"SOURCE-ALIVE\x1b]7501;state=working\x1b\\");
    let grid = viewer.wait_until("both agents and target branch are visible", |grid| {
        text(grid).contains("2 working") && text(grid).contains("agent-pane")
    });
    assert_animates(&viewer, "agent-pane");
    let panel = text(&grid);
    let lines: Vec<_> = panel.lines().collect();
    let target_row = lines
        .iter()
        .position(|row| row.contains("agent-pane"))
        .unwrap();
    let heading = lines
        .iter()
        .position(|row| row.contains("Sessions ("))
        .unwrap();
    let steps = lines[heading + 1..=target_row]
        .iter()
        .filter(|line| !line.trim_matches('│').trim().is_empty())
        .count();
    focus_sidebar(&viewer);
    viewer.send_stdin(b"\x1b[H");
    for _ in 0..steps {
        viewer.send_stdin(&keys::DOWN);
    }
    viewer.send_stdin(&keys::ENTER);
    let (destination, previous) = viewer.follow_switch_into(background);
    assert_eq!(destination.pane_id, Some((target.terminal_id(), false)));
    viewer.wait_until(
        "working target and sidebar survive actual session switching",
        |grid| {
            grid.contains("TARGET-ALIVE")
                && text(grid).contains("NORMAL")
                && text(grid).contains("agent-pane")
        },
    );
    assert_animates(&viewer, "agent-pane");
    let mut source_client = previous.attach(SIZE);
    source.output(b"SOURCE-AGENT-STILL-ALIVE");
    source_client.wait_until("source session and its agent remain alive", |grid| {
        grid.contains("SOURCE-AGENT-STILL-ALIVE")
    });
    source_client.quit();
    viewer.quit();
}

#[test]
fn working_animation_keeps_large_tree_navigation_below_fifty_ms_p95() {
    use zellij_integration_tests::{client_screen::build_terminal_pane, HostTerminal};
    let tabs=(0..12).map(|tab|format!("tab name=\"work-{tab}\" {{ pane split_direction=\"horizontal\" {{ pane name=\"shell-one-{tab}\" focus=true; pane name=\"other-{tab}-1\"; pane name=\"other-{tab}-2\"; }}; }}\n")).collect::<String>();
    let layout = LAYOUT.replace(
        "tab name=\"work\" { pane name=\"shell-one\" focus=true; }",
        &tabs,
    );
    validate(&layout);
    let size = Size {
        cols: 256,
        rows: 66,
    };
    let (tx, rx) = crossbeam::channel::unbounded();
    let mut viewer = TestRunner::new(size)
        .with_config("session_indicator true")
        .with_layout(LayoutInfo::Stringified(layout))
        .with_stdout_tap(tx)
        .with_host_terminal(HostTerminal::Basic)
        .start();
    let first = viewer.expect_pty_spawn();
    first.disable_echo();
    first.output(b"$ \x1b]7501;state=working\x1b\\");
    viewer.wait_until(
        "large hierarchy and working status ready before timing",
        |grid| {
            text(grid).contains("NORMAL")
                && text(grid).contains("1 working")
                && text(grid).contains("shell-one-0")
        },
    );
    assert_animates(&viewer, "shell-one-0");
    focus_sidebar(&viewer);
    let mut display = build_terminal_pane(size);
    let mut parser = zellij_server::vt_parser::Parser::new();
    for bytes in rx.try_iter() {
        parser.feed(&mut display.grid, &bytes);
    }
    let mut timings = Vec::new();
    for index in 0..64 {
        let before = display.read_buffer_as_lines()[3][2].styles.clone();
        let started = Instant::now();
        viewer.send_stdin(if index % 2 == 0 {
            &keys::DOWN
        } else {
            &keys::UP
        });
        loop {
            let remaining = Duration::from_secs(3)
                .checked_sub(started.elapsed())
                .expect(
                    "selection feedback deadline exceeded while animation keeps producing output",
                );
            let bytes = rx
                .recv_timeout(remaining)
                .expect("selection feedback while spinner runs");
            parser.feed(&mut display.grid, &bytes);
            if display.read_buffer_as_lines()[3][2].styles != before {
                timings.push(started.elapsed());
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(33).saturating_sub(started.elapsed()));
    }
    assert_animates(&viewer, "shell-one-0");
    viewer.quit();
    timings.sort();
    let p95 = timings[(timings.len() - 1) * 95 / 100];
    eprintln!(
        "animated long-tree arrow samples={} median={:?} p95={p95:?} max={:?}",
        timings.len(),
        timings[timings.len() / 2],
        timings.last().unwrap()
    );
    assert!(
        p95 < Duration::from_millis(50),
        "animation regressed navigation: {p95:?}"
    );
}

fn assert_client_animates(client: &TestClient, label: &str) {
    let observed = std::cell::RefCell::new(BTreeSet::new());
    client.wait_until(
        "three visible working frames during performance setup",
        |grid| {
            if let Some(frame) = marker(grid, label) {
                observed.borrow_mut().insert(frame);
            }
            observed.borrow().len() >= 3
        },
    );
}

fn measure_client_navigation(client: &TestClient, size: Size, label: &str, phase: &str) {
    use zellij_integration_tests::client_screen::build_terminal_pane;

    client.wait_until(
        "client has rendered its sidebar before receiving input",
        |grid| text(grid).contains("Inbox:") && marker(grid, label).is_some(),
    );
    client.send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    client.send_action(Action::MoveFocus {
        direction: zellij_utils::data::Direction::Left,
    });
    client.wait_until("sidebar has focus before selecting Inbox", |grid| {
        grid.cursor.is_none() && text(grid).contains("NORMAL")
    });
    client.send_stdin(b"\x1b[H");
    client.wait_until("focused sidebar starts timing on its Inbox row", |grid| {
        grid.cursor.is_none()
            && text(grid).contains("NORMAL")
            && grid.cell_style(2, 3).background != grid.cell_style(2, 2).background
    });
    assert_client_animates(client, label);

    let (tx, rx) = crossbeam::channel::unbounded();
    client.set_stdout_tap(tx);
    let mut display = build_terminal_pane(size);
    let mut parser = zellij_server::vt_parser::Parser::new();
    // Replay the existing screen once outside the measurement. Later feedback is
    // parsed incrementally, so attach/switch history cannot inflate key latency.
    parser.feed(&mut display.grid, &client.raw_bytes());
    let mut timings = Vec::new();
    for index in 0..64 {
        for bytes in rx.try_iter() {
            parser.feed(&mut display.grid, &bytes);
        }
        let before = display.read_buffer_as_lines()[3][2].styles.clone();
        let started = Instant::now();
        client.send_stdin(if index % 2 == 0 {
            &keys::DOWN
        } else {
            &keys::UP
        });
        loop {
            let remaining = Duration::from_secs(3)
                .checked_sub(started.elapsed())
                .expect("selection feedback exceeded its absolute deadline");
            let bytes = rx
                .recv_timeout(remaining)
                .expect("selection feedback frame");
            parser.feed(&mut display.grid, &bytes);
            if display.read_buffer_as_lines()[3][2].styles != before {
                timings.push(started.elapsed());
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(33).saturating_sub(started.elapsed()));
    }
    assert_client_animates(client, label);
    timings.sort();
    let p95 = timings[(timings.len() - 1) * 95 / 100];
    eprintln!(
        "animated {phase} arrow samples={} median={:?} p95={p95:?} max={:?}",
        timings.len(),
        timings[timings.len() / 2],
        timings.last().unwrap()
    );
    assert!(
        p95 < Duration::from_millis(50),
        "{phase} navigation p95={p95:?}"
    );
}

#[test]
fn background_animation_stays_responsive_after_switch_tabs_and_client_reattachment() {
    let size = Size {
        cols: 256,
        rows: 66,
    };
    let tabs = (0..12)
        .map(|tab| {
            format!(
                "tab name=\"work-{tab}\" {{ pane split_direction=\"horizontal\" {{ \
             pane name=\"shell-{tab}\" focus=true; pane name=\"other-{tab}-1\"; \
             pane name=\"other-{tab}-2\"; }}; }}\n"
            )
        })
        .collect::<String>();
    let layout = LAYOUT.replace(
        "tab name=\"work\" { pane name=\"shell-one\" focus=true; }",
        &tabs,
    );
    validate(&layout);
    let background = TestRunner::new(size)
        .with_config("session_indicator true")
        .with_layout(LayoutInfo::Stringified(layout.clone()))
        .skip_concurrency_slot()
        .start_in_background();
    let agent = background.expect_pty_spawn();
    agent.disable_echo();
    agent.output(b"TARGET-ALIVE\x1b]7501;state=working\x1b\\");
    let background_name = background.session_name().to_owned();
    let (mut viewer, source) = start_view(&layout, size);
    source.output(b"SOURCE-ALIVE\x1b]7501;state=working\x1b\\");
    let source_name = viewer.session_name().to_owned();
    viewer.wait_until(
        "both real sessions and working states are available",
        |grid| {
            let panel = text(grid);
            panel.contains("2 working")
                && panel.contains(&background_name)
                && panel.contains(&source_name)
                && panel.contains("work-11")
        },
    );
    measure_client_navigation(
        viewer.main_client(),
        size,
        &background_name,
        "background-long-tree",
    );

    // Activate the real background session through the sidebar's normal keys.
    let grid = viewer.snapshot();
    let panel = text(&grid);
    let lines: Vec<_> = panel.lines().collect();
    let heading = lines
        .iter()
        .position(|row| row.contains("Sessions ("))
        .unwrap();
    let target = lines
        .iter()
        .position(|row| row.contains(&background_name))
        .unwrap();
    let steps = lines[heading + 1..=target]
        .iter()
        .filter(|row| !row.trim_matches('│').trim().is_empty())
        .count();
    viewer.send_stdin(b"\x1b[H");
    for _ in 0..steps {
        viewer.send_stdin(&keys::DOWN);
    }
    viewer.send_stdin(&keys::ENTER);
    let (destination, previous) = viewer.follow_switch_into(background);
    assert_eq!(destination.pane_id, Some((agent.terminal_id(), false)));
    viewer.wait_until(
        "actual switch retains source Working and destination sidebar",
        |grid| grid.contains("TARGET-ALIVE") && text(grid).contains("2 working"),
    );
    measure_client_navigation(viewer.main_client(), size, &background_name, "after-switch");

    viewer
        .main_client()
        .send_action(Action::GoToTab { index: 2 });
    viewer.wait_until("second tab is active with its own sidebar slot", |grid| {
        text(grid)
            .lines()
            .any(|row| row.contains("work-1") && row.contains('*'))
    });
    let peer = viewer.attach_client(size);
    measure_client_navigation(&peer, size, &background_name, "second-tab-two-clients");
    peer.detach();
    let reattached = viewer.attach_client(size);
    measure_client_navigation(
        &reattached,
        size,
        &background_name,
        "reattached-two-clients",
    );
    reattached.detach();

    let mut source_client = previous.attach(size);
    source.output(b"SOURCE-AGENT-STILL-ALIVE");
    source_client.wait_until(
        "background source agent survived all timing phases",
        |grid| grid.contains("SOURCE-AGENT-STILL-ALIVE"),
    );
    source_client.quit();
    viewer.quit();
}
