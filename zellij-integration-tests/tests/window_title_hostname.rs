#![cfg(unix)]

use zellij_integration_tests::{
    claim_first_terminal_and_wait_for_prompt, split_right_and_wait_for_prompt, TestRunner,
    TestSession, TERMINAL_SIZE,
};
use zellij_utils::input::{actions::Action, options::Options};

fn last_title(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    text.rsplit("\x1b]0;")
        .next()?
        .split_once('\x07')
        .map(|(title, _)| title)
}

fn expect_title(zellij: &TestSession, title: &str) {
    zellij.wait_until_raw_output(&format!("exact terminal window title {title:?}"), |bytes| {
        last_title(bytes) == Some(title)
    });
}

fn normal_title(zellij: &TestSession, pane_title: &str) -> String {
    format!("{} | {pane_title}", zellij.session_name())
}

fn prefixed_title(zellij: &TestSession, pane_title: &str) -> String {
    format!(
        "[{}] {}",
        zellij_utils::session_index::hostname().unwrap(),
        normal_title(zellij, pane_title)
    )
}

#[test]
fn hostname_prefix_survives_title_updates_and_tiled_floating_focus() {
    let mut zellij = TestRunner::new(TERMINAL_SIZE)
        .with_config("window_title_hostname true")
        .start();
    let first = claim_first_terminal_and_wait_for_prompt(&zellij);
    first.output(b"\x1b]0;Normal Window Title\x07");
    expect_title(&zellij, &prefixed_title(&zellij, "Normal Window Title"));
    first.output("\x1b]2;編集中\x07".as_bytes());
    expect_title(&zellij, &prefixed_title(&zellij, "編集中"));
    let second = split_right_and_wait_for_prompt(&zellij);
    second.output(b"\x1b]0;Second title\x07");
    expect_title(&zellij, &prefixed_title(&zellij, "Second title"));
    zellij
        .main_client()
        .send_action(Action::TogglePaneEmbedOrFloating);
    second.output(b"\x1b]0;Floating title\x07");
    expect_title(&zellij, &prefixed_title(&zellij, "Floating title"));
    zellij
        .main_client()
        .send_action(Action::ToggleFloatingPanes);
    expect_title(&zellij, &prefixed_title(&zellij, "編集中"));
    zellij.quit();
}

#[test]
fn hostname_prefix_is_disabled_when_false_or_unset() {
    for config in ["", "window_title_hostname false"] {
        let mut zellij = TestRunner::new(TERMINAL_SIZE).with_config(config).start();
        let terminal = claim_first_terminal_and_wait_for_prompt(&zellij);
        terminal.output(b"\x1b]0;Normal Window Title\x07");
        expect_title(&zellij, &normal_title(&zellij, "Normal Window Title"));
        terminal.output(b"\x1b]0;Updated title\x07");
        expect_title(&zellij, &normal_title(&zellij, "Updated title"));
        zellij.quit();
    }
}

#[test]
fn hostname_prefix_changes_on_reload_without_a_new_pane_title() {
    let mut zellij = TestRunner::new(TERMINAL_SIZE)
        .with_config("window_title_hostname false")
        .start();
    let terminal = claim_first_terminal_and_wait_for_prompt(&zellij);
    terminal.output(b"\x1b]0;Unchanged title\x07");
    expect_title(&zellij, &normal_title(&zellij, "Unchanged title"));
    let path = zellij.config_file_path().unwrap();
    let original = std::fs::read_to_string(&path).unwrap();
    for enabled in [true, false, true] {
        let updated = original.replace(
            "window_title_hostname false",
            &format!("window_title_hostname {enabled}"),
        );
        let expected = if enabled {
            prefixed_title(&zellij, "Unchanged title")
        } else {
            normal_title(&zellij, "Unchanged title")
        };
        // The polling file watcher compares modification times at second precision.
        // Keep saving until it observes the edit, as other config-reload tests do.
        zellij_integration_tests::wait_for(
            &format!("config reload sets title {expected:?}"),
            || {
                std::fs::write(&path, &updated).unwrap();
                last_title(&zellij.raw_bytes()) == Some(&expected)
            },
        );
    }
    zellij.quit();
}

