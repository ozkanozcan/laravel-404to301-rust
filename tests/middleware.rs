//! The middleware, through real requests.
#![cfg(feature = "laravel")]

mod common;

use laravel::Application;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel_404to301::{MissingUrl, Redirect};

async fn with_env(vars: &[(&'static str, &'static str)]) -> Application {
    let mut builder = common::configure().with_env("REDIRECT_404_CACHE_TTL", "0");

    for &(key, value) in vars {
        builder = builder.with_env(key, value);
    }

    common::migrated(builder.create()).await
}

async fn rule(app: &Application, from_url: &'static str, to_url: &'static str, code: u16, is_active: bool) {
    app.scope(async || {
        create!(Redirect {
            from_url,
            to_url,
            redirect_code: code,
            is_active
        })
        .await?;

        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

async fn hits(app: &Application, from_url: &str) -> u64 {
    app.scope(async || {
        Ok::<_, laravel::Error>(
            Redirect::query()
                .filter(Redirect::from_url.eq(from_url.to_owned()))
                .first()
                .await?
                .expect("the rule")
                .hits,
        )
    })
    .await
    .unwrap()
}

async fn missing_count(app: &Application) -> u64 {
    app.scope(async || Ok::<_, laravel::Error>(MissingUrl::query().count().await?))
        .await
        .unwrap()
}

// redirects

#[tokio::test]
async fn a_matching_rule_redirects_with_a_301() {
    let app = common::app().await;

    rule(&app, "/old-page", "/new-page", 301, true).await;

    app.get("/old-page")
        .await
        .assert_status(301)
        .assert_header("location", "/new-page");
}

#[tokio::test]
async fn the_rules_status_code_is_used() {
    let app = common::app().await;

    rule(&app, "/temp-page", "/target", 302, true).await;
    rule(&app, "/moved", "/there", 308, true).await;

    app.get("/temp-page").await.assert_status(302);
    app.get("/moved").await.assert_status(308);
}

#[tokio::test]
async fn external_targets_are_allowed() {
    let app = common::app().await;

    rule(&app, "/away", "https://example.com/landing?a=1", 301, true).await;

    app.get("/away")
        .await
        .assert_status(301)
        .assert_header("location", "https://example.com/landing?a=1");
}

#[tokio::test]
async fn a_relative_target_is_rooted() {
    let app = common::app().await;

    rule(&app, "/old", "new-page", 301, true).await;

    app.get("/old").await.assert_header("location", "/new-page");
}

#[tokio::test]
async fn the_query_string_is_ignored_for_matching_and_dropped_from_the_redirect() {
    let app = common::app().await;

    rule(&app, "/old-page", "/new-page", 301, true).await;

    app.get("/old-page?utm_source=mail&page=2")
        .await
        .assert_status(301)
        .assert_header("location", "/new-page");
}

#[tokio::test]
async fn doubled_leading_slashes_are_collapsed_like_the_php_middleware() {
    let app = common::app().await;

    rule(&app, "/old-page", "/new-page", 301, true).await;

    app.get("//old-page").await.assert_status(301);
}

#[tokio::test]
async fn head_requests_are_redirected_too() {
    let app = common::app().await;

    rule(&app, "/old-page", "/new-page", 301, true).await;

    app.request(laravel::http::Method::HEAD, "/old-page")
        .await
        .assert_status(301);
}

#[tokio::test]
async fn other_methods_are_left_alone() {
    let app = common::app().await;

    rule(&app, "/submit-missing", "/new", 301, true).await;
    rule(&app, "/submit", "/new", 301, true).await;

    app.post("/submit-missing").await.assert_status(404);
    app.post("/submit").await.assert_status(404);
    assert_eq!(missing_count(&app).await, 0);
}

// pass-through

#[tokio::test]
async fn non_404_responses_pass_through_even_with_a_rule() {
    let app = common::app().await;

    rule(&app, "/some-page", "/target", 301, true).await;

    app.get("/some-page").await.assert_status(200).assert_see("still here");
    assert_eq!(hits(&app, "/some-page").await, 0);
}

#[tokio::test]
async fn a_route_that_aborts_with_404_is_redirected() {
    let app = common::app().await;

    rule(&app, "/gone", "/moved", 301, true).await;

    app.get("/gone")
        .await
        .assert_status(301)
        .assert_header("location", "/moved");
}

#[tokio::test]
async fn an_inactive_rule_is_not_used() {
    let app = common::app().await;

    rule(&app, "/inactive", "/target", 301, false).await;

    app.get("/inactive").await.assert_status(404);
}

#[tokio::test]
async fn a_404_without_a_rule_stays_a_404() {
    let app = common::app().await;

    app.get("/no-rule").await.assert_status(404);
}

#[tokio::test]
async fn the_middleware_does_nothing_when_disabled() {
    let app = with_env(&[("REDIRECT_404_ENABLED", "false")]).await;

    rule(&app, "/old-page", "/new-page", 301, true).await;

    app.get("/old-page").await.assert_status(404);
    assert_eq!(missing_count(&app).await, 0);
}

// ignore patterns

#[tokio::test]
async fn ignored_paths_are_neither_redirected_nor_recorded() {
    let app = common::app().await;

    rule(&app, "/style.css", "/new.css", 301, true).await;

    for path in [
        "/style.css",
        "/app.js",
        "/favicon.ico",
        "/robots.txt",
        "/.well-known/security.txt",
        "/IMG/LOGO.PNG",
    ] {
        app.get(path).await.assert_status(404);
    }

    assert_eq!(missing_count(&app).await, 0);
}

#[tokio::test]
async fn the_ignore_patterns_can_be_changed_from_the_environment() {
    let app = with_env(&[("REDIRECT_404_IGNORE_PATTERNS", "/legacy/*,*.bak")]).await;

    rule(&app, "/style.css", "/new.css", 301, true).await;

    app.get("/style.css").await.assert_status(301);
    app.get("/legacy/x").await.assert_status(404);
    app.get("/old.bak").await.assert_status(404);
    assert_eq!(missing_count(&app).await, 0);
}

// logging

#[tokio::test]
async fn a_missing_url_is_recorded_with_its_request_details() {
    let app = common::app().await;

    app.get("/unmatched-path?x=1")
        .header("referer", "https://google.com/search")
        .header("user-agent", "TestAgent/1.0")
        .await
        .assert_status(404);
    app.get("/unmatched-path").await.assert_status(404);

    let row = app
        .scope(async || {
            MissingUrl::query()
                .filter(MissingUrl::url.eq("/unmatched-path".to_owned()))
                .first()
                .await
        })
        .await
        .unwrap()
        .expect("the missing URL");

    assert_eq!(row.hit_count, 2);
    assert!(row.last_seen_at.is_some());
    // The second request sent no headers, so the first one's values stay.
    assert_eq!(row.referer.as_deref(), Some("https://google.com/search"));
    assert_eq!(row.user_agent.as_deref(), Some("TestAgent/1.0"));
}

#[tokio::test]
async fn a_missing_url_is_not_recorded_when_the_database_log_is_off() {
    let app = with_env(&[("REDIRECT_404_DB_LOG", "false")]).await;

    app.get("/no-record").await.assert_status(404);

    assert_eq!(missing_count(&app).await, 0);
}

#[tokio::test]
async fn a_redirected_path_is_not_recorded_as_missing() {
    let app = common::app().await;

    rule(&app, "/old-page", "/new-page", 301, true).await;
    app.get("/old-page").await.assert_status(301);

    assert_eq!(missing_count(&app).await, 0);
}

// hit counter

#[tokio::test]
async fn every_redirect_increments_the_hit_counter() {
    let app = common::app().await;

    rule(&app, "/count-me", "/target", 301, true).await;

    for _ in 0..3 {
        app.get("/count-me").await.assert_status(301);
    }

    assert_eq!(hits(&app, "/count-me").await, 3);
}

// security

#[tokio::test]
async fn an_unsafe_target_that_bypassed_the_hooks_is_never_sent() {
    let app = common::app().await;

    app.scope(async || {
        db::table("redirects")
            .insert(db::values! {
                from_url: "/evil",
                to_url: "javascript:alert(1)",
                redirect_code: 301,
                hits: 0,
                is_active: true,
            })
            .await?;
        db::table("redirects")
            .insert(db::values! {
                from_url: "/evil-data",
                to_url: "data:text/html,x",
                redirect_code: 301,
                hits: 0,
                is_active: true,
            })
            .await?;
        db::table("redirects")
            .insert(db::values! {
                from_url: "/bad-code",
                to_url: "/ok",
                redirect_code: 42,
                hits: 0,
                is_active: true,
            })
            .await?;

        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();

    for path in ["/evil", "/evil-data", "/bad-code"] {
        let response = app.get(path).await;

        response.assert_status(404).assert_header_missing("location");
    }

    assert_eq!(hits(&app, "/evil").await, 0);
}

#[tokio::test]
async fn a_failing_database_never_breaks_the_response() {
    let app = common::configure().with_env("REDIRECT_404_CACHE_TTL", "0").create();

    // The tables do not exist: the lookup fails, the original 404 is returned.
    app.get("/anything").await.assert_status(404);
    app.get("/exists").await.assert_status(200);
}

#[tokio::test]
async fn the_global_middleware_can_be_removed_to_place_it_yourself() {
    let app = common::migrated(
        common::configure()
            .with_middleware(|middleware, _| {
                middleware.remove::<laravel_404to301::handle_404_redirect>();
            })
            .create(),
    )
    .await;

    rule(&app, "/old-page", "/new-page", 301, true).await;

    app.get("/old-page").await.assert_status(404);
}
