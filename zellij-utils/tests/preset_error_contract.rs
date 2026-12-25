use std::collections::BTreeMap;
use zellij_utils::{
    data::KeybindPresetSource,
    input::{config::Config, keybind_presets::resolve_keybind_preset, options::Options},
};

#[test]
fn missing_preset_failure_retains_the_requested_source_and_message() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.kdl");
    let value = path.to_str().unwrap();
    let Err((active, message)) = resolve_keybind_preset(
        value,
        &BTreeMap::new(),
        None,
        Some(dir.path()),
        &Options::default(),
    ) else {
        panic!("missing preset must fail")
    };
    assert_eq!(active.info.name, value);
    assert_eq!(active.info.source, KeybindPresetSource::File);
    assert_eq!(active.error.as_deref(), Some(message.as_str()));
    assert!(active.values.is_empty());
    assert!(active.info.path.is_none());
}

#[test]
fn malformed_preset_failure_retains_its_path_and_config_fallback_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.kdl");
    let value = path.to_str().unwrap();
    std::fs::write(&path, "keybinds {\n invalid").unwrap();
    let Err((active, message)) = resolve_keybind_preset(
        value,
        &BTreeMap::new(),
        None,
        Some(dir.path()),
        &Options::default(),
    ) else {
        panic!("malformed preset must fail")
    };
    assert_eq!(active.info.name, value);
    assert_eq!(active.info.source, KeybindPresetSource::File);
    assert_eq!(active.info.path.as_deref(), Some(value));
    assert_eq!(active.error.as_deref(), Some(message.as_str()));
    assert!(active.values.is_empty());
    let mut config = Config::default();
    config.options.keybinds_preset = Some(value.into());
    config.resolve_keybinds();
    assert_eq!(&config.keybinds_layers.active, active.as_ref());
    assert_eq!(
        config.keybinds.as_ref(),
        &Config::default().preset_keybinds()
    );
}

#[test]
fn preset_resolution_errors_keep_failure_metadata_out_of_every_result() {
    let Err(error) = resolve_keybind_preset(
        "missing-contract-preset",
        &BTreeMap::new(),
        None,
        None,
        &Options::default(),
    ) else {
        panic!("missing preset must fail")
    };
    assert!(
        std::mem::size_of_val(&error) <= 128,
        "preset error size: {}",
        std::mem::size_of_val(&error)
    );
}

#[test]
fn an_empty_leader_retains_the_builtin_preset_identity_and_failure() {
    let values = BTreeMap::from([("primary".into(), "   ".into())]);
    let Err((active, message)) =
        resolve_keybind_preset("default", &values, None, None, &Options::default())
    else {
        panic!("empty leaders must fail")
    };
    assert_eq!(active.info.name, "default");
    assert_eq!(active.info.source, KeybindPresetSource::BuiltIn);
    assert!(active.info.path.is_none());
    assert!(active.values.is_empty());
    assert_eq!(
        message,
        "The value for primary is empty, but the preset uses {primary}"
    );
    assert_eq!(active.error.as_deref(), Some(message.as_str()));
}
