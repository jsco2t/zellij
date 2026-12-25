#![cfg(unix)]

use std::time::Duration;
use zellij_integration_tests::{
    keys, FakePtyHandle, GridSnapshot, LayoutInfo, Size, TestRunner, TestSession,
};
use zellij_utils::{
    data::{Direction, InputMode},
    input::actions::Action,
};

const SIZE: Size = Size {
    cols: 120,
    rows: 24,
};

fn exact_tab_inventory(zellij: &TestSession) -> Vec<serde_json::Value> {
    use zellij_utils::{
        ipc::{ClientToServerMsg, ServerToClientMsg},
        session_link::SessionLink,
    };
    let mut link = SessionLink::open_path(&zellij_utils::consts::session_id_socket_path(
        &zellij.session_id(),
    ))
    .unwrap();
    link.send(ClientToServerMsg::Action {
        action: Action::ListTabs {
            show_state: false,
            show_dimensions: false,
            show_panes: false,
            show_layout: false,
            show_all: true,
            output_json: true,
        },
        terminal_id: None,
        client_id: None,
        is_cli_client: true,
    })
    .unwrap();
    let mut output = Vec::new();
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

fn select_session_item(zellij: &TestSession, session_name: &str, child_steps: usize) {
    let tree = sidebar_text(&zellij.snapshot(), 22);
    let rows: Vec<_> = tree.lines().collect();
    let heading = rows.iter().position(|r| r.contains("Sessions (")).unwrap();
    let target = rows.iter().position(|r| r.contains(session_name)).unwrap();
    let steps = rows[heading + 1..=target]
        .iter()
        .filter(|r| !r.trim_matches('│').trim().is_empty())
        .count()
        + child_steps;
    zellij.send_stdin(b"\x1b[H");
    for _ in 0..steps {
        zellij.send_stdin(&keys::DOWN);
    }
}

#[test]
fn sidebar_shortcuts_rename_selected_items_and_create_a_tab() {
    let (mut zellij, _) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    enter_sidebar(&zellij);
    for (steps, kind, original, replacement) in [
        (2, "tab", "work".to_owned(), "renamed-tab"),
        (3, "pane", "shell-one".to_owned(), "編集中"),
        (
            1,
            "session",
            zellij.session_name().to_owned(),
            "renamed-session",
        ),
    ] {
        select_session_item(&zellij, zellij.session_name(), steps - 1);
        zellij.send_stdin(b"r");
        zellij.wait_until("sidebar opens a visible rename editor", |grid| {
            grid.contains(&format!("New {kind} name"))
        });
        for _ in original.chars() {
            zellij.send_stdin(b"\x7f");
        }
        zellij.send_stdin(replacement.as_bytes());
        zellij.send_stdin(&keys::ENTER);
        zellij.wait_until("selected item is renamed and editor closes", |grid| {
            grid.contains(replacement) && !grid.contains(&format!("New {kind} name"))
        });
    }
    select_session_item(&zellij, "renamed-session", 0);
    zellij.send_stdin(b"c");
    let second = zellij.expect_pty_spawn();
    second.output(b"CREATED CONTENT");
    zellij.wait_until("new tab appears while sidebar retains focus", |grid| {
        grid.contains("Tab #2") && grid.cursor.is_none()
    });
    zellij.quit();
}

#[test]
fn collapsed_sidebar_rename_can_cancel_without_changing_the_name() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    enter_sidebar(&zellij);
    select_session_item(&zellij, zellij.session_name(), 1);
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size("sidebar collapses for rename", |cols, _| cols == 116);
    zellij.send_stdin(b"r");
    zellij.wait_until("collapsed sidebar has a full rename prompt", |grid| {
        grid.contains("New tab name")
    });
    zellij.send_stdin(b"cancelled");
    zellij.send_stdin(&keys::ESC);
    zellij.wait_until("cancel restores sidebar focus", |grid| {
        !grid.contains("New tab name") && grid.cursor.is_none()
    });
    zellij.send_stdin(&keys::TAB);
    zellij.wait_until("original name survives cancellation", |grid| {
        sidebar_text(grid, 22).contains("shell-one")
    });
    let tabs = exact_tab_inventory(&zellij);
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0]["name"], "work");
    zellij.quit();
}

