//! The Laravel Rust integration, behind the `laravel` feature.
//!
//! Everything that touches the framework's API lives in this module so beta changes stay local. The core
//! ([`crate::validate_rule`], [`crate::glob_match`], [`crate::import`]) never depends on it.

mod commands;
mod config;
mod middleware;
mod models;
mod provider;
mod service;

pub use commands::{MissingSort, list_missing_urls, prune_missing_urls, sync_redirects};
pub use config::{DEFAULT_IGNORE_PATTERNS, Redirect404Config};
pub use middleware::handle_404_redirect;
pub use models::{MissingUrl, Redirect};
pub use provider::Redirect404ServiceProvider;
pub use service::{RedirectService, RedirectTarget, RequestInfo};
