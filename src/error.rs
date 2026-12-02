//! Typed errors for the core.

/// Result type used across the crate.
pub type Result<T, E = InvalidRedirect> = std::result::Result<T, E>;

/// A redirect rule that cannot be stored or followed.
///
/// This is the counterpart of the PHP package's `InvalidRedirectException`, with a variant per reason instead of two
/// named constructors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidRedirect {
    /// `from_url` and `to_url` point at the same path, so the rule would redirect to itself.
    #[error("Circular redirect detected: from_url and to_url are identical [{0}]. A redirect cannot point to itself.")]
    Circular(String),
    /// Following the active rules from `to_url` leads back to `from_url`.
    #[error("Redirect loop detected: {}.", .0.join(" -> "))]
    Loop(Vec<String>),
    /// The status code is not a redirect code this crate sends.
    #[error(
        "Invalid redirect code [{0}]. Allowed values are 301 (Moved Permanently), 302 (Found), 303 (See Other), 307 (Temporary Redirect) and 308 (Permanent Redirect)."
    )]
    InvalidCode(i64),
    /// The status code is not a number.
    #[error("Invalid redirect code [{0}]. Use a number such as 301 or 302.")]
    InvalidCodeValue(String),
    /// The `is_active` value of an import row is not `true`/`false`, `1`/`0`, `yes`/`no` or `on`/`off`.
    #[error("The is_active field must be true/false, 1/0, yes/no or on/off.")]
    InvalidActiveValue(String),
    /// A required field is missing or empty.
    #[error("The {0} field is required.")]
    MissingField(&'static str),
    /// `from_url` can never match a request.
    #[error("Invalid from_url [{url}]: {reason}")]
    InvalidSource {
        /// The rejected source path.
        url: String,
        /// Why it was rejected.
        reason: &'static str,
    },
    /// `to_url` is not a path or an `http`/`https` URL, or it contains control characters.
    #[error("Unsafe redirect target [{0}]. Use a path starting with / or an http(s) URL.")]
    UnsafeTarget(String),
    /// A value does not fit its column.
    #[error("The {field} field may not be longer than {max} characters.")]
    TooLong {
        /// The field name.
        field: &'static str,
        /// The longest accepted value, in characters.
        max: usize,
    },
    /// A row of an import file is not an object or has the wrong number of columns.
    #[error("Malformed row: {0}")]
    MalformedRow(String),
}

impl InvalidRedirect {
    /// A short machine-readable name of the reason, the same one the PHP package's `InvalidRedirectException::kind()`
    /// returns: `circular`, `loop`, `invalid_code`, `invalid_code_value`, `invalid_active_value`, `missing_field`,
    /// `invalid_source`, `unsafe_target`, `too_long` or `malformed_row`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Circular(_) => "circular",
            Self::Loop(_) => "loop",
            Self::InvalidCode(_) => "invalid_code",
            Self::InvalidCodeValue(_) => "invalid_code_value",
            Self::InvalidActiveValue(_) => "invalid_active_value",
            Self::MissingField(_) => "missing_field",
            Self::InvalidSource { .. } => "invalid_source",
            Self::UnsafeTarget(_) => "unsafe_target",
            Self::TooLong { .. } => "too_long",
            Self::MalformedRow(_) => "malformed_row",
        }
    }
}

/// An import file that cannot be read at all, as opposed to a single bad row.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// The extension is neither `csv` nor `json`.
    #[error("Unsupported file type [{0}]. Use .csv or .json")]
    UnsupportedFormat(String),
    /// The JSON is not an array of objects.
    #[error("Invalid JSON structure. Expected an array of objects.")]
    InvalidJson,
    /// The CSV has no header row.
    #[error("The CSV file has no header row.")]
    MissingHeader,
}

impl ImportError {
    /// A short machine-readable name of the reason, the same one the PHP package's `InvalidImportFileException`
    /// carries: `unsupported_format`, `invalid_json` or `missing_header`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::UnsupportedFormat(_) => "unsupported_format",
            Self::InvalidJson => "invalid_json",
            Self::MissingHeader => "missing_header",
        }
    }
}