#[test]
fn attached_client_rename_keeps_prompt_completion_and_confirmation_scoped_to_its_owner() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    let peer = zellij.attach_client(SIZE);
    peer.wait_until("attached client sees session", |g| g.contains("shell-one"));
    peer.send_action(Action::MoveFocus {
        direction: Direction::Left,
    });
    peer.send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    peer.wait_until("attached client focuses sidebar", |g| g.cursor.is_none());
    let text = sidebar_text(&peer.snapshot(), 22);
    let rows: Vec<_> = text.lines().collect();
    let heading = rows.iter().position(|r| r.contains("Sessions (")).unwrap();
    let target = rows
        .iter()
        .position(|r| r.contains(zellij.session_name()))
        .unwrap();
    let steps = rows[heading + 1..=target]
        .iter()
        .filter(|r| !r.trim_matches('│').trim().is_empty())
        .count()
        + 1;
    peer.send_stdin(b"\x1b[H");
    for _ in 0..steps {
        peer.send_stdin(&keys::DOWN);
    }
    peer.send_stdin(b"r");
    peer.wait_until("attached client's rename prompt appears", |g| {
        g.contains("New tab name")
    });
    assert!(!zellij.snapshot().contains("New tab name"));
    zellij.send_stdin(b"owner-one");
    terminal.wait_for_stdin("other client's input remains content input", |b| {
        b.ends_with(b"owner-one")
    });
    for _ in 0..4 {
        peer.send_stdin(b"\x7f");
    }
    peer.send_stdin(b"peer-renamed");
    peer.send_stdin(&keys::ENTER);
    peer.wait_until("attached client sees confirmed name", |g| {
        sidebar_text(g, 22).contains("peer-renamed") && !g.contains("New tab name")
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(6);
    while std::time::Instant::now() < deadline {
        assert!(!zellij.snapshot().contains("Could not confirm"),"another client's successful rename must not produce a confirmation failure on the creator");
        assert!(
            !peer.snapshot().contains("Could not confirm"),
            "the initiating client must receive its own acknowledgement: {}",
            peer.snapshot().text
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    peer.detach();
    zellij.quit();
}

#[test]
fn sidebar_manual_help_and_tmux_bindings_use_the_focused_context() {
    let config = r#"keybinds {
        shared {
            bind "Ctrl y" {
                MessagePlugin "sidebar" { name "toggle_tooltip"; }
            }
        }
        tmux clear-defaults=true {
            bind "r" { SwitchToMode "Normal"; }
            bind "c" { MoveFocus "Right"; SwitchToMode "Normal"; }
        }
    }"#;
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, config);
    ready(&zellij);
    enter_sidebar(&zellij);
    select_session_item(&zellij, zellij.session_name(), 0);
    zellij.send_stdin(&keys::ctrl('y'));
    zellij.wait_until(
        "manual sidebar help lists both local actions without focus",
        |grid| grid.contains("Rename") && grid.contains("Create tab") && grid.cursor.is_none(),
    );
    zellij.send_stdin(&keys::ctrl('y'));
    zellij.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Tmux,
    });
    zellij.wait_until("Tmux help replaces local sidebar help", |grid| {
        grid.contains("TMUX") && !grid.contains("Create tab in selected session")
    });
    zellij.send_stdin(b"r");
    zellij.wait_until("Tmux r returns to Normal instead of renaming", |grid| {
        sidebar_text(grid, 22).contains("NORMAL") && !grid.contains("New session name")
    });
    zellij.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Tmux,
    });
    zellij.send_stdin(b"c");
    zellij.wait_until(
        "Tmux c moves focus to content instead of creating a tab",
        |grid| grid.cursor.is_some() && sidebar_text(grid, 22).contains("NORMAL"),
    );
    zellij.send_stdin(b"rc");
    terminal.wait_for_stdin("local shortcuts do not consume content input", |bytes| {
        bytes.ends_with(b"rc")
    });
    assert_eq!(
        exact_tab_inventory(&zellij).len(),
        1,
        "Tmux c must not also create a sidebar tab"
    );
    zellij.quit();
}

#[test]
fn sidebar_last_content_exit_closes_all_clients() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    let peer = zellij.attach_client(SIZE);
    peer.wait_until("attached client sees content", |grid| {
        grid.contains("shell-one")
    });
    terminal.exit(Some(0));
    zellij_integration_tests::wait_for("last content exit closes main client", || {
        zellij.main_client().has_exited()
    });
    zellij_integration_tests::wait_for("last content exit closes attached client", || {
        peer.has_exited()
    });
    peer.wait_for_client_to_exit();
    zellij.wait_for_main_client_to_exit();
}

#[test]
fn sidebar_last_content_close_focus_and_explicit_tab_close_exit() {
    for (collapsed, close_tab, legacy) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let layout = if legacy {
            SIDEBAR_LAYOUT.replace("zellij:bars", "zellij:compact-bar")
        } else {
            SIDEBAR_LAYOUT.to_owned()
        };
        let (mut zellij, terminal) = start(&layout, "");
        ready(&zellij);
        if collapsed {
            enter_sidebar(&zellij);
            zellij.send_stdin(&keys::TAB);
            terminal.wait_for_size("sidebar collapsed before close", |cols, _| cols == 116);
            zellij.main_client().send_action(Action::MoveFocus {
                direction: Direction::Right,
            });
        }
        zellij.main_client().send_action(if close_tab {
            Action::CloseTab
        } else {
            Action::CloseFocus
        });
        zellij_integration_tests::wait_for("final close exits client", || {
            zellij.main_client().has_exited()
        });
        zellij.wait_for_main_client_to_exit();
    }
}

#[test]
fn sidebar_empty_tab_closes_and_preserves_other_content_tab() {
    let (mut zellij, first) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    zellij.send_stdin(&keys::ctrl('t'));
    zellij.send_stdin(&keys::key('n'));
    let second = zellij.expect_pty_spawn();
    second.output(b"$ SECOND");
    zellij.wait_until("second tab ready", |grid| grid.contains("SECOND"));
    second.exit(Some(0));
    zellij.wait_until("surviving first tab regains focus", |grid| {
        grid.contains("$ ") && !grid.contains("SECOND")
    });
    assert!(!zellij.main_client().has_exited());
    first.output(b"SURVIVED");
    zellij.wait_until("first content remains usable", |grid| {
        grid.contains("SURVIVED")
    });
    zellij.quit();
}

#[test]
fn sidebar_keeps_remaining_borderless_and_stacked_content() {
    for content in [
        "pane borderless=true name=\"other\"",
        "pane stacked=true { pane name=\"other\"; pane name=\"hidden\"; }",
    ] {
        let layout = SIDEBAR_LAYOUT.replace(
            "pane name=\"shell-one\" focus=true;",
            &format!("pane name=\"shell-one\" focus=true; {content};"),
        );
        let (mut zellij, first) = start(&layout, "");
        let other = zellij.expect_pty_spawn();
        other.output(b"REMAINING");
        let stacked = if content.contains("stacked") {
            let active = zellij.expect_pty_spawn();
            active.output(b"STACK ACTIVE");
            Some(active)
        } else {
            None
        };
        first.exit(Some(0));
        if let Some(active) = stacked {
            zellij.wait_until("active stack survives", |grid| {
                grid.contains("STACK ACTIVE")
            });
            active.exit(Some(0));
        }
        zellij.wait_until("remaining content stays alive", |grid| {
            grid.contains("REMAINING") && !sidebar_text(grid, 22).contains("shell-one")
        });
        assert!(!zellij.main_client().has_exited());
        zellij.quit();
    }
}

#[test]
fn sidebar_keeps_floating_content_after_last_tiled_terminal_exits() {
    let layout = SIDEBAR_LAYOUT.replace(
        "pane name=\"shell-one\" focus=true; }",
        "pane name=\"shell-one\" focus=true;\n floating_panes {\n pane name=\"floating\"\n }\n }",
    );
    let (mut zellij, first) = start(&layout, "");
    let floating = zellij.expect_pty_spawn();
    floating.output(b"FLOATING CONTENT");
    first.exit(Some(0));
    zellij.wait_until("floating content keeps tab alive", |grid| {
        grid.contains("FLOATING CONTENT") && !sidebar_text(grid, 22).contains("shell-one")
    });
    assert!(!zellij.main_client().has_exited());
    floating.exit(Some(0));
    zellij_integration_tests::wait_for("last floating content exit closes tab", || {
        zellij.main_client().has_exited()
    });
    zellij.wait_for_main_client_to_exit();
}

