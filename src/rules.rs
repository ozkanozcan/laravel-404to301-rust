//! Validation of redirect rules and helpers for request paths. No framework needed.

use crate::error::{InvalidRedirect, Result};

/// The redirect status codes a rule may use.
pub const ALLOWED_CODES: [u16; 5] = [301, 302, 303, 307, 308];

/// The longest `from_url`, `to_url`, stored referer and stored user agent, in characters (the columns are
/// `string(255)`).
pub const MAX_COLUMN_LEN: usize = 255;

/// The longest rule note, in characters.
pub const MAX_NOTE_LEN: usize = 255;

/// Whether `code` is a status code a rule may use.
#[must_use]
pub fn is_valid_code(code: i64) -> bool {
    u16::try_from(code).is_ok_and(|code| ALLOWED_CODES.contains(&code))
}

/// Check a rule before it is stored.
///
/// - `from_url` must be a path starting with `/`, without a query string or fragment (the middleware matches the path
///   only, so such a rule could never fire) and at most 255 characters.
/// - `to_url` must be a path or an `http`/`https` URL, without control characters or surrounding whitespace, and at
///   most 255 characters. `javascript:`, `data:`, `vbscript:` and every other scheme are refused.
/// - `to_url` must not point at the `from_url` path, because the lookup ignores the query string, so
///   `/a` -> `/a?x=1` would loop.
/// - `code` must be one of [`ALLOWED_CODES`].
///
/// External targets are allowed on purpose: the rules are written by the site's administrators, and moving a page to
/// another domain is a normal use of a redirect. A rule is trusted data; request data never reaches `to_url`.
///
/// # Errors
///
/// The first problem found, as an [`InvalidRedirect`].
pub fn validate_rule(from_url: &str, to_url: &str, code: i64) -> Result<()> {
    validate_source(from_url)?;
    validate_target(to_url)?;

    if is_circular(from_url, to_url) {
        return Err(InvalidRedirect::Circular(from_url.to_owned()));
    }

    if !is_valid_code(code) {
        return Err(InvalidRedirect::InvalidCode(code));
    }

    Ok(())
}

/// Check a `from_url`, see [`validate_rule`].
///
/// # Errors
///
/// [`InvalidRedirect::MissingField`] or [`InvalidRedirect::InvalidSource`] or [`InvalidRedirect::TooLong`].
pub fn validate_source(from_url: &str) -> Result<()> {
    let invalid = |reason| InvalidRedirect::InvalidSource {
        url: from_url.to_owned(),
        reason,
    };

    if from_url.is_empty() {
        return Err(InvalidRedirect::MissingField("from_url"));
    }

    if from_url.chars().count() > MAX_COLUMN_LEN {
        return Err(InvalidRedirect::TooLong {
            field: "from_url",
            max: MAX_COLUMN_LEN,
        });
    }

    if !from_url.starts_with('/') {
        return Err(invalid("it must start with /"));
    }

    if from_url.contains(['?', '#']) {
        return Err(invalid(
            "it must not contain a query string or fragment, requests are matched by path only",
        ));
    }

    if from_url.chars().any(char::is_control) {
        return Err(invalid("it must not contain control characters"));
    }

    Ok(())
}

/// Check a `to_url`, see [`validate_rule`].
///
/// # Errors
///
/// [`InvalidRedirect::MissingField`], [`InvalidRedirect::UnsafeTarget`] or [`InvalidRedirect::TooLong`].
pub fn validate_target(to_url: &str) -> Result<()> {
    if to_url.is_empty() {
        return Err(InvalidRedirect::MissingField("to_url"));
    }

    if to_url.chars().count() > MAX_COLUMN_LEN {
        return Err(InvalidRedirect::TooLong {
            field: "to_url",
            max: MAX_COLUMN_LEN,
        });
    }

    if !is_safe_target(to_url) {
        return Err(InvalidRedirect::UnsafeTarget(to_url.to_owned()));
    }

    Ok(())
}

/// Whether `to_url` is safe to put in a `Location` header: no control characters, no surrounding whitespace (browsers
/// strip it before reading the scheme) and either a path or an `http`/`https` URL.
#[must_use]
pub fn is_safe_target(to_url: &str) -> bool {
    if to_url.is_empty() || to_url != to_url.trim() || to_url.chars().any(|c| c.is_control() || c == '\\') {
        return false;
    }

    match scheme(to_url) {
        None => true,
        Some(scheme) => scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"),
    }
}

