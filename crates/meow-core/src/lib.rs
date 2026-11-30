//! UI-independent domain and client layer for meow-desktop.
//!
//! The desktop binary depends on this crate; this crate never depends on GPUI.
//! That boundary keeps the meow API contract, quota parsing and view-model
//! logic testable without a window server.

pub mod api;
pub mod error;
pub mod model;
pub mod quota;
pub mod region;
pub mod selection;
pub mod state;

pub use api::{MeowClient, TrafficTotals};
pub use error::ApiError;
pub use model::{
    ConfigResponse, DelaySample, GroupKind, PRIMARY_GROUP, ProxiesResponse, ProxyInfo, RawProxy,
    Snapshot, VersionInfo, is_builtin_node,
};
pub use quota::{Expiry, ExpiryDate, Quota, TrafficAmount, is_info_node, parse_quota};
pub use region::{display_name, region_code, region_matches, split_flag};
pub use selection::{
    Selection, SwitchError, SwitchTarget, ensure_selector_group, resolve_switch, validate_switch,
};
pub use state::{
    Model, NodeRow, SidebarSection, SwitchRequest, TrafficState, format_bytes, format_speed,
    relative_time,
};