#[test]
fn sidebar_keeps_genuine_application_plugin_content() {
    for location in ["zellij:configuration", "sidebar"] {
        let layout = SIDEBAR_LAYOUT.replace(
            "pane name=\"shell-one\" focus=true;",
            &format!(
                "pane name=\"shell-one\" focus=true;\n pane {{\n plugin location=\"{location}\"\n }}\n"
            ),
        );
        let (mut zellij, first) = start(
            &layout,
            "plugins { sidebar location=\"zellij:configuration\"; }",
        );
        zellij.wait_until("application plugin loads", |grid| grid.contains("Settings"));
        first.exit(Some(0));
        zellij.wait_until("application plugin survives terminal exit", |grid| {
            grid.contains("unsaved change")
        });
        assert!(!zellij.main_client().has_exited());
        zellij.quit();
    }
}
const SIDEBAR_LAYOUT: &str = r#"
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

const WITH_BARS: &str = r#"
layout {
    default_tab_template {
        pane size=1 borderless=true { plugin location="tab-bar"; }
        pane split_direction="vertical" {
            pane size=22 borderless=true {
                plugin location="zellij:bars" { role "sidebar"; }
            }
            children
        }
        pane size=1 borderless=true { plugin location="status-bar"; }
    }
    tab name="work" { pane name="shell-one" focus=true; }
}
"#;

const WITH_CONTEXTUAL_HELP: &str = r#"
layout {
    default_tab_template {
        pane split_direction="vertical" {
            pane size=22 borderless=true {
                plugin location="zellij:bars" { role "sidebar"; }
            }
            children
        }
        pane size=1 borderless=true {
            plugin location="compact-bar" {
                contextual_help true
                contextual_help_delay_ms 0
            }
        }
    }
    tab name="work" { pane name="shell-one" focus=true; }
}
"#;

fn start(layout: &str, config: &str) -> (TestSession, FakePtyHandle) {
    zellij_utils::input::layout::Layout::from_kdl(
        layout,
        Some("sidebar test layout".into()),
        None,
        None,
    )
    .expect("sidebar test fixtures must parse before starting the application");
    let zellij = TestRunner::new(SIZE)
        .with_config(config)
        .with_layout(LayoutInfo::Stringified(layout.to_owned()))
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.disable_echo();
    terminal.output(b"$ ");
    zellij.wait_until("sidebar layout terminal is ready", |grid| {
        grid.contains("$ ")
    });
    (zellij, terminal)
}

