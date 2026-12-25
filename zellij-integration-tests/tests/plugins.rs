#![cfg(unix)]

use zellij_integration_tests::{CliCaller, TestRunner, TERMINAL_SIZE};
use zellij_utils::cli::CliAction;

#[test]
fn native_plugins_load_in_background_on_startup_without_a_permission_prompt() {
    let mut zellij = TestRunner::new(TERMINAL_SIZE)
        .with_config(
            r#"
            plugins { background-fixture location="zellij:fixture-plugin-for-tests"; }
            load_plugins { "background-fixture"; }
        "#,
        )
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.output(b"$ ");
    let grid = zellij.wait_until("background native component loaded", |grid| {
        grid.tab_bar_appears() && grid.status_bar_appears()
    });
    assert!(!grid.contains("Allow? (y/n)"));
    let args = format!(
        "command=write,session={},pane={}",
        zellij.session_name(),
        terminal.terminal_id()
    );
    // Broadcast to existing components: this cannot auto-load a missing fixture.
    zellij
        .run_cli_pipe(
            CliAction::Pipe {
                name: Some("session_pane_command".to_owned()),
                payload: None,
                args: Some(args.parse().unwrap()),
                plugin: None,
                plugin_configuration: None,
                force_launch_plugin: false,
                skip_plugin_cache: false,
                floating_plugin: None,
                in_place_plugin: None,
                plugin_cwd: None,
                plugin_title: None,
                popup: None,
                popup_no_focus: false,
                popup_capture_all_keys: false,
                popup_outside_click: None,
            },
            CliCaller {
                pane_id: None,
                stdin: None,
            },
        )
        .wait_for_exit();
    terminal.wait_for_stdin(
        "the background native component handled its pipe",
        |input| String::from_utf8_lossy(input).contains("typed by the fixture"),
    );
    zellij.quit();
}
