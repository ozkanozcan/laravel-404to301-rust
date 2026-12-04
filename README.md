# laravel-404to301

> Part of **OzSuite**, open-source packages for Laravel Rust by Özkan Özcan. A community package, not an official Laravel package. See [all OzSuite packages](https://github.com/ozkanozcan/laravel-rust-packages).

Redirect `404` responses with 301/302 rules from the database and keep track of the URLs that are missing, for
[Laravel Rust](https://laravel.com/rust). This crate is the Rust counterpart of the PHP package
`ozkanozcan/laravel-404-to-301`.

> **Beta.** Laravel Rust is pre-1.0 and its API still changes. This crate follows it closely and may need updates
> between framework releases.

- Redirect rules live in the `redirects` table: source path, target, status code, hit counter, active flag, note.
- A middleware turns a `404` into the rule's redirect, or records the missing URL (with a hit count) in
  `missing_urls` and/or the log.
- Lookups are cached; the cache is flushed per path or as a whole.
- Console commands list and prune missing URLs and import rules from CSV or JSON.
- Dangerous targets (`javascript:`, `data:`) and redirect loops are refused.

## Installation

```shell
cargo add laravel-404to301
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(laravel_404to301::Redirect404ServiceProvider);
})
```

The provider registers the config section, the migrations, the `RedirectService` singleton, the three commands and
the middleware. Create the tables:

```shell
laravel migrate
```

The crate needs a database backend: the default `sqlite` feature, or `postgres` / `mysql` with
`default-features = false` (see Feature flags).

## Configuration

Set these in `.env`. The names are the ones of the PHP package's `config/redirect404.php`.

| Variable | Default | Meaning |
| --- | --- | --- |
| `REDIRECT_404_ENABLED` | `true` | Register and run the middleware. |
| `REDIRECT_404_LOG_MISSING` | `true` | Write every unhandled 404 to the log (a `tracing` warning). |
| `REDIRECT_404_LOG_CHANNEL` | `daily` | Name attached to the log event as the `channel` field. |
| `REDIRECT_404_DB_LOG` | `true` | Record unhandled 404s in `missing_urls`. |
| `REDIRECT_404_DEFAULT_CODE` | `301` | Status code of imported rules that name none. Checked at boot. |
| `REDIRECT_404_CACHE_TTL` | `3600` | Seconds to cache rule lookups. `0` disables the cache. |
| `REDIRECT_404_CACHE_PREFIX` | `redirect404` | Prefix of the cache keys. |
| `REDIRECT_404_IGNORE_PATTERNS` | static assets, `/favicon*`, `/robots.txt`, `/sitemap*`, `/.well-known/*` | Comma-separated `fnmatch` globs. Matching paths are ignored. |
| `REDIRECT_404_MAX_MISSING_URLS` | `10000` | Most rows in `missing_urls`; `0` means no limit. |

Differences from the PHP config: Laravel Rust logs through `tracing` and has no named log channels, so the channel is
a field on the event; the `tables` option does not exist because models and migrations are compiled in (the tables are
`redirects` and `missing_urls`); the last two variables are new.

## How it works

The middleware (`handle_404_redirect`) is added to the global stack, so it also sees requests that match no route. It
lets the request run first and only acts on a `404` response to a `GET` or `HEAD` request:

1. When the path matches an ignore pattern, nothing happens.
2. The path is looked up in the active rules (cache first, then the database). Matching is exact and case sensitive on
   the path. The query string is ignored for matching and is not carried over to the target. Several leading slashes
   are collapsed to one.
3. A rule found: its hit counter is incremented and the response is a redirect with the rule's status code.
4. No rule: the path is recorded in `missing_urls` (an existing path gets `hit_count + 1`, the latest referer, user
   agent and address, and `last_seen_at`) and/or logged. The original `404` is returned.

A database or cache failure never changes the response. `REDIRECT_404_ENABLED=false` removes the middleware. To place
it yourself, take it out of the global stack with `middleware.remove::<handle_404_redirect>()` in `with_middleware`
and add it to a route group.

### Safety of targets

Rules are written by your administrators, so external targets are allowed on purpose: moving a page to another domain
is a normal redirect. No request data ever reaches a target. A target must be a path or an `http`/`https` URL.
`javascript:`, `data:`, `vbscript:` and every other scheme are refused, as are control characters and surrounding
whitespace. A target without a leading `/` (`new-page`) is rooted (`/new-page`). The checks run in the model hooks, in
`redirect:sync` and once more in the middleware, so a row inserted with raw SQL cannot turn into a `javascript:`
redirect. A rule that points at its own path (`/a` to `/a?x=1`) and loops across rules are refused as well.

Allowed status codes are 301, 302, 303, 307 and 308, as in the PHP package.

## Models

```rust
use laravel::model::create;
use laravel_404to301::Redirect;

create!(Redirect {
    from_url: "/old-services",
    to_url: "/services",
    redirect_code: 301_u16,
    note: "Moved in the redesign",
})
.await?;
```

`Redirect` and `MissingUrl` are ordinary models; query them with `Redirect::query()` and friends. `create!` and
`update!` run the validation hooks. Query writes (`insert`, `upsert`, bulk `update!`) skip hooks.

Rules are cached, so a new or changed rule applies after the TTL, or at once after clearing the cache:

```rust
let service = laravel::resolve::<laravel_404to301::RedirectService>().await?;

service.forget_cache("/old-services").await?; // one path
service.flush_cache().await?;                 // every lookup of this package
```

`flush_cache` bumps a generation number in the cache keys. It does not empty the application's cache.

## Console commands

```shell
laravel redirect:missing --limit=20 --min-hits=1 --sort=hits
laravel redirect:prune-missing --days=30 --dry-run
laravel redirect:sync path/to/redirects.csv --dry-run --skip-errors
```

- `redirect:missing` lists missing URLs. `--sort` is `hits`, `last_seen_at` or `created_at`.
- `redirect:prune-missing` deletes records not seen in `--days` days (and records never seen).
- `redirect:sync` imports rules from CSV (header row, columns `from_url,to_url[,redirect_code,is_active,note]`) or a
  JSON array of objects with the same keys. Existing rules with the same `from_url` are updated and keep their hits.
  The whole file is validated first; with an invalid row the command fails without writing anything, unless
  `--skip-errors` is given. Empty `redirect_code` and `is_active` cells use the defaults.

```csv
from_url,to_url,redirect_code
/old-about-us,/about,301
/legacy-contact,/contact,301
```

## Plain Rust

The core compiles without the framework (`--no-default-features`):

```rust
use laravel_404to301::{InvalidRedirect, glob_match, validate_rule};

assert!(validate_rule("/old", "/new", 301).is_ok());
assert!(matches!(validate_rule("/old", "javascript:alert(1)", 301), Err(InvalidRedirect::UnsafeTarget(_))));
assert!(glob_match("*.css", "/assets/app.css"));
```

`import::parse` reads rule files, `Lang` holds the English and Turkish strings as constants.

## Feature flags

| Feature | Default | Enables |
| --- | --- | --- |
| `laravel` | yes | The integration: config, models, migrations, middleware, service, commands, provider. Enables `laravel-rust/database` but no backend. |
| `sqlite` | yes | `laravel-rust/database-sqlite`. |
| `postgres` | no | `laravel-rust/database-postgres`. |
| `mysql` | no | `laravel-rust/database-mysql`. |

`laravel-rust` 0.1.4 does not compile its `database` feature without a backend, so one of `sqlite` (default), `postgres` or
`mysql` must be on, or you enable a backend on `laravel-rust` yourself. For a PostgreSQL application:

```toml
laravel-404to301 = { version = "0.1", default-features = false, features = ["laravel", "postgres"] }
```

(`database-postgres` and `database-mysql` still work as aliases.)

## Testing

```shell
cargo test
cargo test --no-default-features
```

The tests use the framework's in-memory SQLite and its application testing helpers; nothing touches an external
service. In your own tests, register the provider and run `app.command("migrate")` before requests.

The PHP package [`ozkanozcan/laravel-404-to-301`](https://github.com/ozkanozcan/Laravel404To301) and this crate share
one language-neutral test file, `fixtures/redirects.json` (byte-identical in both repositories), and both test suites
run it (`tests/fixtures.rs` here, `tests/FixturesTest.php` there). It covers path normalization, target and source
validation, status codes, loop detection, ignore patterns, which requests the middleware handles, stored value
lengths and the `redirect:sync` parsing and all-or-nothing import. Change behavior in both packages or not at all.

Differences the fixture leaves out on purpose:

- A repeated 404 without a referer or user agent keeps the stored values here; the PHP package overwrites them with
  nothing.
- A missing path longer than 255 characters is not stored here (cutting it would merge different paths); the PHP
  package stores the first 255 characters.
- The model hooks check a rule on its own (`validate_rule`); loops across rules are checked by
  `RedirectService::find_loop` and `redirect:sync`. The PHP model also checks loops on save.
- A relative target is sent as a path (`/new-page`); the PHP framework makes it an absolute URL.

## OzSuite packages

OzSuite is a family of open-source packages for Laravel Rust, maintained by Özkan Özcan. The full, up-to-date list lives at [ozkanozcan/laravel-rust-packages](https://github.com/ozkanozcan/laravel-rust-packages).

## Support and custom work

This package is built and maintained by [Özkan Özcan](https://ozkanozcan.com). See it running in the
[live demo](https://rustdemo.ozkanozcan.com).

Need a fix sooner, a custom feature, a port of another Laravel package, or a project moved to Laravel Rust?
[Hire me](https://ozkanozcan.com/laravel-rust/?utm_source=github&utm_medium=readme&utm_campaign=laravel-404to301-rust): I reply within one working day.

## License

MIT. See [LICENSE](LICENSE).
