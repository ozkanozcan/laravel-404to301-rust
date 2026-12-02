//! The `Redirect` and `MissingUrl` models against the framework's in-memory SQLite, with the package's migrations.

#![cfg(feature = "laravel")]

mod common;

use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel_404to301::{MissingUrl, Redirect};

#[tokio::test]
async fn migrations_create_both_tables() {
    let app = common::app().await;

    app.assert_database_count("redirects", 0).await;
    app.assert_database_count("missing_urls", 0).await;
}

#[tokio::test]
async fn a_rule_gets_the_column_defaults() -> laravel::Result<()> {
    let app = common::app().await;

    app.scope(async || {
        let rule = create!(Redirect {
            from_url: "/old-page",
            to_url: "/new-page"
        })
        .await?;

        assert_eq!(rule.redirect_code, 301);
        assert_eq!(rule.hits, 0);
        assert!(rule.is_active);
        assert_eq!(rule.note, None);
        assert!(rule.created_at.is_some());

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn redirect_code_and_is_active_are_typed() -> laravel::Result<()> {
    let app = common::app().await;

    app.scope(async || {
        let rule = create!(Redirect {
            from_url: "/cast-test",
            to_url: "/target",
            redirect_code: 302_u16,
            is_active: false,
        })
        .await?;
        let found = Redirect::find_or_fail(rule.id).await?;

        assert_eq!(found.redirect_code, 302);
        assert!(!found.is_active);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn hits_are_incremented_in_sql() -> laravel::Result<()> {
    let app = common::app().await;

    app.scope(async || {
        let mut rule = create!(Redirect {
            from_url: "/old-page",
            to_url: "/new-page",
            hits: 5_u64
        })
        .await?;

        update!(rule { hits += 1 }).await?;

        assert_eq!(Redirect::find_or_fail(rule.id).await?.hits, 6);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn from_url_is_unique() -> laravel::Result<()> {
    let app = common::app().await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/dup",
            to_url: "/a"
        })
        .await?;

        assert!(
            create!(Redirect {
                from_url: "/dup",
                to_url: "/b"
            })
            .await
            .is_err()
        );

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn the_hooks_refuse_invalid_rules_on_create() -> laravel::Result<()> {
    let app = common::app().await;

    app.scope(async || {
        let circular = create!(Redirect {
            from_url: "/same",
            to_url: "/same"
        })
        .await;
        assert!(circular.unwrap_err().to_string().contains("Circular redirect"));

        let code = create!(Redirect {
            from_url: "/a",
            to_url: "/b",
            redirect_code: 200_u16
        })
        .await;
        assert!(code.unwrap_err().to_string().contains("Invalid redirect code [200]"));

        let script = create!(Redirect {
            from_url: "/a",
            to_url: "javascript:alert(1)"
        })
        .await;
        assert!(script.unwrap_err().to_string().contains("Unsafe redirect target"));

        let data = create!(Redirect {
            from_url: "/a",
            to_url: "data:text/html,x"
        })
        .await;
        assert!(data.is_err());

        let source = create!(Redirect {
            from_url: "no-slash",
            to_url: "/b"
        })
        .await;
        assert!(source.is_err());

        assert_eq!(Redirect::query().count().await?, 0);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn the_hooks_refuse_invalid_rules_on_update() -> laravel::Result<()> {
    let app = common::app().await;

    app.scope(async || {
        let mut rule = create!(Redirect {
            from_url: "/a",
            to_url: "/b"
        })
        .await?;

        assert!(update!(rule { to_url: "/a" }).await.is_err());
        assert!(
            update!(rule {
                to_url: "javascript:alert(1)"
            })
            .await
            .is_err()
        );
        assert!(update!(rule { redirect_code: 999_u16 }).await.is_err());

        update!(rule {
            to_url: "https://example.com/new",
            redirect_code: 308_u16
        })
        .await?;

        let found = Redirect::find_or_fail(rule.id).await?;
        assert_eq!(found.to_url, "https://example.com/new");
        assert_eq!(found.redirect_code, 308);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[tokio::test]
async fn a_missing_url_has_defaults_and_a_unique_url() -> laravel::Result<()> {
    let app = common::app().await;

    app.scope(async || {
        let missing = create!(MissingUrl {
            url: "/missing-test-url",
            referer: "https://google.com"
        })
        .await?;

        assert_eq!(missing.hit_count, 1);
        assert_eq!(missing.referer.as_deref(), Some("https://google.com"));
        assert_eq!(missing.user_agent, None);
        assert!(
            create!(MissingUrl {
                url: "/missing-test-url"
            })
            .await
            .is_err()
        );

        Ok::<_, laravel::Error>(())
    })
    .await
}