/// The scheme of a URL, when the text before the first `:` has no `/`, `?` or `#`.
fn scheme(url: &str) -> Option<&str> {
    let end = url.find([':', '/', '?', '#'])?;

    (url.as_bytes()[end] == b':').then(|| &url[..end])
}

/// The value of the `Location` header for a stored `to_url`.
///
/// Paths and `http(s)` URLs are used as they are. A target without a leading `/` such as `new-page` is rooted
/// (`/new-page`), which is what the PHP package's `redirect()` does.
#[must_use]
pub fn location(to_url: &str) -> String {
    if to_url.starts_with('/') || scheme(to_url).is_some() {
        to_url.to_owned()
    } else {
        format!("/{to_url}")
    }
}

/// Whether the rule would redirect a path to itself, with trailing slash, query string and fragment ignored.
#[must_use]
pub fn is_circular(from_url: &str, to_url: &str) -> bool {
    target_path(to_url).is_some_and(|path| path == normalize_rule_path(from_url))
}

/// A path the way rules are compared for loop detection: query string and fragment removed, one leading slash, no
/// trailing slash (except for the root). The letter case is kept.
#[must_use]
pub fn normalize_rule_path(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or_default();

    format!("/{}", path.trim_matches('/'))
}

/// The local path a target points at, normalized like [`normalize_rule_path`]. `None` for absolute URLs (and
/// protocol-relative ones), whose host is not known here.
#[must_use]
pub fn target_path(to_url: &str) -> Option<String> {
    if scheme(to_url).is_some() || to_url.starts_with("//") {
        return None;
    }

    Some(normalize_rule_path(to_url))
}

/// How many hops a redirect chain may have before it is treated as a loop.
pub const MAX_CHAIN: usize = 10;

/// What [`ChainWalk::visit`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visit {
    /// The chain ended without coming back: an absolute URL, or a path without an active rule.
    End,
    /// Look up the active rule of this normalized path and pass its target to [`ChainWalk::follow`].
    Lookup(String),
    /// The chain leads back to a path it has seen, or is longer than [`MAX_CHAIN`] hops. It includes the path that
    /// closed the loop.
    Loop(Vec<String>),
}

/// Follows the active rules from a rule's target to see whether they lead back to its source. The lookups are left to
/// the caller (a database query, a map), which makes the walk usable without a framework:
///
/// ```
/// use laravel_404to301::{ChainWalk, Visit};
///
/// let rules = [("/a", "/b"), ("/b", "/a")];
/// let mut walk = ChainWalk::new("/a", "/b");
///
/// let chain = loop {
///     match walk.visit() {
///         Visit::Loop(chain) => break Some(chain),
///         Visit::End => break None,
///         Visit::Lookup(path) => {
///             let target = rules.iter().find(|(from, _)| *from == path).map(|(_, to)| *to);
///
///             walk.follow(target);
///         }
///     }
/// };
///
/// assert_eq!(chain, Some(vec!["/a".to_owned(), "/b".to_owned(), "/a".to_owned()]));
/// ```
#[derive(Debug, Clone)]
pub struct ChainWalk {
    chain: Vec<String>,
    next: Option<String>,
}

impl ChainWalk {
    /// Start at the rule `from_url` to `to_url`.
    #[must_use]
    pub fn new(from_url: &str, to_url: &str) -> Self {
        Self {
            chain: vec![normalize_rule_path(from_url)],
            next: target_path(to_url),
        }
    }

    /// Take the next step.
    pub fn visit(&mut self) -> Visit {
        let Some(path) = self.next.take() else {
            return Visit::End;
        };
        let seen = self.chain.contains(&path);

        self.chain.push(path.clone());

        if seen || self.chain.len() > MAX_CHAIN + 1 {
            return Visit::Loop(self.chain.clone());
        }

        Visit::Lookup(path)
    }

    /// Give the target of the active rule that [`Visit::Lookup`] asked for, or `None` when there is none.
    pub fn follow(&mut self, target: Option<&str>) {
        self.next = target.and_then(target_path);
    }
}

/// The path of a request as the rules see it: one leading `/`, however many the request had. Matches
/// `'/' . ltrim($path, '/')` in the PHP middleware.
#[must_use]
pub fn normalize_path(path: &str) -> String {
    format!("/{}", path.trim_start_matches('/'))
}

