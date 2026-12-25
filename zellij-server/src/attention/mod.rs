pub mod peers;
pub mod program_status;
pub mod shell;
pub mod signals;
pub mod tracker;

pub use signals::PaneSignal;
pub use tracker::{now_ms, AttentionEvent, AttentionTracker, FrameMarker};

pub type AttentionTab = (usize, String, Vec<(zellij_utils::data::PaneId, String)>);
