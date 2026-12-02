//! A small `fnmatch()` for the ignore patterns.

/// Whether `text` matches the glob `pattern`, as PHP's `fnmatch()` does without flags: `*` matches any run of
/// characters (including `/`), `?` one character, `[abc]`, `[a-z]` and `[!abc]` a character class and `\` escapes.
///
/// The comparison ignores letter case. PHP's `fnmatch()` is case sensitive, so `*.css` let `STYLE.CSS` through; asset
/// requests with an upper-case extension are noise as well.
#[must_use]
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();

    matches(&pattern, &text)
}

fn matches(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;

    while t < text.len() {
        let step = match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
                continue;
            }
            Some('?') => Some(p + 1),
            Some('[') => class(pattern, p, text[t]),
            Some('\\') if p + 1 < pattern.len() => (pattern[p + 1] == text[t]).then_some(p + 2),
            Some(&c) => (c == text[t]).then_some(p + 1),
            None => None,
        };

        match (step, star) {
            (Some(next), _) => {
                p = next;
                t += 1;
            }
            (None, Some((star_p, star_t))) => {
                p = star_p + 1;
                t = star_t + 1;
                star = Some((star_p, star_t + 1));
            }
            (None, None) => return false,
        }
    }

    pattern[p..].iter().all(|&c| c == '*')
}

/// Match a `[...]` class starting at `start` against `c`. Returns the index just after the class when `c` matches.
/// An unterminated class never matches.
fn class(pattern: &[char], start: usize, c: char) -> Option<usize> {
    let mut index = start + 1;
    let negate = matches!(pattern.get(index), Some('!' | '^'));

    if negate {
        index += 1;
    }

    let first = index;
    let mut matched = false;

    loop {
        let &current = pattern.get(index)?;

        if current == ']' && index > first {
            return (matched != negate).then_some(index + 1);
        }

        let low = if current == '\\' && index + 1 < pattern.len() {
            index += 1;
            pattern[index]
        } else {
            current
        };

        if pattern.get(index + 1) == Some(&'-') && pattern.get(index + 2).is_some_and(|&end| end != ']') {
            let high = pattern[index + 2];

            if (low..=high).contains(&c) {
                matched = true;
            }

            index += 3;
        } else {
            if low == c {
                matched = true;
            }

            index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::glob_match;

    #[test]
    fn star_matches_across_slashes() {
        assert!(glob_match("*.css", "/assets/app.css"));
        assert!(glob_match("/.well-known/*", "/.well-known/acme/token"));
        assert!(glob_match("/favicon*", "/favicon.ico"));
        assert!(!glob_match("*.css", "/app.css.map"));
        assert!(glob_match("/sitemap*", "/sitemap"));
    }

    #[test]
    fn question_mark_and_classes() {
        assert!(glob_match("/a?c", "/abc"));
        assert!(!glob_match("/a?c", "/ac"));
        assert!(glob_match("/[a-c]x", "/bx"));
        assert!(!glob_match("/[a-c]x", "/dx"));
        assert!(glob_match("/[!a-c]x", "/dx"));
        assert!(glob_match("/[^a-c]x", "/dx"));
        assert!(!glob_match("/[!a-c]x", "/ax"));
    }

    #[test]
    fn escapes_and_unterminated_classes() {
        assert!(glob_match(r"/a\*b", "/a*b"));
        assert!(!glob_match(r"/a\*b", "/axb"));
        assert!(!glob_match("/[ab", "/a"));
        assert!(!glob_match("/[ab", "/[ab"));
    }

    #[test]
    fn matching_ignores_case() {
        assert!(glob_match("*.css", "/STYLE.CSS"));
        assert!(glob_match("/Robots.TXT", "/robots.txt"));
    }

    #[test]
    fn exact_and_empty_patterns() {
        assert!(glob_match("/robots.txt", "/robots.txt"));
        assert!(!glob_match("/robots.txt", "/robots.txt2"));
        assert!(glob_match("", ""));
        assert!(!glob_match("", "/"));
        assert!(glob_match("*", ""));
    }
}
