# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/) (0.x releases may change the API between minor versions).

## [0.4.2] - 2026-12-25

### Changed

- Accept Laravel Rust 0.5 as well as 0.3 to 0.4 (`laravel-rust = ">=0.3, <0.6"`). No code changes; the package builds
  and its tests pass on 0.5.

## [0.4.1] - 2026-12-18

### Changed

- The `laravel` feature now accepts Laravel Rust 0.4 as well as 0.3 (`laravel-rust = ">=0.3, <0.5"`). No code
  changes; the package builds and its tests pass on 0.4.

## [0.4.0] - 2026-12-09

### Changed

- Requires Laravel Rust 0.3 (`laravel-rust = "0.3"`), which replaced sqlx with its own database drivers. The
  integration uses the renamed `laravel::db` types (`Transaction`, `Connection`, `Row`). Applications on Laravel
  Rust 0.2 or older stay on the previous release of this package.

## [0.3.0] - 2026-12-05

### Changed

- **Breaking:** the `laravel` feature now requires Laravel Rust 0.2 (`laravel-rust = "0.2"`). Laravel Rust
  0.2 changed how embedded migrations are declared, so this release no longer builds against 0.1. Applications
  on Laravel Rust 0.1 stay on the previous release. The framework-independent core is unchanged.

## [0.2.0] - 2026-12-02

### Added

- `fixtures/redirects.json`, a test file shared with the PHP package (`tests/fixtures.rs` runs it).
- `InvalidRedirect::kind()` and `ImportError::kind()` return a short name of the reason (`circular`, `loop`,
  `unsafe_target`, ...), the same names the PHP package uses.
- `normalize_rule_path`, `ChainWalk` and `Visit` (a framework-free walk over redirect chains) and `MAX_CHAIN`.
- `InvalidRedirect::InvalidActiveValue`.

### Changed

- `RedirectService::find_loop_with` takes `HashMap<String, Option<String>>`: the keys are normalized source paths and
  a `None` value is an inactive rule.

### Fixed to match the PHP package

- Loop detection ignores a trailing slash, a query string and a fragment (`/a/` and `/a?x=1` are `/a`), stops when a
  path repeats, finds stored rules written with a trailing slash, and allows exactly ten hops (it gave up after nine).
  `/a` to `/a/` is a circular rule.
- `redirect:sync` no longer rejects an inactive rule for a loop, and an inactive rule in the file hides the stored rule
  behind it.
- Import files: an `is_active` value that is not `true`/`false`, `1`/`0`, `yes`/`no` or `on`/`off` is an error (it used
  to mean active), values of JSON files are trimmed like those of CSV files, a byte order mark is ignored in JSON too,
  and `from_url` or `to_url` that is not a JSON string counts as missing.

## [0.1.2] - 2026-12-02

### Changed

- The database backend is now chosen by the application: `laravel` enables only `laravel-rust/database`, and the new features `sqlite` (default), `postgres` and `mysql` enable the backend. `default-features = false, features = ["laravel", "postgres"]` builds without SQLite. `database-postgres` and `database-mysql` stay as aliases. The crate's tests keep using the in-memory SQLite through a dev-dependency.

## [0.1.1] - 2026-12-02

### Changed

- README states that this is a community package, not an official Laravel package, and links to the full list of OzSuite packages.

## [0.1.0] - 2026-12-02

First release, a Rust port of the PHP package `ozkanozcan/laravel-404-to-301`.

### Added

- `Redirect` and `MissingUrl` models with the package's migrations (`redirects`, `missing_urls`), validated by model
  hooks.
- `handle_404_redirect` middleware: redirects a `404` when an active rule matches the path, otherwise records the
  missing URL. Registered globally by the service provider.
- `RedirectService` singleton (the facade's replacement): cached rule lookup, hit counting, missing-URL recording,
  `flush_cache` and `forget_cache`, loop detection.
- Console commands `redirect:missing`, `redirect:prune-missing` and `redirect:sync` with the PHP options.
- `Redirect404Config` section with the PHP environment variable names, plus `REDIRECT_404_IGNORE_PATTERNS` and
  `REDIRECT_404_MAX_MISSING_URLS`.
- Typed `InvalidRedirect` errors, English and Turkish strings as constants, a framework-independent core
  (`validate_rule`, `glob_match`, `import::parse`).

### Fixed compared with the PHP package

- Targets such as `javascript:` or `data:` are refused; so are control characters in a target.
- A rule whose target has the same path as its source (`/a` to `/a?x=1`) and redirect loops across rules are refused.
- Flushing the cache only drops this package's entries instead of calling `Cache::flush()`.
- A redirect hit no longer re-stores the cached rule with a fresh TTL, so edited rules are picked up.
- `referer` and `user_agent` of a repeated missing URL are updated (PHP kept the first request's), and values are cut
  to the 255-character columns (PHP cut at 500, which failed on strict databases).
- `missing_urls` cannot grow without bound: long paths are not stored and `REDIRECT_404_MAX_MISSING_URLS` caps the
  table.
- Only `GET` and `HEAD` requests are redirected or recorded.
- `redirect:sync` validates the whole file before writing, handles a byte order mark, rows with a wrong column count,
  non-object JSON rows and empty `redirect_code` / `is_active` cells, and exits with a failure for invalid rows unless
  `--skip-errors` is given.
- The ignore patterns match without regard to letter case.
- A failing database or cache never breaks the response.