fn sidebar_text(grid: &GridSnapshot, width: usize) -> String {
    grid.lines()
        .iter()
        .map(|line| line.chars().take(width).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn start_with_auto_collapse(size: Size, threshold: Option<&str>) -> (TestSession, FakePtyHandle) {
    let layout = SIDEBAR_LAYOUT.replace(
        "plugin location=\"zellij:bars\" { role \"sidebar\"; }",
        "plugin location=\"sidebar\";",
    );
    let option = threshold
        .map(|value| format!("auto_collapse_below \"{value}\";"))
        .unwrap_or_default();
    let config = format!(
        "plugins {{\n sidebar location=\"zellij:bars\" {{\n role \"sidebar\"\n {option}\n }}\n}}\n"
    );
    let zellij = TestRunner::new(size)
        .with_config(&config)
        .with_layout(LayoutInfo::Stringified(layout))
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.disable_echo();
    terminal.output(b"$ ");
    zellij.wait_until("configured sidebar terminal starts", |grid| {
        grid.contains("$ ")
    });
    (zellij, terminal)
}

#[test]
fn automatic_sidebar_collapses_narrow_startup() {
    let (mut zellij, terminal) = start_with_auto_collapse(Size { cols: 52, rows: 24 }, Some("80"));
    terminal.wait_for_size("automatic collapse reclaims terminal columns", |cols, _| {
        cols == 48
    });
    zellij.wait_until("narrow opening renders the existing compact rail", |grid| {
        sidebar_text(grid, 4).contains("[N]│") && sidebar_text(grid, 4).contains("i:")
    });
    zellij.quit();
}

#[test]
fn automatic_sidebar_preserves_wide_boundary_and_opt_out_openings() {
    for (columns, value) in [
        (120, Some("80")),
        (80, Some("80")),
        (52, None),
        (52, Some("0")),
        (52, Some("invalid")),
    ] {
        let (mut zellij, terminal) = start_with_auto_collapse(
            Size {
                cols: columns,
                rows: 24,
            },
            value,
        );
        terminal.wait_for_size(
            "nonqualifying opening retains expanded geometry",
            |cols, _| usize::from(cols) == columns - 22,
        );
        ready(&zellij);
        zellij.quit();
    }
}

#[test]
fn automatic_sidebar_applies_on_narrow_attachment_and_preserves_manual_override() {
    let (mut zellij, terminal) = start_with_auto_collapse(SIZE, Some("80"));
    ready(&zellij);
    let peer = zellij.attach_client(Size { cols: 52, rows: 24 });
    terminal.wait_for_size(
        "narrow attachment collapses shared sidebar geometry",
        |cols, _| cols == 48,
    );
    peer.wait_until("attached narrow client sees the rail", |grid| {
        sidebar_text(grid, 4).contains("[N]│")
    });
    peer.send_action(Action::MoveFocus {
        direction: Direction::Left,
    });
    peer.wait_until("peer focuses sidebar", |grid| grid.cursor.is_none());
    peer.send_stdin(&keys::TAB);
    terminal.wait_for_size(
        "manual expansion is available after auto-collapse",
        |cols, _| cols == 30,
    );
    peer.wait_until("manual expansion is drawn", |grid| {
        sidebar_text(grid, 22).contains("NORMAL")
    });
    peer.resize(Size { cols: 54, rows: 24 });
    terminal.wait_for_size(
        "subsequent narrow resize preserves manual expansion",
        |cols, _| cols == 32,
    );
    peer.wait_until("resized opening remains expanded", |grid| {
        sidebar_text(grid, 22).contains("NORMAL")
    });
    peer.send_action(Action::MoveFocus {
        direction: Direction::Left,
    });
    peer.wait_until(
        "peer focuses sidebar for manual collapse after resize",
        |grid| grid.cursor.is_none(),
    );
    peer.send_stdin(&keys::TAB);
    terminal.wait_for_size("manual collapse still works", |cols, _| cols == 50);
    zellij.kill_session();
    peer.wait_for_client_to_exit();
}

#[test]
fn automatic_sidebar_uses_opening_width_for_new_tabs_not_continuous_resize() {
    let (mut zellij, first) = start_with_auto_collapse(SIZE, Some("80"));
    ready(&zellij);
    zellij.resize(Size { cols: 52, rows: 24 });
    first.wait_for_size(
        "old opening does not automatically collapse on resize",
        |cols, _| cols == 30,
    );
    ready(&zellij);
    zellij.send_stdin(&keys::ctrl('t'));
    zellij.send_stdin(&keys::key('n'));
    let second = zellij.expect_pty_spawn();
    second.output(b"$ NEW");
    second.wait_for_size("new narrow tab opens collapsed", |cols, _| cols == 48);
    zellij.wait_until("new tab renders the compact sidebar", |grid| {
        sidebar_text(grid, 4).contains("[N]│")
    });
    zellij.quit();
}

fn ready(zellij: &TestSession) -> GridSnapshot {
    zellij.wait_until("sidebar lists its content", |grid| {
        let text = sidebar_text(grid, 22);
        text.contains("NORMAL") && text.contains("shell-one")
    })
}

fn enter_sidebar(zellij: &TestSession) {
    zellij.send_stdin(&keys::ctrl('p'));
    zellij.send_stdin(&keys::key('h'));
    zellij.wait_until("pane navigation reaches sidebar", |grid| {
        sidebar_text(grid, 22).contains("PANE") && grid.cursor.is_none()
    });
    zellij.send_stdin(&keys::ctrl('p'));
    zellij.wait_until("sidebar normal mode", |grid| {
        sidebar_text(grid, 22).contains("NORMAL") && grid.cursor.is_none()
    });
}

fn assert_terminal_focus(zellij: &TestSession, terminal: &FakePtyHandle, marker: char) {
    zellij.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    zellij.wait_until(
        "activation focuses content with a visible terminal cursor",
        |grid| grid.cursor.is_some(),
    );
    zellij.send_stdin(&keys::key(marker));
    terminal.wait_for_stdin("sidebar activation returns to the content pane", |bytes| {
        bytes.ends_with(&[marker as u8])
    });
}

#[test]
fn sidebar_runs_without_horizontal_bars_and_lists_the_content_tree() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
    let grid = ready(&zellij);
    let text = sidebar_text(&grid, 22);
    assert!(
        text.contains("NORMAL"),
        "sidebar mode is missing:\n{}",
        grid.text
    );
    assert!(text.contains("work"), "tab is missing:\n{}", grid.text);
    assert!(
        text.contains("shell-one"),
        "pane is missing:\n{}",
        grid.text
    );
    assert!(
        text.lines().next().unwrap().starts_with("┌"),
        "sidebar needs its own frame: {text}"
    );
    assert!(
        text.contains("Inbox:")
            && text.contains("working")
            && text.contains("running")
            && text.contains("Sessions (1)")
    );
    assert!(!grid.tab_bar_appears());
    assert!(!grid.status_bar_appears());
    terminal.wait_for_size("content receives the sidebar remainder", |cols, _| {
        cols == 98
    });
    zellij.quit();
}

#[test]
fn keyboard_collapse_returns_exact_columns_and_expansion_restores_them() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    terminal.wait_for_size("expanded content width", |cols, _| cols == 98);
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size(
        "collapsed sidebar gives back eighteen columns",
        |cols, _| cols == 116,
    );
    let compact = zellij.wait_until("compact bracketed mode", |grid| {
        sidebar_text(grid, 4).contains("[N]│")
    });
    let text = sidebar_text(&compact, 3);
    assert!(!text.contains("shell-one"));
    assert!(
        text.lines()
            .any(|line| line.trim() == "w1*" || line.trim() == "w1"),
        "compact tab initial and number missing:\n{text}"
    );
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size("expansion reserves twenty-two columns again", |cols, _| {
        cols == 98
    });
    ready(&zellij);
    zellij.main_client().send_action(Action::MoveFocus {
        direction: Direction::Right,
    });
    assert_terminal_focus(&zellij, &terminal, 'x');
    zellij.quit();
}

#[test]
fn enter_on_current_session_and_tab_returns_to_content_in_both_widths() {
    for compact in [false, true] {
        let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
        ready(&zellij);
        enter_sidebar(&zellij);
        if compact {
            zellij.send_stdin(&keys::TAB);
            terminal.wait_for_size("compact before selecting a session", |cols, _| cols == 116);
        }
        zellij.send_stdin(&keys::DOWN); // Inbox -> current session.
        zellij.send_stdin(&keys::ENTER);
        assert_terminal_focus(&zellij, &terminal, 's');
        zellij.main_client().send_action(Action::MoveFocus {
            direction: Direction::Left,
        });
        zellij.wait_until("tab selection has sidebar focus", |grid| {
            grid.cursor.is_none()
        });
        zellij.send_stdin(&keys::DOWN); // Session -> its tab.
        zellij.send_stdin(&keys::ENTER);
        assert_terminal_focus(&zellij, &terminal, 't');
        zellij.quit();
    }
}

