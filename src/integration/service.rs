use std::collections::HashMap;
use std::net::IpAddr;

use ::laravel::cache;
use ::laravel::db::{self, Values, col, excluded, values};
use ::laravel::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::InvalidRedirect;
use crate::integration::config::Redirect404Config;
use crate::integration::models::{MissingUrl, Redirect};
use crate::rules::{ChainWalk, MAX_COLUMN_LEN, Visit, is_safe_target, is_valid_code, truncate_chars};

/// What the middleware needs to know about a redirect rule. This is what the lookup cache holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedirectTarget {
    /// The rule's id.
    pub id: i64,
    /// The source path of the rule.
    pub from_url: String,
    /// The destination path or URL.
    pub to_url: String,
    /// The status code to answer with.
    pub redirect_code: u16,
}

impl From<Redirect> for RedirectTarget {
    fn from(rule: Redirect) -> Self {
        Self {
            id: rule.id,
            from_url: rule.from_url,
            to_url: rule.to_url,
            redirect_code: rule.redirect_code,
        }
    }
}

/// A cached lookup: a rule, or the knowledge that there is none.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Lookup {
    Miss,
    Hit(RedirectTarget),
}

/// The parts of a request that are stored with a missing URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestInfo {
    /// The `Referer` header.
    pub referer: Option<String>,
    /// The `User-Agent` header.
    pub user_agent: Option<String>,
    /// The client address.
    pub ip: Option<IpAddr>,
}

impl RequestInfo {
    /// Build it from a request.
    #[must_use]
    pub fn from_request(request: &::laravel::http::Request) -> Self {
        Self::new(
            request.header("referer"),
            request.header("user-agent"),
            Some(request.ip()),
        )
    }

    /// Build it from raw values. Empty values are dropped and long ones cut to the column size (255 characters;
    /// the PHP package cut at 500, which does not fit its own `string(255)` columns).
    #[must_use]
    pub fn new(referer: Option<&str>, user_agent: Option<&str>, ip: Option<IpAddr>) -> Self {
        let clean = |value: Option<&str>| {
            value
                .filter(|value| !value.is_empty())
                .map(|value| truncate_chars(value, MAX_COLUMN_LEN))
        };

        Self {
            referer: clean(referer),
            user_agent: clean(user_agent),
            ip,
        }
    }
}

/// Looks up redirect rules (through the cache) and records missing URLs. The counterpart of the PHP package's
/// `RedirectService` and its `Redirect404` facade: resolve it from the container instead of calling a facade.
///
/// ```ignore
/// let service = laravel::resolve::<RedirectService>().await?;
/// let rule = service.find_redirect("/old-page").await?;
/// ```
#[derive(Debug, Clone)]
pub struct RedirectService {
    config: Redirect404Config,
}

impl RedirectService {
    /// A service with this configuration. The service provider registers one built from the environment.
    #[must_use]
    pub const fn new(config: Redirect404Config) -> Self {
        Self { config }
    }

    /// The configuration in use.
    #[must_use]
    pub const fn config(&self) -> &Redirect404Config {
        &self.config
    }

    /// Find the active rule for a request path.
    ///
    /// The lookup order is the cache (when `cache_ttl` is above zero), then the database. Misses are cached too, so a
    /// path without a rule costs no query until the entry expires. A cache store that fails is skipped.
    ///
    /// # Errors
    ///
    /// The database query failed.
    pub async fn find_redirect(&self, path: &str) -> ::laravel::Result<Option<RedirectTarget>> {
        if self.config.cache_ttl == 0 {
            return Self::query_rule(path).await;
        }

        let Ok(key) = self.cache_key(path).await else {
            return Self::query_rule(path).await;
        };
        let lookup = cache::remember(
            &key,
            i64::try_from(self.config.cache_ttl).unwrap_or(i64::MAX).seconds(),
            async || {
                Ok(match Self::query_rule(path).await? {
                    Some(rule) => Lookup::Hit(rule),
                    None => Lookup::Miss,
                })
            },
        )
        .await;

        match lookup {
            Ok(Lookup::Hit(rule)) => Ok(Some(rule)),
            Ok(Lookup::Miss) => Ok(None),
            Err(error) => {
                tracing::warn!(%error, "redirect404: the cache lookup failed, reading the database");

                Self::query_rule(path).await
            }
        }
    }

