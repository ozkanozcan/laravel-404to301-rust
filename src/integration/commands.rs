use std::path::PathBuf;

use ::laravel::console::{Console, clap, command};
use ::laravel::container::Inject;
use ::laravel::model::create;
use ::laravel::prelude::*;

use crate::import::{self, Format, RuleDraft};
use crate::integration::models::{MissingUrl, Redirect};
use crate::integration::service::RedirectService;
use crate::rules::normalize_rule_path;

/// The sort orders of `redirect:missing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum MissingSort {
    /// Most requested first.
    Hits,
    /// Most recently requested first.
    #[value(name = "last_seen_at")]
    LastSeenAt,
    /// Newest first.
    #[value(name = "created_at")]
    CreatedAt,
}

/// List the URLs that returned 404 and have not yet been redirected.
#[command("redirect:missing")]
pub async fn list_missing_urls(
    /// Maximum number of records to display.
    #[arg(long, default_value_t = 20)]
    limit: u64,
    /// Only show URLs with at least this many hits.
    #[arg(long, default_value_t = 1)]
    min_hits: u64,
    /// Sort by: hits, last_seen_at, created_at.
    #[arg(long, value_enum, default_value = "hits")]
    sort: MissingSort,
    console: &mut Console,
) -> ::laravel::Result<u8> {
    let query = MissingUrl::query().filter(MissingUrl::hit_count.ge(min_hits));
    let query = match sort {
        MissingSort::Hits => query.order_by(MissingUrl::hit_count.desc()),
        MissingSort::LastSeenAt => query.order_by(MissingUrl::last_seen_at.desc()),
        MissingSort::CreatedAt => query.order_by(MissingUrl::created_at.desc()),
    };
    let records = query.order_by(MissingUrl::id.desc()).limit(limit).get().await?;

    if records.is_empty() {
        console.info("No missing URLs recorded yet.");

        return Ok(0);
    }

    console.new_line();
    console.line("Missing URLs");
    console.new_line();
    console.table(
        ["URL", "Hits", "Last Referer", "Last Seen"],
        records.iter().map(|record| {
            [
                record.url.clone(),
                record.hit_count.to_string(),
                record
                    .referer
                    .as_deref()
                    .map_or_else(|| "-".to_owned(), shorten_referer),
                record
                    .last_seen_at
                    .map_or_else(|| "-".to_owned(), |seen| seen.for_humans()),
            ]
        }),
    );
    console.new_line();
    console.info(format!(
        "Showing {} record(s). Use --limit to show more.",
        records.len()
    ));

    Ok(0)
}

fn shorten_referer(referer: &str) -> String {
    if referer.chars().count() > 60 {
        format!("{}...", crate::truncate_chars(referer, 57))
    } else {
        referer.to_owned()
    }
}

/// Delete old missing URL records that have not been seen recently.
#[command("redirect:prune-missing")]
pub async fn prune_missing_urls(
    /// Delete records not seen in this many days.
    #[arg(long, default_value_t = 30)]
    days: u32,
    /// Show how many records would be deleted without actually deleting.
    #[arg(long)]
    dry_run: bool,
    console: &mut Console,
) -> ::laravel::Result<u8> {
    let cutoff = ::laravel::now().minus(i64::from(days).days());
    let stale = MissingUrl::query().filter(MissingUrl::last_seen_at.lt(cutoff) | MissingUrl::last_seen_at.is_null());
    let count = stale.clone().count().await?;

    if count == 0 {
        console.info(format!("No missing URL records older than {days} days found."));

        return Ok(0);
    }

    if dry_run {
        console.warn(format!(
            "[Dry run] Would delete {count} missing URL record(s) older than {days} days."
        ));

        return Ok(0);
    }

    let deleted = stale.delete().await?;

    console.info(format!(
        "Deleted {deleted} missing URL record(s) older than {days} days."
    ));

    Ok(0)
}

/// Import redirect rules from a CSV or JSON file.
#[command("redirect:sync")]
pub async fn sync_redirects(
    /// Path to a CSV or JSON file containing redirect rules.
    file: PathBuf,
    /// Validate the file without writing to the database.
    #[arg(long)]
    dry_run: bool,
    /// Skip invalid rows instead of aborting.
    #[arg(long)]
    skip_errors: bool,
    console: &mut Console,
    service: Inject<RedirectService>,
) -> ::laravel::Result<u8> {
    let shown = file.display();

    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            console.error(format!("File not found: {shown}"));

            return Ok(1);
        }
        Err(error) => {
            console.error(format!("Could not read {shown}: {error}"));

            return Ok(1);
        }
    };

    let extension = file
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    let format = match Format::from_extension(extension) {
        Ok(format) => format,
        Err(error) => {
            console.error(error.to_string());

            return Ok(1);
        }
    };
    let rows = match import::parse(format, &bytes, service.config().default_code) {
        Ok(rows) => rows,
        Err(error) => {
            console.error(error.to_string());

            return Ok(1);
        }
    };

    console.info(format!("Parsed {} row(s) from [{shown}]", rows.len()));
    console.new_line();

    let mut errors = 0_usize;
    let mut valid: Vec<(usize, RuleDraft)> = Vec::new();

    for (index, row) in rows.into_iter().enumerate() {
        match row {
            Ok(rule) => valid.push((index + 1, rule)),
            Err(error) => {
                console.error(format!("Row {}: {}", error.row, error.error));
                errors += 1;
            }
        }
    }

    // Loops need the database (and the other rows of the file), so they are checked after the static validation.
    // An inactive rule never redirects: it ends a chain and is not checked itself.
    let pending: std::collections::HashMap<String, Option<String>> = valid
        .iter()
        .map(|(_, rule)| {
            (
                normalize_rule_path(&rule.from_url),
                rule.is_active.then(|| rule.to_url.clone()),
            )
        })
        .collect();
    let mut accepted = Vec::with_capacity(valid.len());

    for (row, rule) in valid {
        let looped = if rule.is_active {
            service.find_loop_with(&rule.from_url, &rule.to_url, &pending).await?
        } else {
            None
        };

        match looped {
            Some(error) => {
                console.error(format!("Row {row}: {error}"));
                errors += 1;
            }
            None => accepted.push(rule),
        }
    }

    if errors > 0 && !skip_errors {
        console.error(format!(
            "Aborting, {errors} invalid row(s). Nothing was imported. Fix the file or pass --skip-errors."
        ));

        return Ok(1);
    }

    let mut imported = 0_usize;

    for rule in &accepted {
        if !dry_run {
            Redirect::update_or_create(
                Redirect::from_url.eq(rule.from_url.clone()),
                create!(Redirect {
                    to_url: rule.to_url.clone(),
                    redirect_code: rule.redirect_code,
                    is_active: rule.is_active,
                    note: rule.note.clone(),
                    ..
                }),
            )
            .await?;

            if let Err(error) = service.forget_cache(&rule.from_url).await {
                tracing::warn!(%error, url = %rule.from_url, "redirect404: could not forget the cached lookup");
            }
        }

        console.line(format!(
            "  ok {} -> {} [{}]",
            rule.from_url, rule.to_url, rule.redirect_code
        ));
        imported += 1;
    }

    console.new_line();

    if dry_run {
        console.warn(format!("[Dry run] Would import {imported} rule(s). Skipped: {errors}."));
    } else {
        console.info(format!("Import complete. Imported: {imported}. Skipped: {errors}."));
    }

    Ok(0)
}
