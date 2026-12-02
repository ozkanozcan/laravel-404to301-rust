//! `RedirectService`: lookups, the cache and missing-URL recording.

#![cfg(feature = "laravel")]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use laravel::Application;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel_404to301::{InvalidRedirect, MissingUrl, Redirect, RedirectService, RequestInfo};

fn info() -> RequestInfo {
    RequestInfo::new(
        Some("https://google.com"),
        Some("TestAgent"),
        Some("127.0.0.1".parse().unwrap()),
    )
}

async fn service(app: &Application) -> laravel::container::Inject<RedirectService> {
    app.resolve::<RedirectService>().await
}

async fn with_env(vars: &[(&'static str, &'static str)]) -> Application {
    let mut builder = common::configure();

    for &(key, value) in vars {
        builder = builder.with_env(key, value);
    }

    common::migrated(builder.create()).await
}

async fn missing(url: &str) -> laravel::Result<Option<MissingUrl>> {
    MissingUrl::query()
        .filter(MissingUrl::url.eq(url.to_owned()))
        .first()
        .await
}

// find_redirect

#[tokio::test]
async fn find_redirect_returns_the_active_rule() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/old",
            to_url: "/new"
        })
        .await?;

        let rule = service.find_redirect("/old").await?.expect("the rule should be found");

        assert_eq!(rule.to_url, "/new");
        assert_eq!(rule.redirect_code, 301);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn find_redirect_returns_none_without_a_rule_or_for_an_inactive_one() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/inactive",
            to_url: "/target",
            is_active: false
        })
        .await?;

        assert_eq!(service.find_redirect("/nowhere").await?, None);
        assert_eq!(service.find_redirect("/inactive").await?, None);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn matching_is_exact_and_case_sensitive() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/old",
            to_url: "/new"
        })
        .await?;

        assert_eq!(service.find_redirect("/old/").await?, None);
        assert_eq!(service.find_redirect("/OLD").await?, None);
        assert_eq!(service.find_redirect("/old?a=1").await?, None);

        Ok::<_, laravel::Error>(())
    })
    .await
}

// cache

#[tokio::test]
async fn find_redirect_caches_the_result() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_CACHE_TTL", "60")]).await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/cached",
            to_url: "/target"
        })
        .await?;

        assert!(service.find_redirect("/cached").await?.is_some());

        // Deleting the row proves the second call is served from the cache.
        Redirect::query()
            .filter(Redirect::from_url.eq("/cached".to_owned()))
            .delete()
            .await?;

        let second = service.find_redirect("/cached").await?.expect("the cached rule");

        assert_eq!(second.to_url, "/target");

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn find_redirect_caches_misses() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_CACHE_TTL", "60")]).await;
    let service = service(&app).await;

    app.scope(async || {
        assert_eq!(service.find_redirect("/will-miss").await?, None);

        create!(Redirect {
            from_url: "/will-miss",
            to_url: "/now-exists"
        })
        .await?;

        assert_eq!(service.find_redirect("/will-miss").await?, None);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn a_zero_ttl_always_reads_the_database() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        assert_eq!(service.find_redirect("/late").await?, None);

        create!(Redirect {
            from_url: "/late",
            to_url: "/target"
        })
        .await?;

        assert!(service.find_redirect("/late").await?.is_some());

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn forget_cache_clears_one_url() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_CACHE_TTL", "60")]).await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/forget-me",
            to_url: "/target"
        })
        .await?;
        create!(Redirect {
            from_url: "/keep-me",
            to_url: "/target"
        })
        .await?;
        service.find_redirect("/forget-me").await?;
        service.find_redirect("/keep-me").await?;

        Redirect::query().delete().await?;
        service.forget_cache("/forget-me").await?;

        assert_eq!(service.find_redirect("/forget-me").await?, None);
        assert!(service.find_redirect("/keep-me").await?.is_some());

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn flush_cache_drops_this_packages_entries_only() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_CACHE_TTL", "60")]).await;
    let service = service(&app).await;

    app.scope(async || {
        laravel::cache::put("unrelated", "kept", 10.minutes()).await?;
        create!(Redirect {
            from_url: "/a",
            to_url: "/target"
        })
        .await?;
        create!(Redirect {
            from_url: "/b",
            to_url: "/target"
        })
        .await?;
        service.find_redirect("/a").await?;
        service.find_redirect("/b").await?;

        Redirect::query().delete().await?;
        service.flush_cache().await?;

        assert_eq!(service.find_redirect("/a").await?, None);
        assert_eq!(service.find_redirect("/b").await?, None);
        assert_eq!(
            laravel::cache::get::<String>("unrelated").await?.as_deref(),
            Some("kept")
        );

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn a_hit_does_not_extend_the_cache_entry() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_CACHE_TTL", "60")]).await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/hot",
            to_url: "/old-target"
        })
        .await?;

        let rule = service.find_redirect("/hot").await?.expect("the rule");
        service.increment_hits(&rule).await?;

        assert_eq!(Redirect::find_or_fail(rule.id).await?.hits, 1);

        Ok::<_, laravel::Error>(())
    })
    .await?;

    app.travel(61.seconds());

    app.scope(async || {
        db::table("redirects")
            .filter(db::col("from_url").eq("/hot"))
            .update(db::values! { to_url: "/new-target" })
            .await?;

        let rule = service.find_redirect("/hot").await?.expect("the rule");

        assert_eq!(rule.to_url, "/new-target");

        Ok::<_, laravel::Error>(())
    })
    .await
}

