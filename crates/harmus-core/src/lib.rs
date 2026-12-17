//! harmus-core — the Harmus agent core.
//!
//! The coding-agent engine, extracted from the upstream
//! coding-agent package and rebuilt in Rust for Harmus: the agent loop,
//! built-in tools, session persistence, markdown context loading
//! (`harmus.md` and friends), `.harmusignore`, and the model provider
//! layer (local + API).
//!
//! Harmus is a product of Carendil.

pub mod agent;
pub mod config;
pub mod context;
pub mod ignore;
pub mod providers;
pub mod rpc;
pub mod session;
pub mod system;
pub mod tools;
pub mod types;
pub mod util;

/// Core crate version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Product display name.
pub const PRODUCT: &str = "Harmus";
/// Vendor.
pub const VENDOR: &str = "Carendil";
/// Agent directory name (project and global).
pub const AGENT_DIR: &str = ".harmus";
