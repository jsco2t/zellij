#![cfg(unix)]

use zellij_integration_tests::inbox::{background_session_with, ATTENTION_CONFIG};
use zellij_integration_tests::{
    CliCaller, CliOutputHandle, FakePtyHandle, LayoutInfo, TestRunner, TestSession, TERMINAL_SIZE,
};
use zellij_utils::cli::CliAction;

const PERMISSION_PROMPT: &str = "Allow? (y/n)";
const TYPED: &str = "typed by the fixture";

fn fixture_plugin_url() -> String {
    "zellij:fixture-plugin-for-tests".to_owned()
}

fn start_with_the_fixture_plugin() -> TestSession {
    let layout = format!(
        r#"
        layout {{
            pane size=1 borderless=true {{
                plugin location="tab-bar"
            }}
            pane focus=true {{
                plugin location="{}"
            }}
            pane
            pane size=2 borderless=true {{
                plugin location="status-bar"
            }}
        }}
        "#,
        fixture_plugin_url()
    );
    let zellij = TestRunner::new(TERMINAL_SIZE)
        .with_layout(LayoutInfo::Stringified(layout))
        .start();
    let terminal = zellij.expect_pty_spawn();
    terminal.output(b"$ ");
    zellij.wait_until("the fixture plugin is running", |grid_snapshot| {
        !grid_snapshot.contains(PERMISSION_PROMPT)
            && grid_snapshot.contains("Rows:")
            && grid_snapshot.status_bar_appears()
    });
    zellij
}

fn write_into(zellij: &TestSession, session: &str, terminal: &FakePtyHandle) -> CliOutputHandle {
    let args = format!(
        "command=write,session={},pane={}",
        session,
        terminal.terminal_id()
    );
    let pipe = CliAction::Pipe {
        name: Some("session_pane_command".to_owned()),
        payload: None,
        args: Some(args.parse().unwrap()),
        plugin: Some(fixture_plugin_url()),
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
    };
    zellij.run_cli_pipe(
        pipe,
        CliCaller {
            pane_id: None,
            stdin: None,
        },
    )
}

#[test]
fn external_executable_locations_are_rejected() {
    for location in ["file:/tmp/component", "https://example.org/component"] {
        assert!(zellij_utils::input::layout::RunPlugin::from_url(location).is_err());
    }
}

#[test]
fn a_trusted_native_component_types_into_another_session() {
    let (other, terminal) = background_session_with(ATTENTION_CONFIG);
    let mut zellij = start_with_the_fixture_plugin();
    write_into(&zellij, other.session_name(), &terminal).wait_for_exit();
    terminal.wait_for_stdin("the plugin typed into the other session", |stdin| {
        String::from_utf8_lossy(stdin).contains(TYPED)
    });
    zellij.quit();
}
