//! The three console commands.
#![cfg(feature = "laravel")]

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::Application;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel_404to301::{MissingUrl, Redirect};

static FILES: AtomicUsize = AtomicUsize::new(0);

/// A file that is removed when the value is dropped.
struct TempFile(PathBuf);

impl TempFile {
    fn new(extension: &str, contents: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "redirect404-{}-{}.{extension}",
            std::process::id(),
            FILES.fetch_add(1, Ordering::Relaxed)
        ));

        std::fs::write(&path, contents).expect("the temporary file should be writable");

        Self(path)
    }

    fn arg(&self) -> String {
        format!("'{}'", self.0.display())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn missing_url(app: &Application, url: &'static str, hits: u64, days_ago: Option<i64>) {
    app.scope(async || {
        let seen = days_ago.map(|days| laravel::now().minus(days.days()).timestamp());

        db::table("missing_urls")
            .insert(db::values! {
                url: url,
                referer: "https://google.com",
                hit_count: hits,
                last_seen_at: seen,
            })
            .await?;

        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

async fn rules(app: &Application) -> Vec<(String, String, u16, bool, Option<String>)> {
    app.scope(async || {
        Ok::<_, laravel::Error>(
            Redirect::query()
                .order_by(Redirect::id.asc())
                .get()
                .await?
                .into_iter()
                .map(|rule| {
                    (
                        rule.from_url,
                        rule.to_url,
                        rule.redirect_code,
                        rule.is_active,
                        rule.note,
                    )
                })
                .collect(),
        )
    })
    .await
    .unwrap()
}

// redirect:missing

#[tokio::test]
async fn missing_shows_a_message_when_there_are_no_records() {
    let app = common::app().await;

    app.command("redirect:missing")
        .await
        .assert_successful()
        .assert_error_output_contains("No missing URLs recorded yet.");
}

#[tokio::test]
async fn missing_displays_a_table() {
    let app = common::app().await;

    missing_url(&app, "/missing-test-url", 5, Some(0)).await;

    app.command("redirect:missing")
        .await
        .assert_successful()
        .assert_output_contains("Missing URLs")
        .assert_output_contains("/missing-test-url")
        .assert_output_contains("https://google.com")
        .assert_error_output_contains("Showing 1 record(s)");
}

#[tokio::test]
async fn missing_honours_limit_min_hits_and_sort() {
    let app = common::app().await;

    missing_url(&app, "/few", 1, Some(1)).await;
    missing_url(&app, "/many", 9, Some(5)).await;
    missing_url(&app, "/recent", 3, Some(0)).await;

    app.command("redirect:missing --min-hits 2")
        .await
        .assert_successful()
        .assert_output_missing("/few")
        .assert_output_contains("/many")
        .assert_output_contains("/recent");

    app.command("redirect:missing --limit 1")
        .await
        .assert_output_contains("/many")
        .assert_output_missing("/recent")
        .assert_output_missing("/few");

    app.command("redirect:missing --limit 1 --sort last_seen_at")
        .await
        .assert_output_contains("/recent")
        .assert_output_missing("/many");

    app.command("redirect:missing --limit 1 --sort created_at")
        .await
        .assert_successful();
    app.command("redirect:missing --sort nonsense").await.assert_failed();
}

#[tokio::test]
async fn missing_shortens_long_referers() {
    let app = common::app().await;
    let referer = format!("https://example.com/{}", "x".repeat(100));

    app.scope(async || {
        create!(MissingUrl {
            url: "/with-referer",
            referer: referer.clone()
        })
        .await?;

        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();

    app.command("redirect:missing")
        .await
        .assert_successful()
        .assert_output_contains("...")
        .assert_output_missing(&referer);
}

// redirect:prune-missing

#[tokio::test]
async fn prune_deletes_old_records() {
    let app = common::app().await;

    missing_url(&app, "/old-404", 1, Some(31)).await;
    missing_url(&app, "/never-seen", 1, None).await;
    missing_url(&app, "/recent-404", 1, Some(5)).await;

    app.command("redirect:prune-missing --days 30")
        .await
        .assert_successful()
        .assert_error_output_contains("Deleted 2 missing URL record(s) older than 30 days.");

    app.assert_database_missing("missing_urls", json!({ "url": "/old-404" }))
        .await;
    app.assert_database_missing("missing_urls", json!({ "url": "/never-seen" }))
        .await;
    app.assert_database_has("missing_urls", json!({ "url": "/recent-404" }))
        .await;
}

#[tokio::test]
async fn prune_uses_thirty_days_by_default() {
    let app = common::app().await;

    missing_url(&app, "/old-404", 1, Some(31)).await;
    missing_url(&app, "/recent-404", 1, Some(29)).await;

    app.command("redirect:prune-missing").await.assert_successful();

    app.assert_database_count("missing_urls", 1).await;
}

#[tokio::test]
async fn prune_dry_run_deletes_nothing() {
    let app = common::app().await;

    missing_url(&app, "/old-404", 1, Some(31)).await;

    app.command("redirect:prune-missing --days 30 --dry-run")
        .await
        .assert_successful()
        .assert_error_output_contains("[Dry run] Would delete 1 missing URL record(s)");

    app.assert_database_has("missing_urls", json!({ "url": "/old-404" }))
        .await;
}

#[tokio::test]
async fn prune_reports_when_there_is_nothing_to_delete() {
    let app = common::app().await;

    missing_url(&app, "/recent-404", 1, Some(1)).await;

    app.command("redirect:prune-missing")
        .await
        .assert_successful()
        .assert_error_output_contains("No missing URL records older than 30 days found.");
}

// redirect:sync

#[tokio::test]
async fn sync_imports_a_json_file() {
    let app = common::app().await;
    let file = TempFile::new(
        "json",
        r#"[{"from_url":"/old-json-1","to_url":"/new-json-1","redirect_code":301},
            {"from_url":"/old-json-2","to_url":"/new-json-2","redirect_code":302,"note":"temp"}]"#,
    );

    app.command(&format!("redirect:sync {}", file.arg()))
        .await
        .assert_successful()
        .assert_error_output_contains("Parsed 2 row(s)")
        .assert_error_output_contains("Imported: 2");

    assert_eq!(
        rules(&app).await,
        vec![
            ("/old-json-1".into(), "/new-json-1".into(), 301, true, None),
            (
                "/old-json-2".into(),
                "/new-json-2".into(),
                302,
                true,
                Some("temp".into())
            ),
        ]
    );
}

#[tokio::test]
async fn sync_imports_a_csv_file_with_the_default_code() {
    let app = common::app().await;
    let file = TempFile::new(
        "csv",
        "from_url,to_url,redirect_code,is_active\n/old-csv-1,/new-csv-1,301,\n/old-csv-2,/new-csv-2,,true\n/old-csv-3,/x,302,false",
    );

    app.command(&format!("redirect:sync {}", file.arg()))
        .await
        .assert_successful();

    assert_eq!(
        rules(&app).await,
        vec![
            ("/old-csv-1".into(), "/new-csv-1".into(), 301, true, None),
            ("/old-csv-2".into(), "/new-csv-2".into(), 301, true, None),
            ("/old-csv-3".into(), "/x".into(), 302, false, None),
        ]
    );
}

#[tokio::test]
async fn sync_uses_the_configured_default_code() {
    let app = common::migrated(
        common::configure()
            .with_env("REDIRECT_404_DEFAULT_CODE", "302")
            .create(),
    )
    .await;
    let file = TempFile::new("csv", "from_url,to_url\n/a,/b");

    app.command(&format!("redirect:sync {}", file.arg()))
        .await
        .assert_successful();

    assert_eq!(rules(&app).await[0].2, 302);
}

#[tokio::test]
async fn sync_updates_existing_rules_and_keeps_their_hits() {
    let app = common::app().await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/a",
            to_url: "/old-target",
            hits: 7_u64
        })
        .await?;

        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();

    let file = TempFile::new("csv", "from_url,to_url,redirect_code\n/a,/new-target,302");

    app.command(&format!("redirect:sync {}", file.arg()))
        .await
        .assert_successful();

    assert_eq!(
        rules(&app).await,
        vec![("/a".into(), "/new-target".into(), 302, true, None)]
    );
    app.assert_database_has("redirects", json!({ "from_url": "/a", "hits": 7 }))
        .await;
}

#[tokio::test]
async fn sync_dry_run_writes_nothing() {
    let app = common::app().await;
    let file = TempFile::new("json", r#"[{"from_url":"/a","to_url":"/b"}]"#);

    app.command(&format!("redirect:sync {} --dry-run", file.arg()))
        .await
        .assert_successful()
        .assert_error_output_contains("[Dry run] Would import 1 rule(s).");

    app.assert_database_count("redirects", 0).await;
}

#[tokio::test]
async fn sync_aborts_before_writing_anything_when_a_row_is_invalid() {
    let app = common::app().await;
    let file = TempFile::new(
        "json",
        r#"[{"from_url":"/good","to_url":"/fine"},
            {"from_url":"/bad","to_url":"/bad"},
            {"from_url":"/worse","to_url":"javascript:alert(1)"},
            {"from_url":"/code","to_url":"/x","redirect_code":200},
            {"from_url":"nope","to_url":"/x"},
            "not an object"]"#,
    );

    app.command(&format!("redirect:sync {}", file.arg()))
        .await
        .assert_failed()
        .assert_error_output_contains("Row 2: Circular redirect")
        .assert_error_output_contains("Row 3: Unsafe redirect target")
        .assert_error_output_contains("Row 4: Invalid redirect code [200]")
        .assert_error_output_contains("Row 5: Invalid from_url")
        .assert_error_output_contains("Row 6: Malformed row")
        .assert_error_output_contains("Nothing was imported");

    app.assert_database_count("redirects", 0).await;
}

#[tokio::test]
async fn sync_skips_invalid_rows_with_skip_errors() {
    let app = common::app().await;
    let file = TempFile::new(
        "json",
        r#"[{"from_url":"/good","to_url":"/fine"},{"from_url":"/bad","to_url":"/bad"},{"from_url":"/also-good","to_url":"/ok"}]"#,
    );

    app.command(&format!("redirect:sync {} --skip-errors", file.arg()))
        .await
        .assert_successful()
        .assert_error_output_contains("Row 2: Circular redirect")
        .assert_error_output_contains("Imported: 2. Skipped: 1.");

    assert_eq!(rules(&app).await.len(), 2);
}

#[tokio::test]
async fn sync_rejects_redirect_loops_inside_the_file_and_against_the_database() {
    let app = common::app().await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/existing",
            to_url: "/existing-target"
        })
        .await?;

        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();

    let file = TempFile::new(
        "csv",
        "from_url,to_url\n/a,/b\n/b,/a\n/existing-target,/existing\n/fine,/elsewhere",
    );

    app.command(&format!("redirect:sync {} --skip-errors", file.arg()))
        .await
        .assert_successful()
        .assert_error_output_contains("Redirect loop detected: /a -> /b -> /a")
        .assert_error_output_contains("Redirect loop detected: /existing-target -> /existing -> /existing-target")
        .assert_error_output_contains("Imported: 1. Skipped: 3.");

    assert_eq!(rules(&app).await.len(), 2);
}

#[tokio::test]
async fn sync_reads_csv_files_with_a_byte_order_mark_and_trims_values() {
    let app = common::app().await;
    let file = TempFile::new("csv", "\u{feff}from_url , to_url\n /a , /b \n");

    app.command(&format!("redirect:sync {}", file.arg()))
        .await
        .assert_successful();

    assert_eq!(rules(&app).await, vec![("/a".into(), "/b".into(), 301, true, None)]);
}

#[tokio::test]
async fn sync_reports_unreadable_files() {
    let app = common::app().await;

    app.command("redirect:sync /definitely/not/here.csv")
        .await
        .assert_failed()
        .assert_error_output_contains("File not found: /definitely/not/here.csv");

    let unsupported = TempFile::new("xml", "<a/>");

    app.command(&format!("redirect:sync {}", unsupported.arg()))
        .await
        .assert_failed()
        .assert_error_output_contains("Unsupported file type [xml]. Use .csv or .json");

    let broken = TempFile::new("json", r#"{"from_url":"/a"}"#);

    app.command(&format!("redirect:sync {}", broken.arg()))
        .await
        .assert_failed()
        .assert_error_output_contains("Invalid JSON structure");
}

#[tokio::test]
async fn sync_forgets_cached_lookups_so_new_rules_apply_at_once() {
    let app = common::migrated(common::configure().with_env("REDIRECT_404_CACHE_TTL", "600").create()).await;

    // The path is cached as a miss first.
    app.get("/cached-miss").await.assert_status(404);

    let file = TempFile::new("json", r#"[{"from_url":"/cached-miss","to_url":"/target"}]"#);

    app.command(&format!("redirect:sync {}", file.arg()))
        .await
        .assert_successful();

    app.get("/cached-miss").await.assert_status(301);
}