#[test]
fn remapped_pane_keys_navigate_the_sidebar_and_enter_activates() {
    let config = r#"
keybinds {
    pane {
        bind "d" { MoveFocus "Down"; }
        bind "u" { MoveFocus "Up"; }
    }
}
"#;
    for compact in [false, true] {
        let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, config);
        ready(&zellij);
        enter_sidebar(&zellij);
        if compact {
            zellij.send_stdin(&keys::TAB);
            terminal.wait_for_size("remapped keys also work compact", |cols, _| cols == 116);
        }
        zellij.send_stdin(&keys::ctrl('p'));
        zellij.send_stdin(&keys::key('d')); // Inbox -> session.
        zellij.send_stdin(&keys::key('d')); // Session -> tab.
        zellij.send_stdin(&keys::key('u')); // Tab -> session.
        zellij.send_stdin(&keys::ENTER);
        assert_terminal_focus(&zellij, &terminal, 'r');
        zellij.quit();
    }
}

#[test]
fn enter_on_inbox_opens_the_full_session_manager() {
    for compact in [false, true] {
        let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
        ready(&zellij);
        enter_sidebar(&zellij);
        if compact {
            zellij.send_stdin(&keys::TAB);
            terminal.wait_for_size("compact inbox activation", |cols, _| cols == 116);
        }
        zellij.send_stdin(&keys::ENTER);
        zellij.wait_until("full inbox/session manager is open", |grid| {
            grid.contains("Sessions") && grid.contains("Nothing in the inbox")
        });
        zellij.kill_session();
    }
}

#[test]
fn sidebar_coexists_with_bars_and_remains_at_the_left_during_fullscreen_and_resize() {
    let (mut zellij, terminal) = start(WITH_BARS, "");
    let grid = ready(&zellij);
    assert!(grid
        .lines()
        .first()
        .is_some_and(|line| line.contains("Tessera") && line.contains("work")));
    assert!(grid.status_bar_appears());
    terminal.wait_for_size("combined layout reserves sidebar columns", |cols, _| {
        cols == 98
    });
    zellij
        .main_client()
        .send_action(Action::ToggleFocusFullscreen);
    terminal.wait_for_size("fullscreen content excludes the sidebar", |cols, _| {
        cols == 98
    });
    assert!(sidebar_text(&zellij.snapshot(), 22).contains("NORMAL"));
    zellij.resize(Size {
        cols: 140,
        rows: 30,
    });
    terminal.wait_for_size("resizing keeps twenty-two sidebar columns", |cols, _| {
        cols == 118
    });
    assert!(sidebar_text(&zellij.snapshot(), 22).contains("NORMAL"));
    zellij
        .main_client()
        .send_action(Action::ToggleFocusFullscreen);
    terminal.wait_for_size("leaving fullscreen restores content frame", |cols, _| {
        cols == 118
    });
    zellij.quit();
}

#[test]
fn live_attention_marks_the_pane_and_inbox_without_a_top_bar() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "session_indicator true");
    ready(&zellij);
    terminal.output(b"\x1b]7501;state=blocked:kind=question\x1b\\");
    zellij.wait_until("sidebar pane shows it needs input", |grid| {
        sidebar_text(grid, 22)
            .lines()
            .any(|line| line.contains("shell-one") && line.contains('!'))
    });
    zellij.wait_until(
        "sidebar separates working, running and input urgency",
        |grid| {
            let text = sidebar_text(grid, 22);
            text.contains("0 working")
                && text.contains("1 running")
                && text.contains("1 need input")
        },
    );
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::ENTER);
    zellij.wait_until("full inbox contains the blocked pane", |grid| {
        grid.contains("Inbox (1)") && grid.contains("shell-one")
    });
    zellij.kill_session();
}

#[test]
fn new_tabs_keep_the_sidebar_and_enter_on_a_pane_selects_that_pane() {
    let (mut zellij, first) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    zellij.send_stdin(&keys::ctrl('t'));
    zellij.send_stdin(&keys::key('n'));
    let second = zellij.expect_pty_spawn();
    second.disable_echo();
    second.output(b"$ SECOND");
    second.wait_for_size("new tab retains its sidebar", |cols, _| cols == 98);
    zellij.wait_until("second tab and sidebar are drawn", |grid| {
        grid.contains("SECOND") && sidebar_text(grid, 22).contains("work")
    });
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::DOWN); // Current session.
    zellij.send_stdin(&keys::DOWN); // First tab.
    zellij.send_stdin(&keys::DOWN); // First pane.
    zellij.send_stdin(&keys::ENTER);
    assert_terminal_focus(&zellij, &first, 'p');
    zellij.wait_until("first tab is now active", |grid| {
        !grid.contains("SECOND") && grid.contains("shell-one")
    });
    zellij.quit();
}

#[test]
fn detached_sessions_include_their_tabs_and_panes_and_can_be_activated() {
    let remote_layout = SIDEBAR_LAYOUT
        .replace("work", "remote-tab")
        .replace("shell-one", "remote-shell");
    let background = TestRunner::new(SIZE)
        .with_config("session_indicator true")
        .with_layout(LayoutInfo::Stringified(remote_layout))
        .skip_concurrency_slot()
        .start_in_background();
    let remote = background.expect_pty_spawn();
    remote.disable_echo();
    remote.output(b"$ REMOTE");
    remote.output(b"\x1b]7501;state=blocked:kind=question\x1b\\");
    let (mut zellij, _) = start(SIDEBAR_LAYOUT, "session_indicator true");
    let grid = zellij.wait_until("sidebar lists detached session content", |grid| {
        let text = sidebar_text(grid, 22);
        text.contains("remote-tab")
            && text
                .lines()
                .any(|line| line.contains("remote-shell") && line.contains('!'))
            && text.contains("shell-one")
    });
    let lines = sidebar_text(&grid, 22);
    let lines: Vec<_> = lines.lines().collect();
    let remote_row = lines
        .iter()
        .position(|line| line.contains("remote-shell"))
        .unwrap();
    let heading = lines
        .iter()
        .position(|line| line.contains("Sessions ("))
        .unwrap();
    let steps = lines[heading + 1..=remote_row]
        .iter()
        .filter(|line| !line.trim_matches('│').trim().is_empty())
        .count();
    enter_sidebar(&zellij);
    zellij.send_stdin(b"\x1b[H");
    for _ in 0..steps {
        zellij.send_stdin(&keys::DOWN);
    }
    zellij.send_stdin(&keys::ENTER);
    let (destination, previous_session) = zellij.follow_switch_into(background);
    assert_eq!(destination.pane_id, Some((remote.terminal_id(), false)));
    zellij.wait_until("selected remote pane is shown", |grid| {
        grid.contains("REMOTE")
    });
    assert_terminal_focus(&zellij, &remote, 'z');
    zellij.quit();
    // Switching intentionally leaves the source session running. Reap this test's
    // detached source so the next test's "all running sessions" tree is isolated.
    let mut previous = previous_session.attach(SIZE);
    previous.wait_until("source session is attached for cleanup", |grid| {
        grid.contains("$ ")
    });
    previous.kill_session();
}

