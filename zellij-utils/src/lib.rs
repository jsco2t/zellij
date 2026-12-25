pub mod attention;
pub mod cli;
pub mod client_server_contract;
pub mod components;
pub mod consts;
pub mod data;
pub mod desktop_integration;
pub mod diagnostics;
pub mod distribution;
pub mod envs;
pub mod errors;
pub mod graphemes;
pub mod home;
#[cfg(not(windows))]
mod home_unix;
#[cfg(windows)]
mod home_windows;
pub mod input;
pub mod kdl;
pub mod nested_session_contract;
pub mod pane_size;
pub mod plugin_api;
pub mod position;
pub mod prompt;
pub mod remote;
pub mod session_events;
pub mod session_history;
pub mod session_serialization;
pub mod setup;
pub mod shared;
pub mod structured_render;

pub mod app_control;
pub mod channels; // Requires tokio
pub mod common_path;
pub mod downloader; // Requires tokio
pub mod ipc; // Requires interprocess
pub mod logging; // Requires log4rs
pub mod nested_session;
pub mod pane_mirror;
#[cfg(windows)]
pub mod pipe_access;
#[cfg(windows)]
pub mod pipe_pairs;
pub mod remote_http;
pub mod remote_mirror;
pub mod remote_servers;
pub mod remote_session_tokens;
pub mod session_index;
pub mod session_link;
pub mod sessions;

// TODO(hartan): Remove this re-export for the next minor release.
pub use ::prost;

// Vendored libraries
pub mod vendored;
