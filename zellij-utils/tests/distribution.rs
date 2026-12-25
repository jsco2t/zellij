use std::path::{Path, PathBuf};
use std::sync::Once;

use zellij_utils::consts::{
    system_default_config_dir, ZELLIJ_CACHE_DIR, ZELLIJ_PLUGIN_PERMISSIONS_CACHE, ZELLIJ_TMP_DIR,
    ZELLIJ_TMP_LOG_FILE,
};
use zellij_utils::distribution::{
    self, Distribution, DistributionError, DistributionLayout, DistributionPlugin,
};
use zellij_utils::home::{home_config_dir, system_data_dir};
use zellij_utils::input::config::Config;
use zellij_utils::input::layout::{Layout, RunPlugin};
use zellij_utils::input::plugins::PluginConfig;

const NAME: &str = "testdist";
fn sidebar_factory() -> Box<dyn zellij_utils::components::Component> {
    Box::new(TestComponent(1))
}
fn replacement_factory() -> Box<dyn zellij_utils::components::Component> {
    Box::new(TestComponent(2))
}
struct TestComponent(u32);
impl zellij_utils::components::Component for TestComponent {
    fn call(
        &mut self,
        _: zellij_utils::components::Callback,
    ) -> zellij_utils::data::RenderResponse {
        zellij_utils::data::RenderResponse::Slots(vec![self.0])
    }
}
fn descriptor(
    factory: zellij_utils::components::Factory,
) -> zellij_utils::components::ComponentDescriptor {
    zellij_utils::components::ComponentDescriptor {
        factory,
        shared: false,
        workers: &[],
    }
}
const REMOVED_BUILTIN: &str = "about";
const REPLACED_BUILTIN: &str = "strider";
const UNTOUCHED_BUILTIN: &str = "bars";

const BUNDLED_CONFIG: &str = r#"
plugins {
    sidebar location="zellij:sidebar"
}
default_layout "bundled"
scroll_buffer_size 4321
"#;

const BUNDLED_LAYOUT: &str = r#"
layout {
    pane
    pane size=1 borderless=true {
        plugin location="sidebar"
    }
}
"#;

const BUNDLED_SWAP_LAYOUT: &str = r#"
swap_tiled_layout name="bundled swap" {
    tab max_panes=1 { pane }
}
"#;

const CLI_STACK_SIZE: usize = 16 * 1024 * 1024;

fn on_large_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(CLI_STACK_SIZE)
        .spawn(f)
        .expect("failed to spawn the cli test thread")
        .join()
        .expect("the cli test thread panicked")
}

static INSTALL: Once = Once::new();

fn install() {
    INSTALL.call_once(|| {
        distribution::set_distribution(
            Distribution::new(NAME, "9.9.9")
                .with_display_name("Test Distribution")
                .with_plugin("sidebar", descriptor(sidebar_factory))
                .without_plugin(REMOVED_BUILTIN)
                .without_plugin(REPLACED_BUILTIN)
                .with_plugin(REPLACED_BUILTIN, descriptor(replacement_factory))
                .with_config(BUNDLED_CONFIG)
                .with_layout(
                    DistributionLayout::new("bundled", BUNDLED_LAYOUT)
                        .with_swap_layout(BUNDLED_SWAP_LAYOUT),
                ),
        )
        .expect("the test distribution should install");
    });
}

#[test]
fn the_installed_distribution_is_reported() {
    install();
    let distribution = distribution::distribution();
    assert!(!distribution.is_stock_zellij());
    assert_eq!(distribution.name, NAME);
    assert_eq!(distribution.display_name, "Test Distribution");
    assert_eq!(distribution.version, "9.9.9");
}

#[test]
fn a_distribution_may_only_be_installed_once() {
    install();
    assert_eq!(
        distribution::set_distribution(Distribution::new("other", "0.0.0")),
        Err(DistributionError::AlreadySet)
    );
}

#[test]
fn bundled_plugins_are_addressable_as_builtins() {
    install();
    assert!(distribution::is_builtin_plugin_name("sidebar"));
    assert!(distribution::is_builtin_plugin_name(UNTOUCHED_BUILTIN));
    assert!(distribution::is_builtin_plugin_name(REPLACED_BUILTIN));
    assert!(!distribution::is_builtin_plugin_name(REMOVED_BUILTIN));
    assert!(!distribution::is_builtin_plugin_name("not-a-plugin"));
}

#[test]
fn custom_components_and_overrides_retain_their_native_factories() {
    install();
    for (name, marker) in [("sidebar", 1), (REPLACED_BUILTIN, 2)] {
        let descriptor =
            distribution::builtin_component_descriptor(name).expect("native factory registered");
        let mut component = (descriptor.factory)();
        assert_eq!(
            component.call(zellij_utils::components::Callback::ClientConnected(1)),
            zellij_utils::data::RenderResponse::Slots(vec![marker])
        );
    }
    assert!(distribution::builtin_component_descriptor(UNTOUCHED_BUILTIN).is_none());
}

