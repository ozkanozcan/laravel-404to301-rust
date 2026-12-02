//! Rules, paths, imports and the middleware, driven by `fixtures/redirects.json`, which the PHP package runs too.

#[cfg(feature = "laravel")]
mod common;

use laravel_404to301::import::{self, Format};
use laravel_404to301::{
    glob_match, is_valid_code, normalize_path, normalize_rule_path, target_path, truncate_chars, validate_rule,
    validate_source, validate_target,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/redirects.json")).expect("the fixture should be valid JSON")
}

fn section(name: &str) -> Vec<Value> {
    fixture()[name]
        .as_array()
        .unwrap_or_else(|| panic!("fixture section [{name}] should be an array"))
        .clone()
}

fn text(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("[{key}] should be a string in {value}"))
        .to_owned()
}

/// `"ok"` for an accepted value, the error kind otherwise.
fn verdict<T>(result: Result<T, laravel_404to301::InvalidRedirect>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.kind().to_owned(),
    }
}

#[test]
fn request_paths_follow_the_fixture() {
    for case in section("request_path") {
        let input = text(&case, "input");

        assert_eq!(normalize_path(&input), text(&case, "expected"), "{input:?}");
    }
}

#[test]
fn rule_paths_follow_the_fixture() {
    for case in section("rule_path") {
        let input = text(&case, "input");

        assert_eq!(normalize_rule_path(&input), text(&case, "expected"), "{input:?}");
    }
}

#[test]
fn target_paths_follow_the_fixture() {
    for case in section("target_path") {
        let input = text(&case, "input");

        assert_eq!(target_path(&input).as_deref(), case["expected"].as_str(), "{input:?}");
    }
}

#[test]
fn target_validation_follows_the_fixture() {
    for case in section("target_validation") {
        let input = text(&case, "input");

        assert_eq!(verdict(validate_target(&input)), text(&case, "expected"), "{input:?}");
    }
}

#[test]
fn source_validation_follows_the_fixture() {
    for case in section("source_validation") {
        let input = text(&case, "input");

        assert_eq!(verdict(validate_source(&input)), text(&case, "expected"), "{input:?}");
    }
}

#[test]
fn redirect_codes_follow_the_fixture() {
    for case in section("codes") {
        let code = case["code"].as_i64().expect("the code should be an integer");

        assert_eq!(is_valid_code(code), case["valid"].as_bool().unwrap(), "{code}");
    }
}

#[test]
fn rule_validation_follows_the_fixture() {
    for case in section("rule_validation") {
        let id = text(&case, "id");
        let code = case["redirect_code"].as_i64().expect("the code should be an integer");
        let result = validate_rule(&text(&case, "from_url"), &text(&case, "to_url"), code);

        assert_eq!(verdict(result), text(&case, "expected"), "{id}");
    }
}

#[test]
fn ignore_patterns_follow_the_fixture() {
    for case in section("ignore") {
        let pattern = text(&case, "pattern");
        let path = text(&case, "path");

        assert_eq!(
            glob_match(&pattern, &path),
            case["expected"].as_bool().unwrap(),
            "{pattern:?} against {path:?}"
        );
    }
}

#[test]
fn truncation_follows_the_fixture() {
    for case in section("truncate") {
        let max = usize::try_from(case["max"].as_u64().unwrap()).unwrap();

        assert_eq!(
            truncate_chars(&text(&case, "input"), max),
            text(&case, "expected"),
            "{}",
            text(&case, "id")
        );
    }
}

