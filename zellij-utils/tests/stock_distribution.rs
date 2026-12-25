use std::path::{Path, PathBuf};

use zellij_utils::consts::{
    system_default_config_dir, ZELLIJ_CACHE_DIR, ZELLIJ_PLUGIN_PERMISSIONS_CACHE, ZELLIJ_TMP_DIR,
    ZELLIJ_TMP_LOG_FILE,
};
use zellij_utils::distribution::{self, ZELLIJ_BUILTIN_PLUGIN_NAMES};
use zellij_utils::home::{home_config_dir, system_data_dir};
use zellij_utils::input::config::Config;
use zellij_utils::input::layout::{Layout, RunPlugin};
use zellij_utils::input::plugins::PluginConfig;

#[test]
fn the_default_distribution_is_tessera() {
    let distribution = distribution::distribution();
    assert!(distribution.is_stock_zellij());
    assert_eq!(distribution.name, "tessera");
    assert_eq!(distribution.display_name, "Tessera");
    assert_eq!(distribution.version, zellij_utils::consts::VERSION);
    assert_eq!(distribution.version, "0.1.0");
}

#[test]
fn stock_tessera_bundles_nothing_of_its_own() {
    assert!(distribution::own_plugin_names().is_empty());
    assert!(distribution::removed_builtin_plugin_names().is_empty());
    assert!(distribution::bundled_config().is_none());
    assert!(distribution::builtin_layout("anything").is_none());
}

#[test]
fn every_builtin_plugin_resolves_and_nothing_else_does() {
    for name in ZELLIJ_BUILTIN_PLUGIN_NAMES {
        assert!(
            distribution::is_builtin_plugin_name(name),
            "'{}' should be a builtin",
            name
        );
        let run_plugin =
            RunPlugin::from_url(&format!("zellij:{}", name)).expect("the url should parse");
        let plugin = PluginConfig::from_run_plugin(&run_plugin)
            .unwrap_or_else(|| panic!("'{}' should resolve to a plugin", name));
        assert!(plugin.is_builtin());
        assert!(distribution::builtin_component_descriptor(name).is_none());
    }
    assert!(!distribution::is_builtin_plugin_name("sidebar"));
    for legacy_name in ["tab-bar", "status-bar", "compact-bar", "link"] {
        let run_plugin =
            RunPlugin::from_url(&format!("zellij:{}", legacy_name)).expect("the url should parse");
        let plugin = PluginConfig::from_run_plugin(&run_plugin)
            .unwrap_or_else(|| panic!("'{}' should redirect to the bars plugin", legacy_name));
        assert_eq!(plugin.location.display(), "zellij:bars");
        assert_eq!(
            plugin
                .initial_userspace_configuration
                .inner()
                .get("role")
                .map(|s| s.as_str()),
            Some(legacy_name)
        );
    }
    let unknown = RunPlugin::from_url("zellij:sidebar").expect("the url should parse");
    assert!(PluginConfig::from_run_plugin(&unknown).is_none());
}

#[test]
fn the_default_config_is_zellijs_own() {
    let config = Config::from_default_assets().expect("the default config should parse");
    for name in [
        "tab-bar",
        "status-bar",
        "strider",
        "compact-bar",
        "session-manager",
        "configuration",
        "plugin-manager",
        "about",
        "sidebar",
    ] {
        assert!(
            config.plugins.aliases.contains_key(name),
            "the '{}' alias should be present",
            name
        );
    }
    let sidebar = &config.plugins.aliases["sidebar"];
    assert_eq!(sidebar.location.display(), "zellij:bars");
    assert_eq!(
        sidebar
            .configuration
            .inner()
            .get("role")
            .map(String::as_str),
        Some("sidebar")
    );
    assert_eq!(config.options.default_layout, None);
}

#[test]
fn only_zellijs_own_layouts_are_addressable() {
    for name in ["default", "compact", "strider", "classic", "welcome"] {
        assert!(
            Layout::stringified_from_default_assets(Path::new(name)).is_ok(),
            "'{}' should be a builtin layout",
            name
        );
    }
    assert!(Layout::stringified_from_default_assets(Path::new("bundled")).is_err());
}

#[cfg(unix)]
#[test]
fn every_default_path_uses_the_tessera_namespace() {
    let paths: Vec<(&str, PathBuf)> = vec![
        ("home config dir", home_config_dir().expect("a home dir")),
        ("system config dir", system_default_config_dir()),
        ("system data dir", system_data_dir()),
        ("cache dir", ZELLIJ_CACHE_DIR.clone()),
        ("permissions cache", ZELLIJ_PLUGIN_PERMISSIONS_CACHE.clone()),
        ("tmp dir", ZELLIJ_TMP_DIR.clone()),
        ("log file", ZELLIJ_TMP_LOG_FILE.clone()),
    ];
    for (what, path) in paths {
        let path = path.display().to_string().to_lowercase();
        assert!(
            path.contains("tessera"),
            "the {} should be named after tessera, got '{}'",
            what,
            path
        );
    }
}

