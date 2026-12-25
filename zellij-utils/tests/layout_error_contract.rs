use prost::Message;
use zellij_utils::{
    data::LayoutParsingError,
    input::layout::Layout,
    plugin_api::event::{
        ProtobufKdlErrorVariant, ProtobufLayoutParsingError, ProtobufLayoutParsingErrorType,
    },
};

fn fixture() -> serde_json::Value {
    serde_json::json!({"KdlError":{"kdl_error":{"error_message":"bad layout","offset":2,"len":3,"help_message":"help"},"file_name":"fixture.kdl","source_code":"layout {}\n"}})
}

#[test]
fn layout_error_json_and_protobuf_bytes_remain_compatible() {
    let error: LayoutParsingError = serde_json::from_value(fixture()).unwrap();
    assert_eq!(serde_json::to_value(&error).unwrap(), fixture());
    let wire: ProtobufLayoutParsingError = error.clone().try_into().unwrap();
    let bytes = b"\x0a\x31\x0a\x16\x0a\x0abad layout\x10\x02\x18\x03\x22\x04help\x12\x0bfixture.kdl\x1a\x0alayout {}\n";
    assert_eq!(wire.encode_to_vec(), bytes);
    let restored: LayoutParsingError = ProtobufLayoutParsingError::decode(bytes.as_slice())
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(restored, error);
    let missing = ProtobufLayoutParsingError {
        error_type: Some(ProtobufLayoutParsingErrorType::KdlError(
            ProtobufKdlErrorVariant {
                kdl_error: None,
                file_name: "fixture.kdl".into(),
                source_code: "layout {}\n".into(),
            },
        )),
    };
    assert_eq!(
        LayoutParsingError::try_from(missing).unwrap_err(),
        "Missing kdl_error"
    );
    assert_eq!(
        LayoutParsingError::try_from(ProtobufLayoutParsingError { error_type: None }).unwrap_err(),
        "Missing error_type"
    );
    let syntax = LayoutParsingError::SyntaxError;
    assert_eq!(
        serde_json::to_value(&syntax).unwrap(),
        serde_json::json!("SyntaxError")
    );
    let wire: ProtobufLayoutParsingError = syntax.clone().try_into().unwrap();
    assert_eq!(wire.encode_to_vec(), [18, 0]);
    assert_eq!(LayoutParsingError::try_from(wire).unwrap(), syntax);
}

#[test]
fn invalid_layout_listing_retains_source_file_message_and_span() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.kdl");
    let input = "layout {\n pane border_style=\"squiggly\"\n}\n";
    std::fs::write(&path, input).unwrap();
    let (_, errors) = Layout::list_available_layouts(Some(dir.path().into()), &None);
    let error = errors
        .into_iter()
        .find(|e| e.layout_name == "broken")
        .expect("invalid layouts must be reported")
        .error;
    let LayoutParsingError::KdlError {
        kdl_error,
        file_name,
        source_code,
    } = error
    else {
        panic!("expected the rich diagnostic")
    };
    assert_eq!(file_name, path.to_str().unwrap());
    assert_eq!(source_code, input);
    assert!(kdl_error
        .error_message
        .contains("Unknown line style: 'squiggly'"));
    assert!(kdl_error
        .help_message
        .as_ref()
        .unwrap()
        .contains("creating-a-layout.html"));
    let offset = kdl_error.offset.unwrap();
    let len = kdl_error.len.unwrap();
    assert!(len > 0 && offset + len <= input.len());
    assert!(input[offset..][..len].contains("squiggly"));
}

#[test]
fn layout_parse_failures_keep_result_moves_small() {
    assert!(
        std::mem::size_of::<LayoutParsingError>() <= 128,
        "layout error size: {}",
        std::mem::size_of::<LayoutParsingError>()
    );
}