#[test]
fn hostname_prefix_cli_overrides_survive_options_transport() {
    for enabled in [true, false] {
        let mut zellij = TestRunner::new(TERMINAL_SIZE)
            .with_config(&format!("window_title_hostname {}", !enabled))
            .with_cli_options(Options {
                window_title_hostname: Some(enabled),
                ..Default::default()
            })
            .start();
        let terminal = claim_first_terminal_and_wait_for_prompt(&zellij);
        terminal.output(b"\x1b]0;CLI override\x07");
        let expected = if enabled {
            prefixed_title(&zellij, "CLI override")
        } else {
            normal_title(&zellij, "CLI override")
        };
        expect_title(&zellij, &expected);
        zellij.quit();
    }
}

#[test]
fn hostname_prefix_reaches_newly_attached_clients_and_watchers() {
    let mut zellij = TestRunner::new(TERMINAL_SIZE)
        .with_config("window_title_hostname true")
        .start();
    let terminal = claim_first_terminal_and_wait_for_prompt(&zellij);
    terminal.output(b"\x1b]0;Attached title\x07");
    let expected = prefixed_title(&zellij, "Attached title");
    expect_title(&zellij, &expected);
    let attached = zellij.attach_client(TERMINAL_SIZE);
    attached.wait_until_raw_output("attached client receives hostname prefix", |bytes| {
        last_title(bytes) == Some(&expected)
    });
    let watcher = zellij.attach_watcher(TERMINAL_SIZE);
    watcher.wait_until_raw_output("watcher receives hostname prefix", |bytes| {
        last_title(bytes) == Some(&expected)
    });
    terminal.output(b"\x1b]0;Updated watched title\x07");
    let expected = prefixed_title(&zellij, "Updated watched title");
    watcher.wait_until_raw_output("watcher receives updated hostname prefix", |bytes| {
        last_title(bytes) == Some(&expected)
    });
    expect_title(&zellij, &expected);
    attached.wait_until_raw_output(
        "attached client receives updated hostname prefix",
        |bytes| last_title(bytes) == Some(&expected),
    );
    drop(watcher);
    attached.detach();
    let reattached = zellij.attach_client(TERMINAL_SIZE);
    reattached.wait_until_raw_output(
        "reattached client receives unchanged hostname title",
        |bytes| last_title(bytes) == Some(&expected),
    );
    reattached.detach();
    zellij.quit();
}

#[test]
fn normal_window_titles_also_reach_newly_attached_clients() {
    let mut zellij = TestRunner::new(TERMINAL_SIZE)
        .with_config("window_title_hostname false")
        .start();
    let terminal = claim_first_terminal_and_wait_for_prompt(&zellij);
    terminal.output(b"\x1b]0;Normal attached title\x07");
    let expected = normal_title(&zellij, "Normal attached title");
    expect_title(&zellij, &expected);
    let attached = zellij.attach_client(TERMINAL_SIZE);
    attached.wait_until_raw_output("normal title reaches attached window", |bytes| {
        last_title(bytes) == Some(&expected)
    });
    drop(attached);
    zellij.quit();
}

#[test]
fn hostname_prefix_can_be_enabled_and_saved_from_the_configuration_screen() {
    use zellij_integration_tests::keys;
    let mut zellij = TestRunner::new(TERMINAL_SIZE).start();
    let terminal = claim_first_terminal_and_wait_for_prompt(&zellij);
    terminal.output(b"\x1b]0;Configured title\x07");
    expect_title(&zellij, &normal_title(&zellij, "Configured title"));
    zellij.send_stdin(&keys::ctrl('o'));
    zellij.send_stdin(&keys::key('c'));
    zellij.wait_until("configuration screen opens", |grid| {
        grid.contains("unsaved change")
    });
    zellij.send_stdin(&keys::key('/'));
    zellij.send_stdin(b"Hostname in window title");
    zellij.wait_until("hostname toggle appears in settings search", |grid| {
        grid.contains("Hostname in window title")
    });
    zellij.send_stdin(&keys::ENTER);
    zellij.send_stdin(&keys::SPACE);
    zellij.wait_until("hostname toggle is changed", |grid| {
        grid.contains("1 unsaved change")
    });
    zellij.send_stdin(&keys::ctrl('a'));
    zellij.wait_until("hostname toggle is saved", |grid| {
        grid.contains("Saved") && grid.contains("0 unsaved changes")
    });
    let config = std::fs::read_to_string(zellij.config_file_path().unwrap()).unwrap();
    assert!(config.contains("window_title_hostname true"));
    zellij.send_stdin(&keys::ESC);
    zellij.wait_until("settings search closes", |grid| {
        grid.contains("Clipboard and selection") && !grid.contains(" match")
    });
    zellij.send_stdin(&keys::ESC);
    expect_title(&zellij, &prefixed_title(&zellij, "Configured title"));
    zellij.quit();
}
