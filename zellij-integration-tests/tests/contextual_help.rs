#![cfg(unix)]

use std::time::Duration;
use zellij_integration_tests::{
    keys, FakePtyHandle, GridSnapshot, LayoutInfo, Size, TestRunner, TestSession, PROMPT,
};

const LEADER: &str =
    include_str!("../../default-plugins/bars/src/contextual_help/fixtures/leader.kdl");
const DESKTOP: Size = Size {
    cols: 160,
    rows: 48,
};
const PHONE: Size = Size { cols: 40, rows: 20 };
const QUIET: Duration = Duration::from_millis(400);
const LAYOUT: &str = r#"
layout {
    pane size=1 borderless=true { plugin location="compact-bar"; }
    pane
}
"#;

fn leader_config(extra_tmux: &str) -> String {
    LEADER
        .replacen("    tmux {", &format!("    tmux {{\n{extra_tmux}"), 1)
        .replacen(
            "    shared {",
            "    shared {\n        bind \"Ctrl q\" { Quit; }",
            1,
        )
}

fn help_config(keymap: &str, enabled: bool, delay_ms: u64) -> String {
    format!(
        "{keymap}\nmouse_mode true\ntheme \"nightfox\"\nshow_startup_tips false\nshow_release_notes false\n\
         plugins {{ compact-bar location=\"zellij:bars\" {{ role \"compact-bar\"; tooltip \"Ctrl ]\"; contextual_help {enabled}; contextual_help_delay_ms {delay_ms}; }}; }}\n"
    )
}

fn start_with_keymap(
    size: Size,
    keymap: &str,
    enabled: bool,
    delay_ms: u64,
) -> (TestSession, FakePtyHandle) {
    let config = help_config(keymap, enabled, delay_ms);
    let zellij = TestRunner::new(size)
        .with_config(&config)
        .with_layout(LayoutInfo::Stringified(LAYOUT.to_owned()))
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.output(PROMPT);
    terminal.output(b"APPLICATION-READY");
    zellij.wait_until("the compact-top layout and application are ready", |grid| {
        grid.contains("NORMAL") && grid.contains("APPLICATION-READY")
    });
    terminal.disable_echo();
    (zellij, terminal)
}

fn start(size: Size, enabled: bool, extra_tmux: &str) -> (TestSession, FakePtyHandle) {
    start_with_keymap(size, &leader_config(extra_tmux), enabled, 0)
}

fn overlay(grid: &GridSnapshot) -> bool {
    grid.contains("┌ ")
}

fn enter(zellij: &TestSession) -> GridSnapshot {
    zellij.send_stdin(&[0]);
    zellij.wait_until("the real Tmux keymap arrives", |grid| {
        grid.contains("┌ TMUX") && grid.contains("Focus pane left")
    });
    zellij.wait_until_quiet_for_up_to("the real Tmux keymap is rendered", QUIET, |grid| {
        grid.contains("┌ TMUX") && grid.contains("Focus pane left")
    })
}

fn hidden(zellij: &TestSession) -> GridSnapshot {
    zellij.wait_until("contextual help dismisses", |grid| !overlay(grid));
    zellij.wait_until_quiet_for_up_to("contextual help has left the application", QUIET, |grid| {
        !overlay(grid)
    })
}

fn sgr(button: u8, column: usize, row: usize, release: bool) -> Vec<u8> {
    format!(
        "\u{1b}[<{button};{};{}{}",
        column + 1,
        row + 1,
        if release { 'm' } else { 'M' }
    )
    .into_bytes()
}

fn click(zellij: &TestSession, grid: &GridSnapshot, label: &str) {
    let (column, row) = grid.position_of(label).expect("the command is visible");
    zellij.send_stdin(&sgr(0, column, row, false));
    zellij.send_stdin(&sgr(0, column, row, true));
}

