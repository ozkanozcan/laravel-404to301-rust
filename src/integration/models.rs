use ::laravel::model::{Changes, Draft, Hooks, model};
use ::laravel::time::Timestamp;

use crate::error::InvalidRedirect;
use crate::rules::validate_rule;

/// A redirect rule: requests for `from_url` that would 404 are redirected to `to_url`.
///
/// The `redirects` table is created by the package's migration. The model validates every write through its hooks
/// ([`validate_rule`]): a rule that points at itself, uses an unknown status code or targets `javascript:` is refused
/// by `create!` and `update!`. Query writes (`insert`, `upsert`, bulk `update!`) skip hooks; the middleware checks
/// the target again before redirecting.
#[model(hooks, table = "redirects")]
pub struct Redirect {
    pub id: i64,
    /// The source path to match, for example `/old-page`.
    pub from_url: String,
    /// The destination URL or path.
    pub to_url: String,
    /// The HTTP status code.
    #[default]
    pub redirect_code: u16,
    /// How many times this rule redirected a request.
    #[default]
    pub hits: u64,
    /// Whether this rule is in use.
    #[default]
    pub is_active: bool,
    /// An optional note for administrators.
    pub note: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

fn invalid(error: InvalidRedirect) -> ::laravel::Error {
    ::laravel::Error::new(422, error)
}

impl Hooks for Redirect {
    async fn creating(draft: &mut Draft<Self>) -> ::laravel::Result<()> {
        let from_url = draft.get(Redirect::from_url).cloned().unwrap_or_default();
        let to_url = draft.get(Redirect::to_url).cloned().unwrap_or_default();
        let code = draft.get(Redirect::redirect_code).copied().unwrap_or(301);

        validate_rule(&from_url, &to_url, code.into()).map_err(invalid)
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> ::laravel::Result<()> {
        let from_url = changes.new(Redirect::from_url);
        let to_url = changes.new(Redirect::to_url);
        let code = changes.new(Redirect::redirect_code);

        validate_rule(from_url, to_url, (*code).into()).map_err(invalid)
    }
}

/// A URL that returned 404 and had no rule. One row per path; repeats increment `hit_count`.
///
/// The `missing_urls` table is created by the package's migration.
#[model(table = "missing_urls")]
pub struct MissingUrl {
    pub id: i64,
    /// The path that was requested.
    pub url: String,
    /// The `Referer` header of the last request.
    pub referer: Option<String>,
    /// The `User-Agent` of the last request.
    pub user_agent: Option<String>,
    /// The client address of the last request.
    pub ip_address: Option<String>,
    /// How many times the URL returned 404.
    #[default]
    pub hit_count: u64,
    /// When the URL was last requested.
    pub last_seen_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