#[test]
fn a_removed_builtin_no_longer_resolves() {
    install();
    let run_plugin =
        RunPlugin::from_url(&format!("zellij:{}", REMOVED_BUILTIN)).expect("the url should parse");
    assert!(
        PluginConfig::from_run_plugin(&run_plugin).is_none(),
        "'{}' was removed and should not resolve",
        REMOVED_BUILTIN
    );
}

#[test]
fn own_and_removed_plugins_are_listed_separately() {
    install();
    let mut own = distribution::own_plugin_names();
    own.sort();
    assert_eq!(own, vec!["sidebar", REPLACED_BUILTIN]);
    assert_eq!(
        distribution::removed_builtin_plugin_names(),
        vec![REMOVED_BUILTIN]
    );
}

#[test]
fn registered_components_include_custom_and_stock_and_exclude_removed_names() {
    install();
    let names = distribution::builtin_plugin_names();
    assert!(names.contains(&"sidebar"));
    assert!(names.contains(&REPLACED_BUILTIN));
    assert!(names.contains(&UNTOUCHED_BUILTIN));
    assert!(!names.contains(&REMOVED_BUILTIN));
}

#[test]
fn the_bundled_config_is_layered_over_zellij_defaults() {
    install();
    let config = Config::from_default_assets().expect("the layered config should parse");

    assert!(
        config.plugins.aliases.contains_key("sidebar"),
        "the bundled alias should be present"
    );
    assert!(
        config.plugins.aliases.contains_key("tab-bar"),
        "Zellij's default aliases should survive the layering"
    );
    assert_eq!(
        config.options.default_layout,
        Some(PathBuf::from("bundled")),
        "a bundled option should override Zellij's default"
    );
    assert_eq!(config.options.scroll_buffer_size, Some(4321));
    assert!(
        !config.keybinds.0.is_empty(),
        "Zellij's default keybinds should survive the layering"
    );
}

#[test]
fn a_bundled_layout_is_addressable_by_name() {
    install();
    let (description, layout, swap_layout) =
        Layout::stringified_from_default_assets(Path::new("bundled"))
            .expect("the bundled layout should be found");
    assert_eq!(description, "bundled layout");
    assert_eq!(layout, BUNDLED_LAYOUT);
    let (swap_description, swap_layout) = swap_layout.expect("the swap layout should be present");
    assert_eq!(swap_description, "bundled swap layout");
    assert_eq!(swap_layout, BUNDLED_SWAP_LAYOUT);
}

#[test]
fn zellijs_own_layouts_are_still_addressable() {
    install();
    let (_, layout, _) = Layout::stringified_from_default_assets(Path::new("compact"))
        .expect("Zellij's compact layout should still be found");
    assert!(layout.contains("compact-bar"));
}

#[cfg(unix)]
#[test]
fn every_path_is_named_after_the_distribution() {
    install();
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
            path.contains(NAME),
            "the {} should be named after the distribution, got '{}'",
            what,
            path
        );
        assert!(
            !path.contains("zellij"),
            "the {} should not refer to zellij, got '{}'",
            what,
            path
        );
    }
}

#[cfg(unix)]
#[test]
fn the_paths_the_distribution_spells_itself_are_its_own() {
    install();
    assert!(home_config_dir()
        .expect("a home dir")
        .ends_with(format!(".config/{}", NAME)));
    assert_eq!(
        system_default_config_dir(),
        PathBuf::from("/etc").join(NAME)
    );
    assert!(system_data_dir().ends_with(format!("share/{}", NAME)));
    assert!(ZELLIJ_TMP_LOG_FILE.ends_with(format!("{}.log", NAME)));
    assert!(ZELLIJ_CACHE_DIR.ends_with(NAME));
}

#[test]
fn the_command_is_named_after_the_distribution() {
    install();
    let (name, version) = on_large_stack(|| {
        let command = zellij_utils::cli::CliArgs::command_for_distribution();
        (
            command.get_name().to_owned(),
            command.get_version().map(|v| v.to_string()),
        )
    });
    assert_eq!(name, NAME);
    assert_eq!(
        version.expect("a version should be set"),
        format!("9.9.9 (tessera {})", zellij_utils::consts::VERSION)
    );
}

#[test]
fn a_plugin_declared_by_the_distribution_carries_its_own_factory() {
    install();
    let sidebar = distribution::distribution()
        .plugins
        .iter()
        .find(|plugin: &&DistributionPlugin| plugin.name == "sidebar")
        .expect("the sidebar plugin should be registered");
    assert!(sidebar.descriptor.is_some());
}