// increment_hits

#[tokio::test]
async fn increment_hits_updates_the_row() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/hit-test",
            to_url: "/target"
        })
        .await?;

        let rule = service.find_redirect("/hit-test").await?.expect("the rule");
        service.increment_hits(&rule).await?;
        service.increment_hits(&rule).await?;

        assert_eq!(Redirect::find_or_fail(rule.id).await?.hits, 2);

        Ok::<_, laravel::Error>(())
    })
    .await
}

// record_missing

#[tokio::test]
async fn record_missing_writes_to_the_database_and_counts_repeats() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        service.record_missing("/missing-page", &info()).await;

        let first = missing("/missing-page").await?.expect("the row");
        assert_eq!(first.hit_count, 1);
        assert_eq!(first.referer.as_deref(), Some("https://google.com"));
        assert_eq!(first.user_agent.as_deref(), Some("TestAgent"));
        assert_eq!(first.ip_address.as_deref(), Some("127.0.0.1"));
        assert!(first.last_seen_at.is_some());

        service.record_missing("/missing-page", &info()).await;
        service.record_missing("/missing-page", &info()).await;

        assert_eq!(missing("/missing-page").await?.expect("the row").hit_count, 3);
        assert_eq!(MissingUrl::query().count().await?, 1);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn a_repeat_keeps_the_latest_referer_and_agent() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        service.record_missing("/moving", &info()).await;
        service
            .record_missing(
                "/moving",
                &RequestInfo::new(Some("https://bing.com"), Some("Other"), None),
            )
            .await;

        let row = missing("/moving").await?.expect("the row");

        assert_eq!(row.hit_count, 2);
        assert_eq!(row.referer.as_deref(), Some("https://bing.com"));
        assert_eq!(row.user_agent.as_deref(), Some("Other"));
        // The second request had no address, the first one's stays.
        assert_eq!(row.ip_address.as_deref(), Some("127.0.0.1"));

        service.record_missing("/moving", &RequestInfo::default()).await;

        let row = missing("/moving").await?.expect("the row");

        assert_eq!(row.hit_count, 3);
        assert_eq!(row.referer.as_deref(), Some("https://bing.com"));

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn record_missing_does_nothing_when_the_database_log_is_off() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_DB_LOG", "false")]).await;
    let service = service(&app).await;

    app.scope(async || {
        service.record_missing("/no-db", &info()).await;

        assert_eq!(MissingUrl::query().count().await?, 0);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn long_referers_and_agents_are_cut_to_the_column_size() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;
    let long = "ş".repeat(600);

    app.scope(async || {
        service
            .record_missing("/long-headers", &RequestInfo::new(Some(&long), Some(&long), None))
            .await;

        let row = missing("/long-headers").await?.expect("the row");

        assert_eq!(row.referer.as_deref().map(|referer| referer.chars().count()), Some(255));
        assert_eq!(row.user_agent.as_deref().map(|agent| agent.chars().count()), Some(255));

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn paths_that_do_not_fit_the_column_are_not_stored() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        service.record_missing(&format!("/{}", "a".repeat(300)), &info()).await;

        assert_eq!(MissingUrl::query().count().await?, 0);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn the_table_stops_growing_at_the_limit_but_known_urls_still_count() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_MAX_MISSING_URLS", "2")]).await;
    let service = service(&app).await;

    app.scope(async || {
        service.record_missing("/one", &info()).await;
        service.record_missing("/two", &info()).await;
        service.record_missing("/three", &info()).await;
        service.record_missing("/one", &info()).await;

        assert_eq!(MissingUrl::query().count().await?, 2);
        assert!(missing("/three").await?.is_none());
        assert_eq!(missing("/one").await?.expect("the row").hit_count, 2);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn a_zero_limit_means_no_limit() -> laravel::Result<()> {
    let app = with_env(&[("REDIRECT_404_MAX_MISSING_URLS", "0")]).await;
    let service = service(&app).await;

    app.scope(async || {
        for index in 0..5 {
            service.record_missing(&format!("/page-{index}"), &info()).await;
        }

        assert_eq!(MissingUrl::query().count().await?, 5);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buffer);

        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn capture() -> (Capture, tracing::subscriber::DefaultGuard) {
    let writer = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(writer.clone())
        .with_ansi(false)
        .finish();

    (writer, tracing::subscriber::set_default(subscriber))
}

#[tokio::test]
async fn record_missing_logs_a_warning_when_enabled() {
    let app = with_env(&[("REDIRECT_404_DB_LOG", "false"), ("REDIRECT_404_LOG_CHANNEL", "audit")]).await;
    let service = service(&app).await;
    let (output, _guard) = capture();

    service.record_missing("/log-me", &info()).await;

    let output = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();

    assert!(output.contains("WARN"), "{output}");
    assert!(output.contains("404 Not Found"), "{output}");
    assert!(output.contains("url=/log-me"), "{output}");
    assert!(output.contains("channel=audit"), "{output}");
}

#[tokio::test]
async fn record_missing_stays_quiet_when_the_log_is_off() {
    let app = with_env(&[("REDIRECT_404_DB_LOG", "false"), ("REDIRECT_404_LOG_MISSING", "false")]).await;
    let service = service(&app).await;
    let (output, _guard) = capture();

    service.record_missing("/silent", &info()).await;

    assert!(output.0.lock().unwrap().is_empty());
}

// loops

#[tokio::test]
async fn find_loop_follows_stored_rules() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/b",
            to_url: "/c"
        })
        .await?;
        create!(Redirect {
            from_url: "/c",
            to_url: "/a"
        })
        .await?;

        let found = service.find_loop("/a", "/b").await?;

        assert_eq!(
            found,
            Some(InvalidRedirect::Loop(vec![
                "/a".into(),
                "/b".into(),
                "/c".into(),
                "/a".into()
            ]))
        );
        assert_eq!(service.find_loop("/x", "/b").await?, None);
        assert_eq!(service.find_loop("/a", "https://example.com/a").await?, None);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn find_loop_gives_up_on_very_long_chains() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;

    app.scope(async || {
        for index in 0..15 {
            create!(Redirect {
                from_url: format!("/hop-{index}"),
                to_url: format!("/hop-{}", index + 1)
            })
            .await?;
        }

        assert!(matches!(
            service.find_loop("/start", "/hop-0").await?,
            Some(InvalidRedirect::Loop(_))
        ));

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn find_loop_prefers_pending_rules() -> laravel::Result<()> {
    let app = common::app().await;
    let service = service(&app).await;
    let pending = std::collections::HashMap::from([("/b".to_owned(), Some("/a".to_owned()))]);

    app.scope(async || {
        let found = service.find_loop_with("/a", "/b", &pending).await?;

        assert!(matches!(found, Some(InvalidRedirect::Loop(_))));

        Ok::<_, laravel::Error>(())
    })
    .await
}
