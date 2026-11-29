//! UI-independent service layer for the managed meow core.
//!
//! P0 only contains the config builder: the Rust port of
//! `meow-headless/build-config.rb`. Installer, subscription and lifecycle
//! modules are added in P1/P2.

pub mod config;

pub use config::{ConfigError, ConfigOptions, RegionRule, build_config};