#[test]
fn bundled_sidebar_layout_keeps_other_client_selection_independent_and_shared_width() {
    let mut zellij = TestRunner::new(SIZE)
        .with_layout(LayoutInfo::BuiltIn("sidebar".into()))
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.disable_echo();
    terminal.output(b"$ ");
    zellij.wait_until("bundled sidebar starts", |grid| {
        sidebar_text(grid, 22).contains("NORMAL")
    });
    let peer = zellij.attach_client(SIZE);
    peer.wait_until("peer sees sidebar", |grid| {
        sidebar_text(grid, 22).contains("NORMAL")
    });
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::DOWN); // First client's cursor is on session.
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size("both clients share compact geometry", |cols, _| cols == 116);
    peer.wait_until("peer renders compact rail too", |grid| {
        sidebar_text(grid, 4).contains("[N]│")
    });
    peer.send_action(Action::MoveFocus {
        direction: Direction::Left,
    });
    peer.wait_until("peer enters its sidebar", |grid| grid.cursor.is_none());
    peer.send_stdin(&keys::ENTER); // Peer's cursor remains on Inbox.
    peer.wait_until("peer independent cursor opens manager", |grid| {
        grid.contains("Sessions") && grid.contains("Nothing in the inbox")
    });
    zellij.send_stdin(&keys::ENTER); // First client's cursor remains on session.
    assert_terminal_focus(&zellij, &terminal, 'c');
    zellij.kill_session();
    peer.wait_for_client_to_exit();
}

#[test]
fn expansion_that_cannot_fit_preserves_the_rail_and_the_next_toggle_can_retry() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size("compact before narrow resize", |cols, _| cols == 116);
    zellij.resize(Size { cols: 20, rows: 24 });
    terminal.wait_for_size("narrow window leaves usable content", |cols, _| cols == 16);
    let inbox = zellij.snapshot().cell_style(2, 1);
    zellij.send_stdin(&keys::TAB);
    // The existing rail is already visible before Tab is processed. A later
    // selection frame proves the rejected request ran before we resize again.
    zellij.send_stdin(&keys::DOWN);
    let grid = zellij.wait_until(
        "rejected expansion is processed while the window is narrow",
        |grid| sidebar_text(grid, 3).contains("[N]") && grid.cell_style(2, 1) != inbox,
    );
    assert!(sidebar_text(&grid, 3).contains("[N]"));
    terminal.wait_for_size("rejected expansion keeps content geometry", |cols, _| {
        cols == 16
    });
    zellij.resize(SIZE);
    terminal.wait_for_size("growing window retains compact geometry", |cols, _| {
        cols == 116
    });
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size("next toggle retries expansion", |cols, _| cols == 98);
    ready(&zellij);
    zellij.quit();
}

#[test]
fn each_client_returns_to_its_own_content_pane_from_the_sidebar() {
    let layout = SIDEBAR_LAYOUT.replace(
        "pane name=\"shell-one\" focus=true;",
        "pane split_direction=\"horizontal\" { pane name=\"shell-one\" focus=true; pane name=\"shell-two\"; };",
    );
    let (mut zellij, first) = start(&layout, "mirror_session false");
    let second = zellij.expect_pty_spawn();
    second.disable_echo();
    second.output(b"$ SECOND");
    ready(&zellij);
    let peer = zellij.attach_client(SIZE);
    peer.wait_until("peer sees both content panes", |grid| {
        grid.contains("SECOND")
    });
    peer.send_action(Action::FocusPaneByPaneId {
        pane_id: zellij_utils::data::PaneId::Terminal(second.terminal_id()),
    });
    peer.wait_until("peer focus moves to the second content pane", |grid| {
        grid.cursor.is_some_and(|cursor| {
            grid.position_of("SECOND")
                .is_some_and(|(_, row)| cursor.y == row)
        })
    });
    peer.send_stdin(&keys::key('b'));
    second.wait_for_stdin("peer focuses second content pane", |bytes| {
        bytes.ends_with(b"b")
    });
    zellij.main_client().send_action(Action::FocusPaneByPaneId {
        pane_id: zellij_utils::data::PaneId::Terminal(first.terminal_id()),
    });
    zellij.send_stdin(&keys::key('a'));
    first.wait_for_stdin("main client keeps first content pane", |bytes| {
        bytes.ends_with(b"a")
    });
    peer.send_action(Action::MoveFocus {
        direction: Direction::Left,
    });
    peer.wait_until("peer leaves content for sidebar", |grid| {
        grid.cursor.is_none()
    });
    peer.send_stdin(&keys::DOWN); // Inbox -> current session.
    peer.send_stdin(&keys::ENTER);
    peer.wait_until("peer returns from sidebar to content", |grid| {
        grid.cursor.is_some()
    });
    peer.send_stdin(&keys::key('c'));
    second.wait_for_stdin("peer session activation returns to its own pane", |bytes| {
        bytes.ends_with(b"bc")
    });
    zellij.send_stdin(&keys::key('d'));
    first.wait_for_stdin("other client's focus is unchanged", |bytes| {
        bytes.ends_with(b"ad")
    });
    peer.quit();
    zellij.quit();
}

