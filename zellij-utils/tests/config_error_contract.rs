use miette::{Diagnostic, GraphicalReportHandler};
use zellij_utils::input::config::{Config, ConfigError, KdlError};
use zellij_utils::input::layout::Layout;

fn details(error: &ConfigError) -> &KdlError {
    match error {
        ConfigError::KdlError(details) => details,
        other => panic!("expected a labeled KDL diagnostic, got {:?}", other),
    }
}

fn assert_source_and_label(error: &KdlError, name: &str, text: &str) {
    let source = error.src.as_ref().expect("the source must remain attached");
    assert_eq!(source.name(), name);
    assert_eq!(source.inner(), text);
    let offset = error.offset.unwrap();
    let len = error.len.unwrap();
    assert!(len > 0 && offset + len <= text.len());
    let labels: Vec<_> = error.labels().unwrap().collect();
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].offset(), offset);
    assert_eq!(labels[0].len(), len);
    assert_eq!(labels[0].label(), Some(error.error_message.as_str()));
    let mut report = String::new();
    GraphicalReportHandler::new()
        .render_report(&mut report, error)
        .unwrap();
    assert!(report.contains(name), "{}", report);
    assert!(report.contains(&error.error_message), "{}", report);
}

#[test]
fn configuration_errors_keep_result_moves_small() {
    // Recursive parsers pass Result values on both successful and failing paths.
    assert!(
        std::mem::size_of::<ConfigError>() <= 128,
        "rich diagnostics should not enlarge every parser Result: {} bytes",
        std::mem::size_of::<ConfigError>()
    );
}

#[test]
fn malformed_configuration_keeps_its_message_source_and_label() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.kdl");
    let input = "themes {\n broken {\n terminal_colors {\n red 9\n }\n }\n}\n";
    std::fs::write(&path, input).unwrap();
    let error = Config::from_path(&path, None).unwrap_err();
    let error = details(&error);
    assert_eq!(
        error.error_message,
        "red must be given as rgb or as a hex string: a palette index would resolve \
         through the very table it is defining"
    );
    assert_source_and_label(error, path.to_str().unwrap(), input);
    assert!(input[error.offset.unwrap()..][..error.len.unwrap()].contains("red 9"));
}

#[test]
fn malformed_layout_keeps_its_message_source_and_layout_help() {
    let input = "layout {\n pane border_style=\"squiggly\"\n}\n";
    let error = Layout::from_kdl(input, Some("layout.kdl".to_owned()), None, None).unwrap_err();
    let error = details(&error);
    assert!(error
        .error_message
        .contains("Unknown line style: 'squiggly'"));
    assert_source_and_label(error, "layout.kdl", input);
    assert!(error
        .help()
        .unwrap()
        .to_string()
        .contains("creating-a-layout.html"));
}

#[test]
fn diagnostic_factories_clone_and_serde_preserve_the_existing_contract() {
    let config = ConfigError::new_kdl_error("bad config".to_owned(), 2, 3);
    assert_eq!(details(&config).error_message, "bad config");
    assert_eq!(details(&config).offset, Some(2));
    assert_eq!(details(&config).len, Some(3));
    assert!(details(&config).src.is_none());

    let layout = ConfigError::new_layout_kdl_error("bad layout".to_owned(), 4, 5);
    let diagnostic = details(&layout)
        .clone()
        .add_src("layout.kdl".to_owned(), "bad layout".to_owned());
    let copy = diagnostic.clone();
    assert_eq!(copy, diagnostic);
    assert!(copy.src.is_none(), "cloning deliberately drops the source");
    let json = serde_json::to_value(&diagnostic).unwrap();
    assert_eq!(json["error_message"], "bad layout");
    assert_eq!(json["offset"], 4);
    assert_eq!(json["len"], 5);
    assert!(json.get("src").is_none());
    let restored: KdlError = serde_json::from_value(json).unwrap();
    assert_eq!(restored, diagnostic);
    assert!(restored.src.is_none());
    assert_eq!(restored.help_message, diagnostic.help_message);
}
