//! The service provider: config section, singleton, middleware registration and boot checks.
#![cfg(feature = "laravel")]

mod common;

use laravel::testing::prelude::*;
use laravel_404to301::{DEFAULT_IGNORE_PATTERNS, Redirect404Config, RedirectService};

#[tokio::test]
async fn the_config_section_has_the_php_defaults() {
    let app = common::configure().create();
    let config = app.config().section::<Redirect404Config>();

    assert!(config.enabled);
    assert!(config.log_missing);
    assert_eq!(config.log_channel, "daily");
    assert!(config.db_log_missing);
    assert_eq!(config.default_code, 301);
    assert_eq!(config.cache_ttl, 3600);
    assert_eq!(config.cache_prefix, "redirect404");
    assert_eq!(config.max_missing_urls, 10_000);
    assert_eq!(config.ignore_patterns, DEFAULT_IGNORE_PATTERNS);
    assert_eq!(config.ignore_patterns.len(), 18);
}

#[tokio::test]
async fn the_config_section_reads_the_environment() {
    let app = common::configure()
        .with_envs([
            ("REDIRECT_404_ENABLED", "false"),
            ("REDIRECT_404_LOG_MISSING", "false"),
            ("REDIRECT_404_LOG_CHANNEL", "slack"),
            ("REDIRECT_404_DB_LOG", "false"),
            ("REDIRECT_404_DEFAULT_CODE", "302"),
            ("REDIRECT_404_CACHE_TTL", "0"),
            ("REDIRECT_404_CACHE_PREFIX", "shop"),
            ("REDIRECT_404_IGNORE_PATTERNS", "*.bak,/private/*"),
            ("REDIRECT_404_MAX_MISSING_URLS", "50"),
        ])
        .create();
    let config = app.config().section::<Redirect404Config>();

    assert!(!config.enabled);
    assert!(!config.log_missing);
    assert_eq!(config.log_channel, "slack");
    assert!(!config.db_log_missing);
    assert_eq!(config.default_code, 302);
    assert_eq!(config.cache_ttl, 0);
    assert_eq!(config.cache_prefix, "shop");
    assert_eq!(config.ignore_patterns, ["*.bak", "/private/*"]);
    assert_eq!(config.max_missing_urls, 50);
}

#[tokio::test]
async fn the_service_is_a_singleton() {
    let app = common::configure().create();
    let first = app.resolve::<RedirectService>().await;
    let second = app.resolve::<RedirectService>().await;

    assert!(std::ptr::eq(&*first, &*second));
    assert_eq!(first.config().cache_prefix, "redirect404");
}

#[tokio::test]
async fn the_ignore_patterns_are_applied_by_the_config() {
    let config = Redirect404Config::default();

    assert!(config.is_ignored("/assets/app.css"));
    assert!(config.is_ignored("/.well-known/acme-challenge/x"));
    assert!(config.is_ignored("/favicon.ico"));
    assert!(config.is_ignored("/sitemap-posts.xml"));
    assert!(!config.is_ignored("/blog/post"));
}

#[tokio::test]
async fn booting_succeeds_with_a_valid_default_code() {
    common::configure()
        .create()
        .boot()
        .await
        .expect("the application should boot");
}

#[tokio::test]
async fn booting_fails_with_an_invalid_default_code() {
    let error = common::configure()
        .with_env("REDIRECT_404_DEFAULT_CODE", "200")
        .create()
        .boot()
        .await
        .expect_err("booting should fail")
        .to_string();

    assert!(error.contains("REDIRECT_404_DEFAULT_CODE"), "{error}");
    assert!(error.contains("Invalid redirect code [200]"), "{error}");
}

#[tokio::test]
async fn the_commands_are_registered() {
    let app = common::app().await;

    for command in ["redirect:missing", "redirect:prune-missing", "redirect:sync"] {
        app.command(&format!("{command} --help")).await.assert_successful();
    }
}

#[tokio::test]
async fn the_middleware_is_registered_unless_disabled() {
    let enabled = common::app().await;
    let disabled = common::migrated(common::configure().with_env("REDIRECT_404_ENABLED", "false").create()).await;

    enabled.get("/nothing-here").await.assert_status(404);
    disabled.get("/nothing-here").await.assert_status(404);
    enabled
        .assert_database_has("missing_urls", json!({ "url": "/nothing-here" }))
        .await;
    disabled.assert_database_count("missing_urls", 0).await;
}
