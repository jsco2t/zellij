//! Helper functions for querying cargo metadata
use anyhow::Context;
use serde_json::Value;
use xshell::{cmd, Shell};

/// Get cargo metadata for the workspace
pub fn get_cargo_metadata(sh: &Shell) -> anyhow::Result<Value> {
    let cargo = crate::cargo().context("Failed to find cargo executable")?;
    let metadata_json = cmd!(sh, "{cargo} metadata --format-version 1 --no-deps")
        .read()
        .context("Failed to run cargo metadata")?;

    serde_json::from_str(&metadata_json).context("Failed to parse cargo metadata JSON")
}

pub const TERMINAL_FEATURE: &str = "terminal";
pub const PACKAGING_FEATURES: &[&str] = &["system_fonts", "regenerate_protobuf"];

pub fn get_features_without(
    sh: &Shell,
    crate_name: &str,
    excluded: &[&str],
) -> anyhow::Result<Option<String>> {
    features_without(&get_cargo_metadata(sh)?, crate_name, excluded)
}

fn features_without(
    metadata: &Value,
    crate_name: &str,
    excluded: &[&str],
) -> anyhow::Result<Option<String>> {
    let packages = metadata["packages"]
        .as_array()
        .context("Expected packages array in metadata")?;

    let mut main_default_features = Vec::new();
    for package in packages {
        let name = package["name"]
            .as_str()
            .context("Expected package name as string")?;

        if name == "tessera" {
            let features = package["features"]
                .as_object()
                .context("Expected features object")?;

            if let Some(default_features) = features.get("default").and_then(|v| v.as_array()) {
                for feature_value in default_features {
                    if let Some(feature_name) = feature_value.as_str() {
                        main_default_features.push(feature_name.to_string());
                    }
                }
            }
            break;
        }
    }

    for package in packages {
        let name = package["name"]
            .as_str()
            .context("Expected package name as string")?;

        // Handle the root crate case
        let matches_crate = if crate_name == "." {
            name == "tessera"
        } else {
            name == crate_name
        };

        if matches_crate {
            let features = package["features"]
                .as_object()
                .context("Expected features object")?;
            let crate_features: Vec<String> = features.keys().cloned().collect();

            return Ok(applicable_features(
                &main_default_features,
                &crate_features,
                excluded,
            ));
        }
    }

    Ok(None)
}

fn applicable_features(
    main_default_features: &[String],
    crate_features: &[String],
    excluded: &[&str],
) -> Option<String> {
    if !excluded
        .iter()
        .any(|feature| crate_features.iter().any(|owned| owned == feature))
    {
        return None;
    }

    let kept: Vec<&str> = main_default_features
        .iter()
        .map(String::as_str)
        .filter(|feature| !excluded.contains(feature))
        .filter(|feature| crate_features.iter().any(|owned| owned == feature))
        .collect();

    Some(kept.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(features: &[&str]) -> Vec<String> {
        features.iter().map(|f| f.to_string()).collect()
    }

    fn tessera_defaults() -> Vec<String> {
        owned(&["vendored_curl", "regenerate_protobuf", TERMINAL_FEATURE])
    }

    #[test]
    fn a_crate_without_the_excluded_feature_is_left_alone() {
        assert_eq!(
            applicable_features(
                &tessera_defaults(),
                &owned(&["vendored_curl"]),
                &[TERMINAL_FEATURE]
            ),
            None
        );
    }

    #[test]
    fn the_excluded_feature_is_dropped_and_the_rest_of_the_defaults_kept() {
        assert_eq!(
            applicable_features(
                &tessera_defaults(),
                &tessera_defaults(),
                &[TERMINAL_FEATURE]
            ),
            Some(format!("vendored_curl {}", "regenerate_protobuf"))
        );
    }

    #[test]
    fn excluding_both_leaves_only_the_features_neither_names() {
        assert_eq!(
            applicable_features(
                &tessera_defaults(),
                &tessera_defaults(),
                &["regenerate_protobuf", TERMINAL_FEATURE]
            ),
            Some("vendored_curl".to_owned())
        );
    }

    #[test]
    fn a_default_the_crate_does_not_have_is_not_offered_to_it() {
        assert_eq!(
            applicable_features(
                &tessera_defaults(),
                &owned(&["regenerate_protobuf", "unstable"]),
                &["regenerate_protobuf"]
            ),
            Some(String::new())
        );
    }

    fn metadata() -> Value {
        serde_json::json!({
            "packages": [
                {
                    "name": "tessera",
                    "features": {
                        "default": ["vendored_curl", "regenerate_protobuf", TERMINAL_FEATURE],
                        "vendored_curl": [],
                        "vendored_curl": [],
                        "unstable": [],
                        "regenerate_protobuf": [],
                        TERMINAL_FEATURE: [],
                    }
                },
                {
                    "name": "zellij-utils",
                    "features": { "vendored_curl": [], "regenerate_protobuf": [] }
                },
                {
                    "name": "zellij-terminal",
                    "features": {}
                }
            ]
        })
    }

    #[test]
    fn the_root_crate_is_addressed_by_its_directory() {
        assert_eq!(
            features_without(&metadata(), ".", &[TERMINAL_FEATURE]).unwrap(),
            Some(format!("vendored_curl {}", "regenerate_protobuf"))
        );
    }

    #[test]
    fn a_crate_carrying_the_excluded_feature_keeps_only_the_defaults_it_has() {
        assert_eq!(
            features_without(&metadata(), "zellij-utils", &["regenerate_protobuf"]).unwrap(),
            Some("vendored_curl".to_owned())
        );
    }

    #[test]
    fn a_featureless_crate_is_reported_as_unaffected() {
        assert_eq!(
            features_without(&metadata(), "zellij-terminal", &[TERMINAL_FEATURE]).unwrap(),
            None
        );
    }

    #[test]
    fn a_crate_that_is_not_in_the_workspace_is_unaffected_rather_than_an_error() {
        assert_eq!(
            features_without(&metadata(), "no-such-crate", &["regenerate_protobuf"]).unwrap(),
            None
        );
    }

    #[test]
    fn excluding_codegen_keeps_runtime_defaults() {
        assert_eq!(
            applicable_features(
                &tessera_defaults(),
                &owned(&["vendored_curl", "regenerate_protobuf"]),
                &["regenerate_protobuf"]
            ),
            Some("vendored_curl".to_owned())
        );
    }
}
