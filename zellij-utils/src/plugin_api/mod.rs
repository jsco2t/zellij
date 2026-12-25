pub mod action;
pub mod attention;
pub mod diagnostics;
pub mod event;
pub mod input_mode;
pub mod key;
pub(crate) mod keybinding_metadata;
pub mod pane_frame_style;
pub mod prompt;
pub mod resize;
pub mod style;
// Shared metadata serialization is used by nested sessions, context menus and IPC.
// Component host commands and callbacks use the native Rust contract.
// NOTE: This code is currently out of order.
// Refer to [the PR introducing this change][1] to learn more about the reasons.
// TL;DR: When running `cargo release --dry-run` the build-script in zellij-utils is not executed
//        for unknown reasons, causing compilation to fail. To make a new release possible in the
//        meantime, we decided to temporarily include the protobuf plugin API definitions
//        statically.
//
// [1]: https://github.com/zellij-org/zellij/pull/2711#issuecomment-1695015818
// Preserve Prost message/oneof namespaces used by the plugin SDK.
#[allow(clippy::module_inception)]
pub mod generated_api {
    #[cfg(not(feature = "regenerate_protobuf"))]
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/prost/generated_plugin_api.rs"
    ));
    #[cfg(feature = "regenerate_protobuf")]
    include!(concat!(
        env!("OUT_DIR"),
        "/assets/prost/generated_plugin_api.rs"
    ));
}