#[cfg(unix)]
#[test]
fn default_paths_use_the_new_executable_name() {
    assert!(home_config_dir()
        .expect("a home dir")
        .ends_with(".config/tessera"));
    assert_eq!(system_default_config_dir(), PathBuf::from("/etc/tessera"));
    assert!(system_data_dir().ends_with("share/tessera"));
    assert!(ZELLIJ_TMP_LOG_FILE.ends_with("tessera.log"));
    assert!(ZELLIJ_TMP_DIR
        .file_name()
        .expect("the tmp dir should have a file name")
        .to_string_lossy()
        .starts_with("tessera-"));
}

#[cfg(target_os = "linux")]
#[test]
fn the_platform_directories_are_lowercase_on_linux() {
    assert!(ZELLIJ_CACHE_DIR.ends_with("tessera"));
    assert!(ZELLIJ_PLUGIN_PERMISSIONS_CACHE.ends_with("tessera/permissions.kdl"));
}

#[cfg(target_os = "macos")]
#[test]
fn the_platform_directories_use_the_tessera_bundle_id_on_macos() {
    assert!(ZELLIJ_CACHE_DIR.ends_with("org.tessera.Tessera"));
    assert!(ZELLIJ_PLUGIN_PERMISSIONS_CACHE.ends_with("org.tessera.Tessera/permissions.kdl"));
}

#[test]
fn the_command_is_named_tessera_and_carries_its_version() {
    let (name, version) = std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let command = zellij_utils::cli::CliArgs::command_for_distribution();
            (
                command.get_name().to_owned(),
                command.get_version().map(|v| v.to_string()),
            )
        })
        .expect("failed to spawn the cli test thread")
        .join()
        .expect("the cli test thread panicked");
    assert_eq!(name, "tessera");
    assert_eq!(
        version.expect("a version should be set"),
        zellij_utils::consts::VERSION
    );
}

#[test]
fn stock_application_id_is_distinct_from_upstream() {
    assert_eq!(distribution::app_id(), "org.tessera.Tessera");
}

#[test]
fn socket_recovery_keeps_the_tessera_namespace() {
    let message =
        zellij_utils::sessions::session_listing_error_message(std::io::ErrorKind::PermissionDenied);
    assert!(
        message.contains("ZELLIJ_SOCKET_DIR=/tmp/tessera-$USER tessera"),
        "{}",
        message
    );
    assert!(!message.contains("/tmp/zellij-"), "{}", message);
}

#[test]
fn help_and_nested_examples_use_the_tessera_command() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let mut command = zellij_utils::cli::CliArgs::command_for_distribution();
            fn check(command: &mut clap::Command) {
                let help = command.render_long_help().to_string();
                assert!(!help.contains("zellij "), "{}", help);
                assert!(!help.contains("Zellij"), "{}", help);
                for child in command.get_subcommands_mut() {
                    check(child);
                }
            }
            check(&mut command);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn stock_environment_probe() {
    let Ok(mode) = std::env::var("TESSERA_TEST_NAMESPACE_PROBE") else {
        return;
    };
    let socket = &*zellij_utils::consts::ZELLIJ_SOCK_DIR;
    if mode == "override" {
        assert_eq!(
            socket,
            &PathBuf::from("/tmp/tessera-explicit-override/contract_version_1")
        );
        assert_eq!(
            zellij_utils::envs::get_session_name().unwrap(),
            "legacy-session"
        );
        assert_eq!(
            zellij_utils::envs::get_session_id().as_deref(),
            Some("legacy-id")
        );
    } else {
        assert!(socket.to_string_lossy().contains("tessera"), "{:?}", socket);
        assert!(!socket.to_string_lossy().contains("zellij"), "{:?}", socket);
        assert!(zellij_utils::envs::get_session_name().is_err());
        assert!(zellij_utils::envs::get_session_id().is_none());
    }
}

#[cfg(unix)]
#[test]
fn legacy_overrides_are_explicit_and_defaults_are_isolated_in_fresh_processes() {
    for mode in ["override", "default"] {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", "stock_environment_probe", "--nocapture"]);
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("ZELLIJ") {
                child.env_remove(key);
            }
        }
        child.env("TESSERA_TEST_NAMESPACE_PROBE", mode);
        child.env("XDG_RUNTIME_DIR", "/tmp/tessera-runtime-test");
        if mode == "override" {
            child.env("ZELLIJ_SOCKET_DIR", "/tmp/tessera-explicit-override");
            child.env("ZELLIJ_SESSION_NAME", "legacy-session");
            child.env("ZELLIJ_SESSION_ID", "legacy-id");
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{}: {}{}",
            mode,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
