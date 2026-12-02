//! The framework-independent core: validate redirect rules, match ignore patterns and read a rule file.
//!
//! ```shell
//! cargo run --example plain --no-default-features
//! ```

use laravel_404to301::import::{self, Format};
use laravel_404to301::{InvalidRedirect, Lang, glob_match, location, validate_rule};

fn main() {
    // Rules are validated before they are stored.
    println!("{:?}", validate_rule("/old-page", "/new-page", 301));
    println!("{:?}", validate_rule("/old-page", "/old-page", 301));
    println!("{:?}", validate_rule("/old-page", "javascript:alert(1)", 301));
    println!("{:?}", validate_rule("/old-page", "/new-page", 200));

    // Relative targets are rooted, absolute http(s) URLs are kept.
    println!("{}", location("new-page"));
    println!("{}", location("https://example.com/new"));

    // The ignore patterns are fnmatch globs.
    println!("{}", glob_match("*.css", "/assets/app.css"));
    println!("{}", glob_match("/.well-known/*", "/blog/post"));

    // A rule file, as `redirect:sync` reads it.
    let csv = "from_url,to_url,redirect_code\n/old-about-us,/about,301\n/promo,/offers,302\n/loop,/loop,301\n";

    for row in import::parse(Format::Csv, csv.as_bytes(), 301).expect("the CSV has a header") {
        match row {
            Ok(rule) => println!("{} -> {} [{}]", rule.from_url, rule.to_url, rule.redirect_code),
            Err(error) => println!("row {}: {}", error.row, error.error),
        }
    }

    // Errors have English and Turkish strings.
    let error = InvalidRedirect::InvalidCode(200);

    println!("{}", error.localized(Lang::En));
    println!("{}", error.localized(Lang::Tr));
}