#[test]
fn sidebar_focus_suppresses_compact_bar_tooltips_and_content_focus_restores_them() {
    let (mut zellij, _) = start(WITH_CONTEXTUAL_HELP, "");
    ready(&zellij);
    zellij.send_stdin(&keys::ctrl('p'));
    zellij.wait_until("content pane contextual help is enabled", |grid| {
        grid.contains("Focus pane left")
    });
    zellij.send_stdin(&keys::key('h'));
    zellij.wait_until_quiet_for_up_to(
        "sidebar focus closes the contextual tooltip",
        Duration::from_millis(400),
        |grid| sidebar_text(grid, 22).contains("PANE") && !grid.contains("Focus pane left"),
    );
    zellij.send_stdin(&keys::key('j'));
    zellij.send_stdin(&keys::key('k'));
    assert!(!zellij.snapshot().contains("Focus pane left"));
    zellij.send_stdin(&keys::key('l'));
    zellij.wait_until(
        "returning to content restores its contextual help",
        |grid| grid.contains("Focus pane left"),
    );
    zellij.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    zellij.quit();
}

#[test]
fn sidebar_focus_also_closes_and_suppresses_legacy_compact_tooltips() {
    let layout = WITH_CONTEXTUAL_HELP
        .replace("contextual_help true", "tooltip \"F1\"")
        .replace("contextual_help_delay_ms 0", "contextual_help false");
    let (mut zellij, _) = start(&layout, "");
    ready(&zellij);
    zellij.send_stdin(&keys::ctrl('p'));
    zellij.wait_until("legacy tooltip is open on content", |grid| {
        grid.contains("- New pane")
    });
    zellij.send_stdin(&keys::key('h'));
    zellij.wait_until_quiet_for_up_to(
        "sidebar closes the existing legacy tooltip",
        Duration::from_millis(400),
        |grid| {
            grid.cursor.is_none()
                && sidebar_text(grid, 22).contains("PANE")
                && !grid.contains("- New pane")
        },
    );
    zellij.send_stdin(&keys::key('j'));
    assert!(!zellij.snapshot().contains("- New pane"));
    zellij.send_stdin(&keys::key('l'));
    zellij.wait_until("legacy help works again after leaving sidebar", |grid| {
        grid.contains("- New pane")
    });
    zellij.main_client().send_action(Action::SwitchToMode {
        input_mode: InputMode::Normal,
    });
    zellij.quit();
}

fn click(zellij: &TestSession, column: usize, line: usize) {
    zellij.send_stdin(format!("\u{1b}[<0;{};{}M", column + 1, line + 1).as_bytes());
    zellij.send_stdin(format!("\u{1b}[<0;{};{}m", column + 1, line + 1).as_bytes());
}

#[test]
fn live_working_and_running_counts_survive_collapse_and_remain_clickable() {
    let (mut zellij, terminal) = start(
        SIDEBAR_LAYOUT,
        "session_indicator true\nmouse_mode true\nmouse_click_through true",
    );
    ready(&zellij);
    terminal.output(b"\x1b]7501;state=working\x1b\\");
    zellij.wait_until(
        "expanded sidebar distinguishes work from local sessions",
        |grid| {
            let text = sidebar_text(grid, 22);
            text.contains("1 working") && text.contains("1 running")
        },
    );
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size("collapse retains the content width", |cols, _| cols == 116);
    zellij.wait_until("compact sidebar shows labelled counts", |grid| {
        let text = sidebar_text(grid, 4);
        text.lines()
            .nth(1)
            .is_some_and(|line| line.starts_with("i:"))
            && text
                .lines()
                .nth(2)
                .is_some_and(|line| line.starts_with("1w"))
            && text
                .lines()
                .nth(3)
                .is_some_and(|line| line.starts_with("1r"))
    });
    terminal.output(b"\x1b]7501;state=done\x1b\\");
    zellij.wait_until("working count updates while collapsed", |grid| {
        let text = sidebar_text(grid, 4);
        text.lines()
            .nth(2)
            .is_some_and(|line| line.starts_with("0w"))
            && text
                .lines()
                .nth(3)
                .is_some_and(|line| line.starts_with("1r"))
    });
    click(&zellij, 1, 3);
    zellij.wait_until("the running counter opens the full Inbox", |grid| {
        grid.contains("Inbox (")
    });
    zellij.kill_session();
}

#[test]
fn mode_header_collapse_control_is_clickable() {
    let (mut zellij, terminal) = start(SIDEBAR_LAYOUT, "mouse_mode true\nmouse_click_through true");
    let grid = ready(&zellij);
    let (line, column) = grid
        .lines()
        .iter()
        .enumerate()
        .find_map(|(y, line)| line.chars().take(22).position(|c| c == '‹').map(|x| (y, x)))
        .expect("expanded mode header needs a visible collapse control");
    click(&zellij, column, line);
    terminal.wait_for_size("header click collapses the sidebar", |cols, _| cols == 116);
    zellij.wait_until("compact frame stays visible", |grid| {
        sidebar_text(grid, 4).contains("[N]│")
    });
    click(&zellij, 1, 0);
    terminal.wait_for_size("compact mode click expands the sidebar", |cols, _| {
        cols == 98
    });
    ready(&zellij);
    zellij.quit();
}

#[test]
fn inbox_stays_pinned_and_clickable_while_the_expanded_hierarchy_scrolls() {
    let tabs = (0..10)
        .map(|i| {
            format!(
                "tab name=\"tab-{i}\" {{ pane name=\"shell-{i}\"{}; }}\n",
                if i == 0 { " focus=true" } else { "" }
            )
        })
        .collect::<String>();
    let layout = SIDEBAR_LAYOUT.replace(
        "tab name=\"work\" { pane name=\"shell-one\" focus=true; }",
        &tabs,
    );
    let (mut zellij, _) = start(&layout, "mouse_mode true");
    zellij.wait_until("long hierarchy is available", |grid| {
        sidebar_text(grid, 22).contains("shell-0")
    });
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::DOWN);
    zellij.send_stdin(b"\x1b[D");
    zellij.wait_until_quiet_for_up_to(
        "Left keeps session children visible",
        Duration::from_millis(300),
        |grid| sidebar_text(grid, 22).contains("shell-0"),
    );
    zellij.send_stdin(b"\x1b[F");
    let grid = zellij.wait_until(
        "last pane scrolls into view below pinned controls",
        |grid| {
            let text = sidebar_text(grid, 22);
            text.contains("shell-9") && text.contains("Inbox") && text.contains("Sessions (1)")
        },
    );
    let inbox_line = grid
        .lines()
        .iter()
        .position(|line| line.chars().take(22).collect::<String>().contains("Inbox"))
        .unwrap();
    click(&zellij, 3, inbox_line);
    zellij.wait_until(
        "pinned Inbox click opens Inbox rather than a scrolled destination",
        |grid| grid.contains("Nothing in the inbox"),
    );
    zellij.kill_session();
}

