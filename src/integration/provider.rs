use ::laravel::config::{Config, Env};
use ::laravel::container::{Container, Registrar};
use ::laravel::foundation::ServiceProvider;

use crate::integration::config::Redirect404Config;
use crate::integration::middleware::handle_404_redirect;
use crate::integration::service::RedirectService;

/// Registers the `redirect404` config section, the package's migrations, the [`RedirectService`] singleton, the
/// three console commands and the [`handle_404_redirect`] middleware.
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(laravel_404to301::Redirect404ServiceProvider);
/// })
/// ```
///
/// Then run `laravel migrate` to create the `redirects` and `missing_urls` tables. The middleware is added to the
/// global stack when `REDIRECT_404_ENABLED` is on (the default); take it out with
/// `middleware.remove::<handle_404_redirect>()` in `with_middleware` to place it yourself.
///
/// Booting fails when `REDIRECT_404_DEFAULT_CODE` is not a redirect status code.
#[derive(Debug, Clone, Copy, Default)]
pub struct Redirect404ServiceProvider;

::laravel::db::migrations!(fn migrations = "database/migrations");

impl ServiceProvider for Redirect404ServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<Redirect404Config>().clone();

        app.migrations().add(migrations());

        app.singleton(async |app| {
            Ok(RedirectService::new(
                app.config().section::<Redirect404Config>().clone(),
            ))
        });

        if config.enabled {
            app.middleware().global.append(handle_404_redirect);
        }

        app.discover(env!("CARGO_CRATE_NAME"));
    }

    async fn boot(&self, app: &Container) -> ::laravel::Result<()> {
        let code = app.config().section::<Redirect404Config>().default_code;

        crate::validate_rule("/a", "/b", code.into())
            .map_err(|error| ::laravel::Error::msg(format!("REDIRECT_404_DEFAULT_CODE: {error}")))
    }
}
