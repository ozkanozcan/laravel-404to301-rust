//! The package's `en` and `tr` strings, as constants.
//!
//! The PHP package ships these as `resources/lang/{en,tr}/redirect404.php`. `:code` is the placeholder of
//! [`invalid_code`](Lang::invalid_code). The `invalid_code` text lists five codes where the PHP one lists two, because
//! this crate also sends 303, 307 and 308.

/// A language of the built-in strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    /// English.
    #[default]
    En,
    /// Turkish.
    Tr,
}

/// English strings.
pub mod en {
    /// `missing_token`
    pub const MISSING_TOKEN: &str = "Configuration error.";
    /// `circular_redirect`
    pub const CIRCULAR_REDIRECT: &str = "Circular redirect: from_url and to_url cannot be the same.";
    /// `invalid_code`, with the `:code` placeholder.
    pub const INVALID_CODE: &str = "Invalid redirect code :code. Use 301, 302, 303, 307 or 308.";
}

/// Turkish strings.
pub mod tr {
    /// `missing_token`
    pub const MISSING_TOKEN: &str = "Yapılandırma hatası.";
    /// `circular_redirect`
    pub const CIRCULAR_REDIRECT: &str = "Döngüsel yönlendirme: from_url ve to_url aynı olamaz.";
    /// `invalid_code`, with the `:code` placeholder.
    pub const INVALID_CODE: &str = "Geçersiz yönlendirme kodu :code. 301, 302, 303, 307 veya 308 kullanın.";
}

impl Lang {
    /// Parse a locale such as `en`, `tr` or `tr_TR`. Anything else is `None`.
    #[must_use]
    pub fn parse(locale: &str) -> Option<Self> {
        match locale.split(['_', '-']).next()?.to_ascii_lowercase().as_str() {
            "en" => Some(Self::En),
            "tr" => Some(Self::Tr),
            _ => None,
        }
    }

    /// The `missing_token` string.
    #[must_use]
    pub const fn missing_token(self) -> &'static str {
        match self {
            Self::En => en::MISSING_TOKEN,
            Self::Tr => tr::MISSING_TOKEN,
        }
    }

    /// The `circular_redirect` string.
    #[must_use]
    pub const fn circular_redirect(self) -> &'static str {
        match self {
            Self::En => en::CIRCULAR_REDIRECT,
            Self::Tr => tr::CIRCULAR_REDIRECT,
        }
    }

    /// The `invalid_code` string with `:code` replaced.
    #[must_use]
    pub fn invalid_code(self, code: impl std::fmt::Display) -> String {
        let template = match self {
            Self::En => en::INVALID_CODE,
            Self::Tr => tr::INVALID_CODE,
        };

        template.replace(":code", &code.to_string())
    }
}

impl crate::InvalidRedirect {
    /// A short message in the given language. Variants without a translated string use their English text.
    #[must_use]
    pub fn localized(&self, lang: Lang) -> String {
        match self {
            Self::Circular(_) => lang.circular_redirect().to_owned(),
            Self::InvalidCode(code) => lang.invalid_code(code),
            Self::InvalidCodeValue(value) => lang.invalid_code(value),
            other => other.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Lang, en, tr};
    use crate::InvalidRedirect;

    #[test]
    fn parses_locales() {
        assert_eq!(Lang::parse("en"), Some(Lang::En));
        assert_eq!(Lang::parse("tr_TR"), Some(Lang::Tr));
        assert_eq!(Lang::parse("TR-tr"), Some(Lang::Tr));
        assert_eq!(Lang::parse("de"), None);
        assert_eq!(Lang::default(), Lang::En);
    }

    #[test]
    fn strings_match_the_php_package() {
        assert_eq!(Lang::En.missing_token(), "Configuration error.");
        assert_eq!(Lang::Tr.missing_token(), "Yapılandırma hatası.");
        assert_eq!(
            en::CIRCULAR_REDIRECT,
            "Circular redirect: from_url and to_url cannot be the same."
        );
        assert_eq!(
            tr::CIRCULAR_REDIRECT,
            "Döngüsel yönlendirme: from_url ve to_url aynı olamaz."
        );
    }

    #[test]
    fn replaces_the_code_placeholder() {
        assert!(Lang::En.invalid_code(200).starts_with("Invalid redirect code 200."));
        assert!(Lang::Tr.invalid_code(200).starts_with("Geçersiz yönlendirme kodu 200."));
    }

    #[test]
    fn errors_are_localized() {
        let circular = InvalidRedirect::Circular("/a".into());

        assert_eq!(circular.localized(Lang::Tr), tr::CIRCULAR_REDIRECT);
        assert_eq!(circular.localized(Lang::En), en::CIRCULAR_REDIRECT);
        assert!(InvalidRedirect::InvalidCode(7).localized(Lang::Tr).contains("7"));
        assert!(
            InvalidRedirect::UnsafeTarget("x".into())
                .localized(Lang::Tr)
                .contains("Unsafe redirect target")
        );
    }
}