#[test]
fn imports_follow_the_fixture() {
    for case in section("import_parse") {
        let id = text(&case, "id");
        let expected = &case["expected"];
        let default_code = u16::try_from(case["default_code"].as_u64().unwrap()).unwrap();
        let parsed = Format::from_extension(&text(&case, "format"))
            .and_then(|format| import::parse(format, text(&case, "text").as_bytes(), default_code));

        let rows = match (parsed, expected["file_error"].as_str()) {
            (Ok(rows), None) => rows,
            (Err(error), Some(kind)) => {
                assert_eq!(error.kind(), kind, "{id}");

                continue;
            }
            (Ok(_), Some(kind)) => panic!("{id}: expected the file error {kind}"),
            (Err(error), None) => panic!("{id}: unexpected file error {error}"),
        };
        let expected = expected["rows"].as_array().expect("rows");

        assert_eq!(rows.len(), expected.len(), "{id}: the number of rows");

        for (index, (row, expected)) in rows.iter().zip(expected).enumerate() {
            let label = format!("{id}, row {}", index + 1);

            match (row, expected["error"].as_str()) {
                (Ok(rule), None) => {
                    assert_eq!(rule.from_url, text(expected, "from_url"), "{label}");
                    assert_eq!(rule.to_url, text(expected, "to_url"), "{label}");
                    assert_eq!(
                        u64::from(rule.redirect_code),
                        expected["redirect_code"].as_u64().unwrap(),
                        "{label}"
                    );
                    assert_eq!(rule.is_active, expected["is_active"].as_bool().unwrap(), "{label}");
                    assert_eq!(rule.note.as_deref(), expected["note"].as_str(), "{label}");
                }
                (Err(error), Some(kind)) => {
                    assert_eq!(error.error.kind(), kind, "{label}");
                    assert_eq!(error.row, index + 1, "{label}");
                }
                (Ok(rule), Some(kind)) => panic!("{label}: expected {kind}, got {rule:?}"),
                (Err(error), None) => panic!("{label}: unexpected error {error:?}"),
            }
        }
    }
}

#[cfg(feature = "laravel")]
mod database {
    //! The sections that need the database.

    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use laravel::Application;
    use laravel::db;
    use laravel::testing::prelude::*;
    use laravel_404to301::{DEFAULT_IGNORE_PATTERNS, InvalidRedirect, MissingUrl, Redirect, RedirectService};
    use serde_json::Value;

    use super::{common, fixture, section, text};

    async fn insert_rule(app: &Application, rule: &Value) {
        let from_url = text(rule, "from_url");
        let to_url = text(rule, "to_url");
        let code = rule["redirect_code"].as_i64().unwrap_or(301);
        let is_active = rule["is_active"].as_bool().unwrap_or(true);
        let note = rule["note"].as_str().map(str::to_owned);

        app.scope(async || {
            db::table("redirects")
                .insert(db::values! {
                    from_url: from_url.clone(),
                    to_url: to_url.clone(),
                    redirect_code: code,
                    hits: 0,
                    is_active: is_active,
                    note: note.clone(),
                })
                .await?;

            Ok::<_, laravel::Error>(())
        })
        .await
        .unwrap();
    }

    /// The stored rules as the fixture writes them, ordered by `from_url`.
    async fn stored_rules(app: &Application) -> Vec<Value> {
        app.scope(async || {
            Ok::<_, laravel::Error>(
                Redirect::query()
                    .order_by(Redirect::from_url.asc())
                    .get()
                    .await?
                    .into_iter()
                    .map(|rule| {
                        serde_json::json!({
                            "from_url": rule.from_url,
                            "to_url": rule.to_url,
                            "redirect_code": rule.redirect_code,
                            "is_active": rule.is_active,
                            "note": rule.note,
                        })
                    })
                    .collect(),
            )
        })
        .await
        .unwrap()
    }