    async fn query_rule(path: &str) -> ::laravel::Result<Option<RedirectTarget>> {
        Ok(Redirect::query()
            .filter(Redirect::from_url.eq(path.to_owned()) & Redirect::is_active.eq(true))
            .first()
            .await?
            .map(RedirectTarget::from))
    }

    /// Count one use of a rule. The counter is incremented in SQL, so concurrent requests never lose a hit.
    ///
    /// Unlike the PHP package, this does not rewrite the cache entry: PHP re-stored the rule with a fresh TTL on every
    /// hit, so a popular rule that was edited in the database was never reloaded.
    ///
    /// # Errors
    ///
    /// The update failed.
    pub async fn increment_hits(&self, rule: &RedirectTarget) -> ::laravel::Result<()> {
        Redirect::query()
            .filter(Redirect::id.eq(rule.id))
            .increment(Redirect::hits, 1)
            .await?;

        Ok(())
    }

    /// Record a 404 that no rule handled: a `missing_urls` row when `db_log_missing` is on, a `tracing` warning when
    /// `log_missing` is on. Failures are logged and swallowed, so recording can never break a response.
    ///
    /// The table cannot grow without bound: paths longer than 255 characters are not stored, and at
    /// `max_missing_urls` rows only paths that are already known are counted.
    pub async fn record_missing(&self, path: &str, request: &RequestInfo) {
        if self.config.db_log_missing
            && let Err(error) = self.store_missing(path, request).await
        {
            tracing::error!(
                channel = %self.config.log_channel,
                %error,
                "redirect404: failed to record the missing URL to the database"
            );
        }

        if self.config.log_missing {
            tracing::warn!(
                channel = %self.config.log_channel,
                url = %path,
                referer = request.referer.as_deref(),
                ip = request.ip.map(|ip| ip.to_string()),
                user_agent = request.user_agent.as_deref(),
                "redirect404: 404 Not Found"
            );
        }
    }

    async fn store_missing(&self, path: &str, request: &RequestInfo) -> ::laravel::Result<()> {
        if path.chars().count() > MAX_COLUMN_LEN {
            return Ok(());
        }

        let now = ::laravel::now().timestamp();
        let ip = request.ip.map(|ip| ip.to_string());

        // The latest request details replace the stored ones, but a request without a referer (or agent) does not
        // erase what an earlier request told us.
        let mut update = Values::new()
            .set("hit_count", col("hit_count") + 1)
            .set("last_seen_at", now);
        let mut conflict = Values::new()
            .set("hit_count", col("missing_urls.hit_count") + excluded("hit_count"))
            .set("last_seen_at", excluded("last_seen_at"))
            .set("updated_at", excluded("updated_at"));

        for (column, value) in [
            ("referer", &request.referer),
            ("user_agent", &request.user_agent),
            ("ip_address", &ip),
        ] {
            if let Some(value) = value {
                update = update.set(column, value.clone());
                conflict = conflict.set(column, excluded(column));
            }
        }

        // A known URL: count it.
        let updated = MissingUrl::query()
            .filter(MissingUrl::url.eq(path.to_owned()))
            .update_values(update)
            .await?;

        if updated > 0 {
            return Ok(());
        }

        let limit = self.config.max_missing_urls;

        if limit > 0 && MissingUrl::query().count().await? >= limit {
            return Ok(());
        }

        // A concurrent request may have inserted the row since the update, so insert with a conflict clause.
        db::table("missing_urls")
            .upsert(
                values! {
                    url: path.to_owned(),
                    referer: request.referer.clone(),
                    user_agent: request.user_agent.clone(),
                    ip_address: ip,
                    hit_count: 1,
                    last_seen_at: now,
                    created_at: now,
                    updated_at: now,
                },
                ["url"],
                conflict,
            )
            .await?;

        Ok(())
    }