#[test]
fn explicitly_configured_three_column_rail_is_preserved() {
    let layout = SIDEBAR_LAYOUT.replace(
        "role \"sidebar\";",
        "role \"sidebar\"; collapsed_width \"3\";",
    );
    let (mut zellij, terminal) = start(&layout, "");
    ready(&zellij);
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::TAB);
    terminal.wait_for_size("explicit legacy rail remains three columns", |cols, _| {
        cols == 117
    });
    zellij.wait_until("legacy rail renders bracketed mode after resize", |grid| {
        sidebar_text(grid, 3).contains("[N]")
    });
    zellij.quit();
}

#[test]
fn explicit_inbox_action_still_opens_inbox_when_attention_is_disabled() {
    let (mut zellij, _) = start(SIDEBAR_LAYOUT, "attention { enabled false; }");
    ready(&zellij);
    enter_sidebar(&zellij);
    zellij.send_stdin(&keys::ENTER);
    zellij.wait_until(
        "disabled attention does not redirect explicit Inbox action to Sessions",
        |grid| grid.contains("Nothing in the inbox"),
    );
    zellij.kill_session();
}

#[test]
fn sidebar_startup_and_navigation_latency() {
    let started = std::time::Instant::now();
    let (mut zellij, _) = start(SIDEBAR_LAYOUT, "");
    ready(&zellij);
    let startup = started.elapsed();
    enter_sidebar(&zellij);
    let mut timings = Vec::new();
    for index in 0..12 {
        let before = zellij.snapshot();
        let started = std::time::Instant::now();
        zellij.send_stdin(if index % 2 == 0 {
            &keys::DOWN
        } else {
            &keys::UP
        });
        zellij.wait_until("navigation selection is rendered", |grid| {
            (3..10).any(|y| grid.cell_style(2, y) != before.cell_style(2, y))
        });
        timings.push(started.elapsed().as_millis());
    }
    eprintln!(
        "sidebar startup_ms={} navigation_ms={timings:?}",
        startup.as_millis()
    );
    zellij.quit();
    assert!(
        startup < Duration::from_millis(1_500),
        "sidebar startup exceeded its debug-build budget: {startup:?}"
    );
}

#[test]
fn sidebar_navigation_burst_with_a_long_hierarchy() {
    let tabs = (0..12)
        .map(|tab| {
            let first_pane = if tab == 0 {
                "shell-one".to_owned()
            } else {
                format!("shell-{tab}")
            };
            format!(
                "tab name=\"work-{tab}\" {{ pane split_direction=\"horizontal\" {{ \
                 pane name=\"{first_pane}\" focus=true; \
                 pane name=\"other-{tab}-1\"; pane name=\"other-{tab}-2\"; }}; }}\n"
            )
        })
        .collect::<String>();
    let layout = SIDEBAR_LAYOUT.replace(
        "tab name=\"work\" { pane name=\"shell-one\" focus=true; }",
        &tabs,
    );
    let (mut zellij, _) = start(&layout, "");
    ready(&zellij);
    enter_sidebar(&zellij);
    let inbox = zellij.snapshot().cell_style(2, 3);
    zellij.send_stdin(&keys::DOWN);
    zellij.wait_until("cursor leaves Inbox before the burst", |grid| {
        grid.cell_style(2, 3) != inbox
    });
    let started = std::time::Instant::now();
    for _ in 0..32 {
        zellij.send_stdin(&keys::DOWN);
    }
    zellij.send_stdin(b"\x1b[H");
    zellij.wait_until(
        "the final Home selection is rendered after the entire burst",
        |grid| grid.cell_style(2, 3) == inbox,
    );
    let elapsed = started.elapsed();
    zellij.quit();
    eprintln!(
        "long hierarchy: 32 Down + Home rendered in {}ms",
        elapsed.as_millis()
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "cursor input backlog: {elapsed:?}"
    );
}

#[test]
fn individual_arrows_render_promptly_in_a_large_terminal() {
    use zellij_integration_tests::{client_screen::build_terminal_pane, HostTerminal};
    let size = Size {
        cols: 256,
        rows: 66,
    };
    let (frames_tx, frames_rx) = crossbeam::channel::unbounded();
    let mut zellij = TestRunner::new(size)
        .with_config("")
        .with_layout(LayoutInfo::Stringified(SIDEBAR_LAYOUT.to_owned()))
        .with_stdout_tap(frames_tx)
        .with_host_terminal(HostTerminal::Basic)
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.output(b"$ ");
    ready(&zellij);
    enter_sidebar(&zellij);
    let mut display = build_terminal_pane(size);
    let mut parser = zellij_server::vt_parser::Parser::new();
    for frame in frames_rx.try_iter() {
        parser.feed(&mut display.grid, &frame);
    }
    let mut timings = Vec::new();
    for index in 0..64 {
        let before = display.read_buffer_as_lines()[3][2].styles.clone();
        let started = std::time::Instant::now();
        zellij.send_stdin(if index % 2 == 0 {
            &keys::DOWN
        } else {
            &keys::UP
        });
        loop {
            let frame = frames_rx
                .recv_timeout(Duration::from_secs(3))
                .expect("arrow selection frame");
            parser.feed(&mut display.grid, &frame);
            if display.read_buffer_as_lines()[3][2].styles != before {
                timings.push(started.elapsed());
                break;
            }
        }
        // Keep exercising input across periodic inventory refreshes too.
        std::thread::sleep(Duration::from_millis(33).saturating_sub(started.elapsed()));
    }
    zellij.quit();
    timings.sort();
    let p95 = timings[(timings.len() - 1) * 95 / 100];
    eprintln!(
        "large-terminal arrow latency: median={:?} p95={p95:?} max={:?}",
        timings[timings.len() / 2],
        timings.last().unwrap()
    );
    assert!(
        p95 < Duration::from_millis(50),
        "individual arrow feedback is too slow: {p95:?}"
    );
}