    #[test]
    fn the_default_ignore_patterns_follow_the_fixture() {
        let expected: Vec<String> = fixture()["default_ignore_patterns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pattern| pattern.as_str().unwrap().to_owned())
            .collect();

        assert_eq!(DEFAULT_IGNORE_PATTERNS.to_vec(), expected);
    }

    #[tokio::test]
    async fn loop_detection_follows_the_fixture() {
        for case in section("loops") {
            let id = text(&case, "id");
            let app = common::app().await;

            for rule in case["stored_rules"].as_array().unwrap() {
                insert_rule(&app, rule).await;
            }

            let service = app.resolve::<RedirectService>().await;
            let from_url = text(&case, "from_url");
            let to_url = text(&case, "to_url");
            let found = app
                .scope(async || service.find_loop(&from_url, &to_url).await)
                .await
                .unwrap();
            let expected = &case["expected"];

            match (found, expected["kind"].as_str()) {
                (None, None) => {}
                (Some(error), Some(kind)) => {
                    assert_eq!(error.kind(), kind, "{id}");

                    if let InvalidRedirect::Loop(chain) = &error {
                        let expected: Vec<&str> = expected["chain"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|path| path.as_str().unwrap())
                            .collect();

                        assert_eq!(chain.iter().map(String::as_str).collect::<Vec<_>>(), expected, "{id}");
                    }
                }
                (found, kind) => panic!("{id}: expected {kind:?}, found {found:?}"),
            }
        }
    }

    #[tokio::test]
    async fn the_middleware_follows_the_fixture() {
        let middleware = &fixture()["middleware"];
        let app = common::app().await;

        for rule in middleware["rules"].as_array().unwrap() {
            insert_rule(&app, rule).await;
        }

        for case in middleware["cases"].as_array().unwrap() {
            let method = text(case, "method");
            let uri = text(case, "uri");
            let response = app.request(method.parse().expect("a method"), &uri).await;
            let expected = &case["expected"];

            response.assert_status(u16::try_from(expected["status"].as_u64().unwrap()).unwrap());

            match expected["location"].as_str() {
                Some(location) => {
                    response.assert_header("location", location);
                }
                None => {
                    response.assert_header_missing("location");
                }
            }
        }
    }

    #[tokio::test]
    async fn stored_request_values_follow_the_fixture() {
        let app = common::app().await;

        for case in section("missing_urls") {
            let id = text(&case, "id");
            let uri = text(&case, "uri");
            let mut request = app.get(&uri);

            if let Some(referer) = case["referer"].as_str() {
                request = request.header("referer", referer);
            }

            if let Some(user_agent) = case["user_agent"].as_str() {
                request = request.header("user-agent", user_agent);
            }

            request.await.assert_status(404);

            let expected = &case["expected"];
            let url = text(expected, "url");
            let row = app
                .scope(async || {
                    MissingUrl::query()
                        .filter(MissingUrl::url.eq(url.clone()))
                        .first()
                        .await
                })
                .await
                .unwrap()
                .unwrap_or_else(|| panic!("{id}: the missing URL {url:?} should be recorded"));

            assert_eq!(row.referer.as_deref(), expected["referer"].as_str(), "{id}: referer");
            assert_eq!(
                row.user_agent.as_deref(),
                expected["user_agent"].as_str(),
                "{id}: user agent"
            );
        }
    }

    static FILES: AtomicUsize = AtomicUsize::new(0);

    struct TempFile(PathBuf);

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[tokio::test]
    async fn redirect_sync_follows_the_fixture() {
        for case in section("sync") {
            let id = text(&case, "id");
            let app = common::app().await;

            for rule in case["existing_rules"].as_array().unwrap() {
                insert_rule(&app, rule).await;
            }

            let path = std::env::temp_dir().join(format!(
                "redirect404-fixture-{}-{}.{}",
                std::process::id(),
                FILES.fetch_add(1, Ordering::Relaxed),
                text(&case, "format")
            ));

            std::fs::write(&path, text(&case, "text")).expect("the temporary file should be writable");

            let file = TempFile(path);
            let mut command = format!("redirect:sync '{}'", file.0.display());

            if case["skip_errors"].as_bool().unwrap() {
                command.push_str(" --skip-errors");
            }

            if case["dry_run"].as_bool().unwrap() {
                command.push_str(" --dry-run");
            }

            let output = app.command(&command).await;

            if case["expected"]["success"].as_bool().unwrap() {
                output.assert_successful();
            } else {
                output.assert_failed();
            }

            assert_eq!(
                stored_rules(&app).await,
                case["expected"]["rules"].as_array().unwrap().clone(),
                "{id}"
            );
        }
    }
}
