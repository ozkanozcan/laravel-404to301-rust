//! Turn 404 responses into 301/302 redirects and keep track of the URLs that are missing, for
//! [Laravel Rust](https://laravel.com/rust). The counterpart of the PHP package `ozkanozcan/laravel-404-to-301`.
//!
//! The crate has two layers:
//!
//! - The **core** ([`validate_rule`], [`glob_match`], [`import::parse`], [`InvalidRedirect`], [`Lang`]) does not
//!   depend on any framework and compiles with `--no-default-features`. It validates rules (no `javascript:` targets,
//!   no redirect to itself), matches the ignore patterns and reads CSV/JSON rule files.
//! - The **`laravel` feature** (on by default) adds the integration in [`integration`]: the `Redirect` and
//!   `MissingUrl` models and their migrations, the [`handle_404_redirect`](integration::handle_404_redirect)
//!   middleware, the [`RedirectService`](integration::RedirectService) singleton, the `redirect:missing`,
//!   `redirect:prune-missing` and `redirect:sync` commands and the [`Redirect404ServiceProvider`].
//!
//! ```
//! use laravel_404to301::{InvalidRedirect, validate_rule};
//!
//! assert!(validate_rule("/old-page", "/new-page", 301).is_ok());
//! assert!(matches!(
//!     validate_rule("/old-page", "javascript:alert(1)", 301),
//!     Err(InvalidRedirect::UnsafeTarget(_))
//! ));
//! ```

mod error;
mod glob;
pub mod import;
pub mod lang;
mod rules;

#[cfg(feature = "laravel")]
pub mod integration;

pub use error::{ImportError, InvalidRedirect, Result};
pub use glob::glob_match;
pub use lang::Lang;
pub use rules::{
    ALLOWED_CODES, ChainWalk, MAX_CHAIN, MAX_COLUMN_LEN, MAX_NOTE_LEN, Visit, is_circular, is_safe_target,
    is_valid_code, location, normalize_path, normalize_rule_path, target_path, truncate_chars, validate_rule,
    validate_source, validate_target,
};

#[cfg(feature = "laravel")]
pub use integration::{
    DEFAULT_IGNORE_PATTERNS, MissingSort, MissingUrl, Redirect, Redirect404Config, Redirect404ServiceProvider,
    RedirectService, RedirectTarget, RequestInfo, handle_404_redirect,
};
