use ::laravel::config::Section;

/// The default ignore patterns: static assets and well-known files browsers and crawlers ask for on their own.
pub const DEFAULT_IGNORE_PATTERNS: [&str; 18] = [
    "*.css",
    "*.js",
    "*.ico",
    "*.png",
    "*.jpg",
    "*.jpeg",
    "*.gif",
    "*.svg",
    "*.webp",
    "*.avif",
    "*.woff",
    "*.woff2",
    "*.ttf",
    "*.map",
    "/favicon*",
    "/robots.txt",
    "/sitemap*",
    "/.well-known/*",
];

fn default_ignore_patterns() -> Vec<String> {
    DEFAULT_IGNORE_PATTERNS
        .iter()
        .map(|pattern| (*pattern).to_owned())
        .collect()
}

/// The `redirect404` configuration section, read from the environment. The variable names are the ones of the PHP
/// package's `config/redirect404.php`.
///
/// Change single fields in `src/app.rs` with `config.section_mut::<Redirect404Config>().cache_ttl = 0`.
///
/// The PHP `tables` option is not available: Laravel Rust models and migrations are compiled in, so the tables are
/// always called `redirects` and `missing_urls`.
#[derive(Debug, Clone, Section)]
pub struct Redirect404Config {
    /// Run the middleware. When `false` it passes every request through, and the provider does not register it.
    #[env("REDIRECT_404_ENABLED", default = true)]
    pub enabled: bool,
    /// Write every 404 without a rule to the application log (a `tracing` warning).
    #[env("REDIRECT_404_LOG_MISSING", default = true)]
    pub log_missing: bool,
    /// The name of the log channel. Laravel Rust logs through `tracing`, so the name is attached to the log event
    /// as the `channel` field for filtering.
    #[env("REDIRECT_404_LOG_CHANNEL", default = "daily")]
    pub log_channel: String,
    /// Record every 404 without a rule in the `missing_urls` table; repeats increment `hit_count`.
    #[env("REDIRECT_404_DB_LOG", default = true)]
    pub db_log_missing: bool,
    /// The status code of imported rules that do not name one (`redirect:sync`).
    #[env("REDIRECT_404_DEFAULT_CODE", default = 301)]
    pub default_code: u16,
    /// Paths matching these `fnmatch` globs are ignored: no redirect lookup and no logging. Comma-separated in the
    /// environment (`REDIRECT_404_IGNORE_PATTERNS`, not available in the PHP package).
    #[env("REDIRECT_404_IGNORE_PATTERNS", separator = ",", default = default_ignore_patterns())]
    pub ignore_patterns: Vec<String>,
    /// Seconds to cache rule lookups (hits and misses). `0` reads the database every time.
    #[env("REDIRECT_404_CACHE_TTL", default = 3600)]
    pub cache_ttl: u64,
    /// Prefix of the cache keys. Change it when several applications share a cache store.
    #[env("REDIRECT_404_CACHE_PREFIX", default = "redirect404")]
    pub cache_prefix: String,
    /// The most rows `missing_urls` may hold. At the limit, new URLs are not recorded (known URLs still count) until
    /// `redirect:prune-missing` frees space. `0` means no limit. Not available in the PHP package, where a bot
    /// requesting random URLs grows the table without bound.
    #[env("REDIRECT_404_MAX_MISSING_URLS", default = 10_000)]
    pub max_missing_urls: u64,
}

impl Redirect404Config {
    /// Whether the path matches an ignore pattern.
    #[must_use]
    pub fn is_ignored(&self, path: &str) -> bool {
        self.ignore_patterns
            .iter()
            .any(|pattern| crate::glob_match(pattern, path))
    }
}