fn configured_compact_top(size: Size) {
    let session_name = zellij_integration_tests::test_env::unique_session_name();
    let layout_dir = zellij_integration_tests::test_env::init()
        .join("config")
        .join(format!("{session_name}-layouts"));
    std::fs::create_dir_all(&layout_dir).unwrap();
    std::fs::write(
        layout_dir.join("compact-top.kdl"),
        include_str!("fixtures/contextual_compact_top.kdl"),
    )
    .unwrap();
    let config = format!(
        r#"{}
theme "nightfox"
default_layout "compact-top"
layout_dir "{}"
simplified_ui true
session_indicator true
mouse_mode true
ui {{ pane_frames {{ rounded_corners true; hide_session_name true; }}; }}
plugins {{
    compact-bar location="zellij:bars" {{
        role "compact-bar"
        hide_zellij true
        mode_indicator true
        tooltip "Ctrl ]"
        contextual_help true
        contextual_help_delay_ms 0
    }}
}}
"#,
        leader_config(""),
        layout_dir.display()
    );
    // Use the configured named default layout, rather than overriding it with
    // a stringified layout that could conceal an alias/configuration mismatch.
    let mut zellij = TestRunner::new(size)
        .with_session_name(&session_name)
        .with_config(&config)
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.disable_echo();
    terminal.output(PROMPT);
    terminal.output(b"CONFIGURED-APPLICATION");
    let normal = zellij.wait_until("the configured layout and application render", |grid| {
        grid.contains("CONFIGURED-APPLICATION") && grid.lines()[0].contains("Tab #1")
    });
    let normal_bar = normal.lines()[0].clone();
    let input_before = terminal.stdin_bytes();
    zellij.send_stdin(&[0]);
    let deadline = std::time::Instant::now() + zellij_integration_tests::default_timeout();
    let (leader, symptoms) = loop {
        let grid = zellij.snapshot();
        let top = &grid.lines()[0];
        let symptoms = (
            normal_bar.contains("NORMAL") && top.contains("TMUX"),
            !normal_bar.contains("Tessera") && !top.contains("Tessera"),
            grid.contains("┌ TMUX") && grid.contains("Focus pane left"),
        );
        if symptoms == (true, true, true) || std::time::Instant::now() >= deadline {
            break (grid, symptoms);
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(
        symptoms,
        (true, true, true),
        "configured mode indicator / hidden branding / automatic help; normal bar: {normal_bar:?}; leader grid:\n{}",
        leader.text
    );
    assert_eq!(terminal.stdin_bytes(), input_before);

    zellij.send_stdin(&keys::ctrl(']'));
    hidden(&zellij);
    zellij.send_stdin(b"h");
    zellij.wait_until("the configured one-shot action returns to Normal", |grid| {
        grid.lines()[0].contains("NORMAL") && !overlay(grid)
    });
    zellij.send_stdin(&keys::ctrl(']'));
    zellij.wait_until("raw Ctrl ] manually opens the configured help", |grid| {
        grid.contains("┌ NORMAL") && grid.contains("Enter Tmux mode")
    });
    zellij.send_stdin(&keys::ctrl(']'));
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(&[0]);
    hidden(&zellij);
    let normal = zellij.wait_until(
        "the double leader repaints the Normal mode indicator",
        |grid| grid.lines()[0].contains("NORMAL") && !overlay(grid),
    );
    assert!(normal.lines()[0].contains("NORMAL"));
    assert!(!normal.lines()[0].contains("Tessera"));
    let input = terminal.wait_for_stdin("the configured double leader sends one NUL", |bytes| {
        bytes.len() > input_before.len()
    });
    assert_eq!(&input[input_before.len()..], &[0]);
    zellij.send_stdin(b"transparent-after-help");
    let input = terminal.wait_for_stdin("application input remains transparent", |bytes| {
        bytes.ends_with(b"transparent-after-help")
    });
    assert_eq!(&input[input_before.len()..], b"\0transparent-after-help");
    zellij.quit();
}

#[test]
fn configured_compact_top_honors_mode_branding_and_help_on_desktop() {
    configured_compact_top(DESKTOP);
}

#[test]
fn configured_compact_top_honors_mode_branding_and_help_on_phone() {
    configured_compact_top(PHONE);
}

#[test]
fn leader_preserves_pane_geometry_and_double_leader_writes_one_nul() {
    let (mut zellij, terminal) = start(DESKTOP, true, "");
    let original_size = terminal.size();
    let original_input = terminal.stdin_bytes().len();
    let grid = enter(&zellij);
    assert_eq!(
        terminal.size(),
        original_size,
        "the overlay must not resize the terminal"
    );
    assert!(
        grid.lines()[0].contains("TMUX"),
        "the original compact bar stays at the top"
    );
    zellij.send_stdin(&[0]);
    hidden(&zellij);
    let input = terminal.wait_for_stdin("the double leader reaches the application", |bytes| {
        bytes.len() > original_input
    });
    assert_eq!(&input[original_input..], &[0]);
    zellij.send_stdin(b"ordinary-input");
    let input = terminal.wait_for_stdin("normal application input stays transparent", |bytes| {
        bytes.ends_with(b"ordinary-input")
    });
    assert_eq!(&input[original_input..], b"\0ordinary-input");
    for cancel in [&keys::ESC[..], &keys::ENTER[..], &keys::ctrl('c')[..]] {
        enter(&zellij);
        zellij.send_stdin(cancel);
        hidden(&zellij);
        assert_eq!(
            &terminal.stdin_bytes()[original_input..],
            b"\0ordinary-input"
        );
    }
    zellij.quit();
}

#[test]
fn manual_help_and_suppression_do_not_change_keyboard_dispatch() {
    let (mut zellij, terminal) = start(DESKTOP, true, "");
    let initial_input = terminal.stdin_bytes().len();
    zellij.send_stdin(&keys::ctrl(']'));
    zellij.wait_until(
        "manual Normal help documents only actual Tessera keys",
        |grid| grid.contains("┌ NORMAL") && grid.contains("Enter Tmux mode"),
    );
    zellij.send_stdin(b"typed-under-manual");
    let input = terminal.wait_for_stdin(
        "manual Normal help does not take application keyboard focus",
        |bytes| bytes.ends_with(b"typed-under-manual"),
    );
    assert_eq!(&input[initial_input..], b"typed-under-manual");
    assert!(zellij.snapshot().contains("┌ NORMAL"));
    zellij.send_stdin(&keys::ctrl(']'));
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(&keys::ctrl(']'));
    hidden(&zellij);
    terminal.output(b"APPLICATION-REDRAW");
    zellij.wait_until_quiet_for_up_to("a redraw does not undo manual suppression", QUIET, |grid| {
        grid.contains("APPLICATION-REDRAW") && !overlay(grid)
    });
    zellij.send_stdin(b"h");
    zellij.wait_until(
        "the suppressed mode still dispatches its one-shot command",
        |grid| grid.contains("NORMAL") && !overlay(grid),
    );
    enter(&zellij);
    zellij.send_stdin(&keys::ESC);
    hidden(&zellij);
    assert_eq!(
        &terminal.stdin_bytes()[initial_input..],
        b"typed-under-manual"
    );
    zellij.quit();
}

#[test]
fn phone_overlay_scrolls_by_drag_without_executing_and_taps_execute() {
    let (mut zellij, terminal) = start(PHONE, true, "");
    let before = terminal.stdin_bytes();
    let first = enter(&zellij);
    assert!(
        first.contains("drag/wheel"),
        "overflow must advertise how to reach remaining commands"
    );
    let (column, row) = first
        .position_of("Focus pane left")
        .expect("priority navigation is initially visible");
    let from = (row + 5).min(PHONE.rows - 4);
    zellij.send_stdin(&sgr(0, column, from, false));
    zellij.send_stdin(&sgr(32, column, row, false));
    zellij.send_stdin(&sgr(0, column, row, true));
    let dragged = zellij.wait_until_quiet_for_up_to(
        "drag advances help without leaving Tmux",
        QUIET,
        |grid| grid.contains("┌ TMUX") && grid.text != first.text,
    );
    assert_eq!(
        terminal.stdin_bytes(),
        before,
        "a drag never executes application input"
    );
    zellij.send_stdin(&keys::ctrl('p'));
    let mut top = zellij.wait_until(
        "explicit previous-page returns to useful commands",
        |grid| grid.contains("Focus pane left"),
    );
    assert!(dragged.contains("TMUX"));
    let before_wheel = top.text.clone();
    zellij.send_stdin(&sgr(65, column, row, false));
    zellij.wait_until("wheel input scrolls the passive popup", |grid| {
        grid.contains("┌ TMUX") && grid.text != before_wheel
    });
    assert_eq!(terminal.stdin_bytes(), before);
    zellij.send_stdin(&keys::ctrl('p'));
    top = zellij.wait_until("previous-page also resets wheel scrolling", |grid| {
        grid.contains("Focus pane left")
    });
    for _ in 0..8 {
        if top.contains("Quit Tessera") {
            break;
        }
        let before = top.text.clone();
        zellij.send_stdin(&keys::ctrl('n'));
        top = zellij.wait_until("explicit paging reaches later phone commands", |grid| {
            grid.contains("┌ TMUX") && grid.text != before
        });
    }
    assert!(
        top.contains("Quit Tessera"),
        "the last command is reachable on a phone"
    );
    for _ in 0..8 {
        if top.contains("Focus pane left") {
            break;
        }
        let before = top.text.clone();
        zellij.send_stdin(&keys::ctrl('p'));
        top = zellij.wait_until("paging returns to priority commands", |grid| {
            grid.contains("┌ TMUX") && grid.text != before
        });
    }
    click(&zellij, &top, "Focus pane left");
    zellij.wait_until("a deliberate tap executes the one-shot binding", |grid| {
        grid.contains("NORMAL") && !overlay(grid)
    });
    assert_eq!(terminal.stdin_bytes(), before);
    zellij.quit();
}

#[test]
fn complete_metadata_refreshes_after_configuration_reload() {
    let (mut zellij, _terminal) = start(DESKTOP, true, "");
    enter(&zellij);
    let path = zellij
        .config_file_path()
        .expect("the disposable fixture has a config file");
    let original = std::fs::read_to_string(&path).unwrap();
    let changed = original.replace(
        "bind \"h\" \"Left\" { MoveFocus \"Left\"; SwitchToMode \"Normal\"; }",
        "unbind \"h\" \"Left\"; bind \"u\" { Copy; SwitchToMode \"Normal\"; }",
    );
    assert_ne!(
        changed, original,
        "the single keybinds fixture is actually changed"
    );
    std::fs::write(&path, changed).unwrap();
    zellij.wait_until("the watched configuration change reaches help", |grid| {
        grid.contains("┌ TMUX")
            && grid.contains("Focus pane down")
            && !grid.contains("Focus pane left")
    });
    let mut grid = zellij.wait_until_quiet_for_up_to(
        "removed bindings disappear after a real config reload",
        QUIET,
        |grid| {
            grid.contains("┌ TMUX")
                && grid.contains("Focus pane down")
                && !grid.contains("Focus pane left")
        },
    );
    for _ in 0..2 {
        if grid.contains("Copy selection") {
            break;
        }
        let before = grid.text.clone();
        zellij.send_stdin(&keys::ctrl('n'));
        grid = zellij.wait_until_quiet_for_up_to(
            "explicit paging exposes the refreshed complete metadata",
            QUIET,
            |grid| grid.contains("┌ TMUX") && grid.text != before,
        );
    }
    assert!(
        grid.contains("Copy selection"),
        "an unsupported legacy action is still described from full metadata"
    );
    assert!(!grid.contains("Keymap not available"));
    zellij.send_stdin(b"u");
    hidden(&zellij);
    zellij.quit();
}

#[test]
fn attached_clients_have_independent_help_and_suppression() {
    let (mut zellij, _terminal) = start(DESKTOP, true, "");
    let second = zellij.attach_client(DESKTOP);
    second.wait_until("the second client sees the normal compact bar", |grid| {
        grid.contains("NORMAL") && !overlay(grid)
    });
    let initial = enter(&zellij);
    let other = second.snapshot();
    assert!(
        !overlay(&other),
        "one client's help must not leak to the other client"
    );
    zellij.send_stdin(&keys::ctrl('n'));
    let scrolled = zellij.wait_until("the first client pages its own help", |grid| {
        grid.contains("┌ TMUX") && grid.text != initial.text
    });
    let footer = scrolled
        .lines()
        .into_iter()
        .find(|line| line.contains("Hide ") && line.contains('/'))
        .expect("the first client has an explicit visible range");
    second.send_stdin(&[0]);
    second.wait_until("the other client can open its own help", |grid| {
        grid.contains("┌ TMUX") && grid.contains("Focus pane left")
    });
    let first_after_peer_opened = zellij.wait_until_quiet_for_up_to(
        "opening peer help preserves the first client's page",
        QUIET,
        |grid| grid.contains("┌ TMUX"),
    );
    assert!(
        first_after_peer_opened.lines().contains(&footer),
        "peer subscriptions must not reset this client's scroll position"
    );
    zellij.send_stdin(&keys::ctrl(']'));
    hidden(&zellij);
    let other = second.snapshot();
    assert!(
        other.contains("┌ TMUX"),
        "dismissal belongs to the client that requested it"
    );
    second.send_stdin(&keys::ESC);
    second.wait_until(
        "the second client's cancel dismisses its own help",
        |grid| !overlay(grid),
    );
    drop(second);
    zellij.quit();
}

#[test]
fn disabling_contextual_help_preserves_native_input() {
    let (mut zellij, terminal) = start(DESKTOP, false, "");
    let before = terminal.stdin_bytes().len();
    zellij.send_stdin(&[0]);
    let grid = zellij.wait_until_quiet_for_up_to(
        "disabled feature retains native Tmux mode",
        QUIET,
        |grid| grid.lines()[0].contains("TMUX"),
    );
    assert!(!overlay(&grid));
    zellij.send_stdin(&[0]);
    let input = terminal.wait_for_stdin(
        "the disabled feature preserves the double leader",
        |bytes| bytes.len() > before,
    );
    assert_eq!(&input[before..], &[0]);
    zellij.quit();
}

#[test]
fn native_tooltip_reproduces_mode_only_tmux_and_working_scroll_hints() {
    let (mut zellij, _terminal) = start(DESKTOP, false, "");
    zellij.send_stdin(&[0]);
    zellij.wait_until("native Tmux mode is active", |grid| {
        grid.lines()[0].contains("TMUX")
    });
    // Native Tmux is deliberately excluded from automatic tooltip launch in this
    // revision, so reproduce the user's manual Ctrl ] invocation explicitly.
    zellij.send_stdin(&keys::ctrl(']'));
    zellij.wait_until("native Tmux tooltip body arrives", |grid| {
        grid.lines()
            .iter()
            .skip(1)
            .any(|line| line.contains("Tmux"))
    });
    let tmux = zellij.wait_until_quiet_for_up_to(
        "the native floating tooltip renders its Tmux body below the compact bar",
        QUIET,
        |grid| {
            grid.lines()
                .iter()
                .skip(1)
                .any(|line| line.contains("Tmux"))
        },
    );
    assert!(!tmux.contains("Focus pane left"));
    assert!(!tmux.contains("New pane down"));
    zellij.send_stdin(b"[");
    zellij.wait_until("native Scroll tooltip hints arrive", |grid| {
        grid.lines()
            .iter()
            .skip(1)
            .any(|line| line.contains("- Scroll"))
    });
    let scroll = zellij.wait_until_quiet_for_up_to(
        "the same native tooltip renders actual Scroll hints",
        QUIET,
        |grid| {
            grid.lines()
                .iter()
                .skip(1)
                .any(|line| line.contains("- Scroll"))
        },
    );
    assert!(scroll.lines()[0].contains("SCROLL"));
    zellij.send_stdin(b"q");
    zellij.wait_until(
        "native manual tooltip updates on return to Normal",
        |grid| grid.lines()[0].contains("NORMAL") && !grid.contains("- Scroll"),
    );
    zellij.quit();
}

#[test]
fn persistent_modes_replace_help_and_text_modes_do_not_obstruct_typing() {
    let (mut zellij, terminal) = start(DESKTOP, true, "");
    let before = terminal.stdin_bytes();
    enter(&zellij);
    zellij.send_stdin(b"r");
    zellij.wait_until("Resize replaces the Tmux commands", |grid| {
        grid.contains("┌ RESIZE")
            && grid.contains("Enlarge pane left")
            && !grid.contains("Focus pane left")
    });
    zellij.send_stdin(b"h");
    zellij.wait_until_quiet_for_up_to("persistent resize keeps its commands", QUIET, |grid| {
        grid.contains("┌ RESIZE") && grid.contains("Enlarge pane left")
    });
    zellij.send_stdin(&keys::ESC);
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(b"m");
    zellij.wait_until("Move has its effective commands", |grid| {
        grid.contains("┌ MOVE") && grid.contains("Move pane left")
    });
    zellij.send_stdin(b"h");
    zellij.wait_until_quiet_for_up_to("persistent move does not leave the mode", QUIET, |grid| {
        grid.contains("┌ MOVE")
    });
    zellij.send_stdin(&keys::ESC);
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(b"[");
    zellij.wait_until("Scroll shows the custom scroll bindings", |grid| {
        grid.contains("┌ SCROLL") && grid.contains("Scroll up")
    });
    zellij.send_stdin(b"/");
    hidden(&zellij);
    zellij.send_stdin(b"needle");
    zellij.send_stdin(&keys::ENTER);
    zellij.wait_until("Search replaces text entry with search commands", |grid| {
        grid.contains("┌ SEARCH") && grid.contains("Next search match")
    });
    zellij.send_stdin(b"q");
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(b",");
    hidden(&zellij);
    zellij.send_stdin(b"renamed-mobile");
    zellij.send_stdin(&keys::ENTER);
    zellij.wait_until("tab rename text reaches the ordinary rename mode", |grid| {
        grid.contains("renamed-mobile") && grid.contains("NORMAL") && !overlay(grid)
    });
    assert_eq!(
        terminal.stdin_bytes(),
        before,
        "mode commands and rename/search text do not reach the application"
    );
    zellij.quit();
}

#[test]
fn command_click_creates_one_pane_and_resize_keeps_all_controls_reachable() {
    let (mut zellij, first) = start(DESKTOP, true, "");
    let grid = enter(&zellij);
    click(&zellij, &grid, "New pane down");
    let second = zellij.expect_pty_spawn();
    second.output(b"SECOND-PANE");
    let split = zellij.wait_until(
        "clicked compound split creates a pane and returns to Normal",
        |grid| grid.contains("SECOND-PANE") && grid.contains("NORMAL") && !overlay(grid),
    );
    assert!(
        !split.contains("Pane #3"),
        "a press/release click runs the split exactly once"
    );
    assert!(first.size().unwrap().1 < DESKTOP.rows as u16 - 2);
    zellij.send_stdin(b"focused-once");
    second.wait_for_stdin("the new pane is the ordinary keyboard focus", |input| {
        input.ends_with(b"focused-once")
    });
    assert!(!first.stdin_bytes().ends_with(b"focused-once"));
    enter(&zellij);
    for size in [Size { cols: 80, rows: 24 }, PHONE, DESKTOP] {
        zellij.resize(size);
        let grid = zellij.wait_until_quiet_for_up_to(
            "the popup fits the resized viewport",
            QUIET,
            |grid| {
                grid.row_count() == size.rows && grid.contains("┌ TMUX") && grid.contains("Hide")
            },
        );
        assert!(grid
            .lines()
            .iter()
            .all(|line| line.chars().count() <= size.cols));
    }
    zellij.send_stdin(&keys::ESC);
    hidden(&zellij);
    zellij.quit();
}

#[test]
fn browsing_help_does_not_render_or_execute_sensitive_action_arguments() {
    const SECRET: &str = "FAKE_CONTEXTUAL_SECRET_42";
    let (mut zellij, terminal) = start(
        DESKTOP,
        true,
        r#"bind "y" { Run "test-command" "FAKE_CONTEXTUAL_SECRET_42" "\u{1b}[2J\n\u{202e}"; SwitchToMode "Normal"; }"#,
    );
    let before = terminal.stdin_bytes();
    enter(&zellij);
    let grid = zellij.wait_until("configured commands have safe semantic labels", |grid| {
        grid.contains("Run configured command")
    });
    assert!(!grid.text.contains(SECRET));
    assert!(!grid.text.contains("test-command"));
    assert!(!String::from_utf8_lossy(&zellij.main_client().raw_bytes()).contains(SECRET));
    assert_eq!(terminal.stdin_bytes(), before);
    zellij.send_stdin(&keys::ESC);
    hidden(&zellij);
    zellij.quit();
}

#[test]
fn drag_outside_before_first_hover_cannot_turn_into_a_click_on_reentry() {
    let (mut zellij, terminal) = start(PHONE, true, "");
    let before = terminal.stdin_bytes();
    let grid = enter(&zellij);
    let (column, row) = grid.position_of("Focus pane left").unwrap();
    // There is deliberately no hover report before this press. The first motion
    // leaves the popup for the compact bar, then returns to the exact same cell.
    zellij.send_stdin(&sgr(0, column, row, false));
    zellij.send_stdin(&sgr(32, 0, 0, false));
    zellij.send_stdin(&sgr(32, column, row, false));
    zellij.send_stdin(&sgr(0, column, row, true));
    let after = zellij.wait_until_quiet_for_up_to(
        "leaving and reentering cancels the pending click",
        QUIET,
        |grid| grid.contains("┌ TMUX") && grid.contains("Focus pane left"),
    );
    assert_eq!(terminal.stdin_bytes(), before);
    // A release outside can also occur with no intermediate motion report.
    // A later stray release inside must not activate that canceled press.
    zellij.send_stdin(&sgr(0, column, row, false));
    zellij.send_stdin(&sgr(0, 0, 0, true));
    zellij.send_stdin(&sgr(0, column, row, true));
    let after_release = zellij.wait_until_quiet_for_up_to(
        "an outside release cannot activate on a later inside release",
        QUIET,
        |grid| grid.contains("┌ TMUX") && grid.contains("Focus pane left"),
    );
    assert_eq!(terminal.stdin_bytes(), before);
    assert!(after.contains("┌ TMUX"));
    click(&zellij, &after_release, "Focus pane left");
    zellij.wait_until("a later deliberate tap still works", |grid| {
        grid.contains("NORMAL") && !overlay(grid)
    });
    zellij.quit();
}

#[test]
fn tabs_fullscreen_and_detach_do_not_leave_orphaned_client_help() {
    let (mut zellij, _first) = start(DESKTOP, true, "");
    enter(&zellij);
    zellij.send_stdin(b"c");
    let second = zellij.expect_pty_spawn();
    second.output(b"OTHER-TAB");
    zellij.wait_until("a one-shot new tab leaves no old help", |grid| {
        grid.contains("OTHER-TAB") && !overlay(grid)
    });
    // The initial compact-top view is configured for contextual help; the new
    // default-layout view is not. Its mode must not expose the first tab's popup.
    zellij.send_stdin(&[0]);
    zellij.send_stdin(b"p");
    zellij.wait_until("the previous tab is restored without stale help", |grid| {
        grid.contains("APPLICATION-READY") && grid.contains("NORMAL") && !overlay(grid)
    });
    enter(&zellij);
    zellij.send_stdin(b"z");
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(b"z");
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(b"Z");
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(b"Z");
    hidden(&zellij);
    enter(&zellij);
    zellij.send_stdin(b"d");
    zellij.wait_for_main_client_to_exit();
    let reconnected = zellij.attach_client(DESKTOP);
    reconnected.wait_until("reconnect starts without orphaned help", |grid| {
        grid.contains("NORMAL") && !overlay(grid)
    });
    reconnected.send_stdin(&[0]);
    reconnected.wait_until("reconnected clients can open fresh help", |grid| {
        grid.contains("┌ TMUX") && grid.contains("Focus pane left")
    });
    reconnected.quit();
    zellij.quit();
}

#[test]
fn switching_sessions_discards_old_help_and_uses_the_destination_keymap() {
    let destination_keymap = leader_config("").replace(
        "bind \"h\" \"Left\" { MoveFocus \"Left\"; SwitchToMode \"Normal\"; }",
        "bind \"h\" \"Left\" { MoveFocus \"Right\"; SwitchToMode \"Normal\"; }",
    );
    assert!(!destination_keymap.contains("MoveFocus \"Left\""));
    let destination = TestRunner::new(DESKTOP)
        .with_config(&help_config(&destination_keymap, true, 0))
        .with_layout(LayoutInfo::Stringified(LAYOUT.to_owned()))
        .skip_concurrency_slot()
        .start_in_background();
    let destination_terminal = destination.expect_pty_spawn();
    destination_terminal.disable_echo();
    destination_terminal.output(b"DESTINATION-APPLICATION");
    let destination_name = destination.session_name().to_owned();
    let (mut zellij, source_terminal) = start(DESKTOP, true, "");
    let source_name = zellij.session_name().to_owned();
    let source_input = source_terminal.stdin_bytes();
    let destination_input = destination_terminal.stdin_bytes();
    enter(&zellij);

    zellij
        .main_client()
        .send_action(zellij_utils::input::actions::Action::SwitchSession {
            name: destination_name.clone(),
            tab_position: None,
            pane_id: None,
            layout: None,
            cwd: None,
            close_current: false,
        });
    let (switched, source) = zellij.follow_switch_into(destination);
    assert_eq!(switched.name.as_deref(), Some(destination_name.as_str()));
    zellij.wait_until("session switching removes the source help", |grid| {
        grid.contains("DESTINATION-APPLICATION") && grid.contains("NORMAL") && !overlay(grid)
    });
    zellij.send_stdin(&[0]);
    zellij.wait_until("the destination shows its own effective keymap", |grid| {
        grid.contains("┌ TMUX")
            && grid.contains("Focus pane right")
            && !grid.contains("Focus pane left")
    });

    zellij
        .main_client()
        .send_action(zellij_utils::input::actions::Action::SwitchSession {
            name: source_name.clone(),
            tab_position: None,
            pane_id: None,
            layout: None,
            cwd: None,
            close_current: false,
        });
    let (switched, destination) = zellij.follow_switch_into(source);
    assert_eq!(switched.name.as_deref(), Some(source_name.as_str()));
    zellij.wait_until("returning removes the destination help", |grid| {
        grid.contains("APPLICATION-READY") && grid.contains("NORMAL") && !overlay(grid)
    });
    enter(&zellij);
    zellij.send_stdin(&keys::ESC);
    hidden(&zellij);
    assert_eq!(source_terminal.stdin_bytes(), source_input);
    assert_eq!(destination_terminal.stdin_bytes(), destination_input);
    zellij.quit();
    let mut destination = destination.attach(DESKTOP);
    destination.quit();
}

#[test]
fn stock_keymap_uses_the_same_passive_help_and_ordinary_dispatch() {
    let keymap = r#"
default_mode "normal"
keybinds {
    shared {
        bind "Ctrl ]" { MessagePlugin "compact-bar" { name "contextual_help_toggle"; }; }
        bind "Ctrl q" { Quit; }
    }
}
"#;
    let (mut zellij, first) = start_with_keymap(DESKTOP, keymap, true, 0);
    zellij.send_stdin(&keys::ctrl('p'));
    zellij.wait_until(
        "stock Pane bindings appear in the enabled passive view",
        |grid| {
            grid.contains("┌ PANE") && grid.contains("Focus pane left") && grid.contains("New pane")
        },
    );
    zellij.send_stdin(b"r");
    let second = zellij.expect_pty_spawn();
    second.output(b"STOCK-SPLIT");
    zellij.wait_until(
        "stock split dispatch returns to Normal without extra dismissal",
        |grid| grid.contains("STOCK-SPLIT") && grid.contains("NORMAL") && !overlay(grid),
    );
    assert!(first.size().unwrap().0 < DESKTOP.cols as u16 - 2);
    zellij.quit();
}

#[test]
fn delayed_help_cancels_on_quick_exit_and_respects_manual_suppression() {
    let (mut zellij, terminal) = start_with_keymap(DESKTOP, &leader_config(""), true, 200);
    zellij.send_stdin(&[0]);
    zellij.wait_until("the command mode is entered before delayed help", |grid| {
        grid.lines()[0].contains("TMUX")
    });
    zellij.send_stdin(&keys::ESC);
    zellij.wait_until("a quick command-mode exit is delivered", |grid| {
        grid.contains("NORMAL") && !overlay(grid)
    });
    zellij.wait_until_quiet_for_up_to("the canceled timer cannot show late help", QUIET, |grid| {
        grid.contains("NORMAL") && !overlay(grid)
    });
    enter(&zellij);
    zellij.send_stdin(&keys::ctrl(']'));
    hidden(&zellij);
    terminal.output(b"DELAY-REDRAW");
    zellij.wait_until_quiet_for_up_to(
        "a manually dismissed delayed visit stays hidden",
        QUIET,
        |grid| grid.contains("DELAY-REDRAW") && !overlay(grid),
    );
    zellij.send_stdin(&keys::ESC);
    hidden(&zellij);
    zellij.quit();
}