/// The first `max` characters of `value`, without cutting a character in half.
#[must_use]
pub fn truncate_chars(value: &str, max: usize) -> String {
    match value.char_indices().nth(max) {
        Some((index, _)) => value[..index].to_owned(),
        None => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_paths_and_http_targets() {
        assert!(validate_rule("/old", "/new", 301).is_ok());
        assert!(validate_rule("/old", "new-page", 302).is_ok());
        assert!(validate_rule("/old", "https://example.com/new?a=1#top", 308).is_ok());
        assert!(validate_rule("/old", "//cdn.example.com/x", 301).is_ok());
    }

    #[test]
    fn refuses_dangerous_schemes() {
        for target in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "data:text/html,hi",
            "vbscript:x",
            "file:///etc/passwd",
            " javascript:alert(1)",
            "java\tscript:alert(1)",
            "ftp://example.com",
            "/ok\r\nSet-Cookie: a=b",
            "/\\evil",
        ] {
            assert!(
                matches!(validate_target(target), Err(InvalidRedirect::UnsafeTarget(_))),
                "{target:?} should be refused"
            );
        }
    }

    #[test]
    fn a_colon_after_the_path_is_not_a_scheme() {
        assert!(validate_target("/a:b").is_ok());
        assert!(validate_target("/page?next=javascript:1").is_ok());
        assert!(validate_target("page#x:y").is_ok());
    }

    #[test]
    fn detects_circular_rules_even_with_a_query_string() {
        assert_eq!(
            validate_rule("/a", "/a", 301),
            Err(InvalidRedirect::Circular("/a".into()))
        );
        assert!(matches!(
            validate_rule("/a", "/a?x=1", 301),
            Err(InvalidRedirect::Circular(_))
        ));
        assert!(matches!(
            validate_rule("/a", "a#top", 301),
            Err(InvalidRedirect::Circular(_))
        ));
        assert!(validate_rule("/a", "https://example.com/a", 301).is_ok());
    }

    #[test]
    fn checks_codes() {
        assert_eq!(validate_rule("/a", "/b", 200), Err(InvalidRedirect::InvalidCode(200)));
        assert_eq!(validate_rule("/a", "/b", -1), Err(InvalidRedirect::InvalidCode(-1)));
        assert_eq!(
            validate_rule("/a", "/b", 70_000),
            Err(InvalidRedirect::InvalidCode(70_000))
        );
        assert!(
            ALLOWED_CODES
                .iter()
                .all(|&code| validate_rule("/a", "/b", code.into()).is_ok())
        );
    }

    #[test]
    fn checks_the_source() {
        assert!(matches!(
            validate_rule("old", "/b", 301),
            Err(InvalidRedirect::InvalidSource { .. })
        ));
        assert!(matches!(
            validate_rule("/old?x=1", "/b", 301),
            Err(InvalidRedirect::InvalidSource { .. })
        ));
        assert!(matches!(
            validate_rule("/old#x", "/b", 301),
            Err(InvalidRedirect::InvalidSource { .. })
        ));
        assert_eq!(
            validate_rule("", "/b", 301),
            Err(InvalidRedirect::MissingField("from_url"))
        );
        assert_eq!(
            validate_rule("/a", "", 301),
            Err(InvalidRedirect::MissingField("to_url"))
        );
    }

    #[test]
    fn checks_lengths() {
        let long = format!("/{}", "a".repeat(255));

        assert!(matches!(
            validate_rule(&long, "/b", 301),
            Err(InvalidRedirect::TooLong { field: "from_url", .. })
        ));
        assert!(matches!(
            validate_rule("/a", &long, 301),
            Err(InvalidRedirect::TooLong { field: "to_url", .. })
        ));
    }

    #[test]
    fn roots_relative_targets() {
        assert_eq!(location("/new"), "/new");
        assert_eq!(location("new"), "/new");
        assert_eq!(location("https://example.com/x"), "https://example.com/x");
        assert_eq!(location("//cdn.example.com/x"), "//cdn.example.com/x");
    }

    #[test]
    fn normalizes_paths_like_php() {
        assert_eq!(normalize_path("/a"), "/a");
        assert_eq!(normalize_path("//a"), "/a");
        assert_eq!(normalize_path(""), "/");
    }

    #[test]
    fn truncates_on_character_boundaries() {
        assert_eq!(truncate_chars("çğış", 2), "çğ");
        assert_eq!(truncate_chars("ab", 5), "ab");
    }
}
