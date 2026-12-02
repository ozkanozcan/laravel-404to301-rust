//! Redirect rules, the lookup and missing-URL recording in a tiny application with an in-memory SQLite database.
//!
//! ```shell
//! cargo run --example app
//! ```
//!
//! In a real application you register `Redirect404ServiceProvider` in `src/app.rs` and run `laravel migrate`. The
//! middleware is then active on every request; here the service is called directly.

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel_404to301::{MissingUrl, Redirect, Redirect404ServiceProvider, RedirectService, RequestInfo};

#[tokio::main(flavor = "current_thread")]
async fn main() -> laravel::Result<()> {
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(Redirect404ServiceProvider);
        })
        .with_config(|config, _| {
            let mut connection = ConnectionConfig::new("sqlite::memory:");
            connection.max_connections = 1;
            config.database.default = "app".into();
            config.database.add_connection("app", connection);
        })
        .create();

    // `laravel migrate` in a real application.
    app.command("migrate --force").await.assert_successful();

    let service = app.resolve::<RedirectService>().await;

    app.scope(async || {
        create!(Redirect {
            from_url: "/old-about-us",
            to_url: "/about",
            note: "Moved with the redesign",
        })
        .await?;

        // A rule that points at itself, or at a `javascript:` URL, is refused.
        let refused = create!(Redirect {
            from_url: "/a",
            to_url: "javascript:alert(1)"
        })
        .await;

        println!("refused: {}", refused.is_err());

        match service.find_redirect("/old-about-us").await? {
            Some(rule) => {
                service.increment_hits(&rule).await?;
                println!("/old-about-us -> {} [{}]", rule.to_url, rule.redirect_code);
            }
            None => println!("no rule"),
        }

        // A 404 without a rule is recorded (the middleware does this for you).
        let request = RequestInfo::new(Some("https://example.com/"), Some("example/1.0"), None);

        service.record_missing("/lost-page", &request).await;
        service.record_missing("/lost-page", &request).await;

        for missing in MissingUrl::all().await? {
            println!("{} was requested {} time(s)", missing.url, missing.hit_count);
        }

        Ok(())
    })
    .await
}
