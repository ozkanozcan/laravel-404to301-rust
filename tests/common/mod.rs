#![allow(dead_code)]

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel_404to301::Redirect404ServiceProvider;

/// A test application with the provider, an in-memory SQLite database and two routes: `/exists` answers `200`,
/// `/gone` aborts with `404`.
pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(Redirect404ServiceProvider);
        })
        .with_config(|config, _| {
            let mut connection = ConnectionConfig::new("sqlite::memory:");
            connection.max_connections = 1;
            config.database.default = "app".into();
            config.database.add_connection("app", connection);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/exists", async || "here");
                route.get("/some-page", async || "still here");
                route.get("/gone", async || -> laravel::Result<&'static str> {
                    laravel::abort!(404)
                });
                route.post("/submit", async || -> laravel::Result<&'static str> {
                    laravel::abort!(404)
                });
            });
        })
}

/// The application with the package's migrations run.
pub async fn migrated(app: Application) -> Application {
    app.command("migrate").await.assert_successful();

    app
}

/// The default test application, migrated, with the lookup cache switched off.
pub async fn app() -> Application {
    migrated(configure().with_env("REDIRECT_404_CACHE_TTL", "0").create()).await
}