    /// Forget every cached lookup. Call it after adding or changing rules in bulk.
    ///
    /// The PHP package called `Cache::flush()`, which empties the whole application cache. This bumps a generation
    /// number that is part of every key instead, so only this package's entries are dropped (the old ones expire
    /// with their TTL).
    ///
    /// # Errors
    ///
    /// The cache store failed.
    pub async fn flush_cache(&self) -> ::laravel::Result<()> {
        cache::increment_or_add(&self.generation_key(), 1_i64, 365.days()).await?;

        Ok(())
    }

    /// Forget the cached lookup of one path. Call it after changing that path's rule.
    ///
    /// # Errors
    ///
    /// The cache store failed.
    pub async fn forget_cache(&self, path: &str) -> ::laravel::Result<()> {
        cache::forget(&self.cache_key(path).await?).await?;

        Ok(())
    }

    /// Follow the active rules starting at `to_url` and report a loop that leads back to `from_url`, one that revisits
    /// a path, or a chain longer than ten hops. Paths are compared with trailing slash, query string and fragment
    /// ignored (the letter case is kept). A rule that points at itself is
    /// [`InvalidRedirect::Circular`], anything longer is [`InvalidRedirect::Loop`] with the chain. Absolute URLs end
    /// the chain.
    ///
    /// # Errors
    ///
    /// The database query failed.
    pub async fn find_loop(&self, from_url: &str, to_url: &str) -> ::laravel::Result<Option<InvalidRedirect>> {
        self.find_loop_with(from_url, to_url, &HashMap::new()).await
    }

    /// Like [`find_loop`](Self::find_loop), with rules that are about to be written taking the place of the stored
    /// ones. The keys are normalized source paths (see [`normalize_rule_path`](crate::normalize_rule_path)) and a `None` value is an inactive
    /// rule, which ends the chain. `redirect:sync` uses it to check a whole file at once.
    ///
    /// # Errors
    ///
    /// The database query failed.
    pub async fn find_loop_with(
        &self,
        from_url: &str,
        to_url: &str,
        pending: &HashMap<String, Option<String>>,
    ) -> ::laravel::Result<Option<InvalidRedirect>> {
        let mut walk = ChainWalk::new(from_url, to_url);

        loop {
            match walk.visit() {
                Visit::End => return Ok(None),
                Visit::Loop(chain) => {
                    return Ok(Some(if chain.len() == 2 && chain[0] == chain[1] {
                        InvalidRedirect::Circular(from_url.to_owned())
                    } else {
                        InvalidRedirect::Loop(chain)
                    }));
                }
                Visit::Lookup(path) => {
                    let target = match pending.get(&path) {
                        Some(target) => target.clone(),
                        None => Self::stored_target(&path).await?,
                    };

                    walk.follow(target.as_deref());
                }
            }
        }
    }

    /// The target of the active stored rule for a normalized path, stored with or without a trailing slash.
    async fn stored_target(path: &str) -> ::laravel::Result<Option<String>> {
        if let Some(rule) = Self::query_rule(path).await? {
            return Ok(Some(rule.to_url));
        }

        if path == "/" {
            return Ok(None);
        }

        Ok(Self::query_rule(&format!("{path}/")).await?.map(|rule| rule.to_url))
    }

    /// The `Location` header and status code for a rule, or `None` when the stored target or code is not safe to
    /// send. The model hooks refuse such rules, but rows can also come from raw SQL or `insert`.
    #[must_use]
    pub fn response_for(rule: &RedirectTarget) -> Option<(String, u16)> {
        (is_safe_target(&rule.to_url) && is_valid_code(rule.redirect_code.into()))
            .then(|| (crate::location(&rule.to_url), rule.redirect_code))
    }

    fn generation_key(&self) -> String {
        format!("{}:generation", self.config.cache_prefix)
    }

    async fn cache_key(&self, path: &str) -> ::laravel::Result<String> {
        let generation: Option<i64> = cache::get(&self.generation_key()).await?;
        let digest = Sha256::digest(path.as_bytes());
        let hex: String = digest.iter().take(16).map(|byte| format!("{byte:02x}")).collect();

        Ok(format!(
            "{}:{}:{hex}",
            self.config.cache_prefix,
            generation.unwrap_or(0)
        ))
    }
}
