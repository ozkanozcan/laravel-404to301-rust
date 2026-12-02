//! Reading redirect rules from CSV and JSON files, as `redirect:sync` does.

use serde_json::Value;

use crate::error::{ImportError, InvalidRedirect};
use crate::rules::{MAX_NOTE_LEN, validate_rule};

/// A validated rule from an import file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDraft {
    /// The source path.
    pub from_url: String,
    /// The target path or URL.
    pub to_url: String,
    /// The status code.
    pub redirect_code: u16,
    /// Whether the rule is active.
    pub is_active: bool,
    /// An optional note.
    pub note: Option<String>,
}

/// A row that failed validation, with its 1-based position among the data rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowError {
    /// The 1-based data row.
    pub row: usize,
    /// What is wrong with it.
    pub error: InvalidRedirect,
}

/// The file formats `redirect:sync` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A header row followed by `from_url,to_url[,redirect_code,is_active,note]` rows.
    Csv,
    /// An array of objects with the same keys.
    Json,
}

impl Format {
    /// The format for a file extension (`csv` or `json`, in any letter case).
    ///
    /// # Errors
    ///
    /// [`ImportError::UnsupportedFormat`] for any other extension.
    pub fn from_extension(extension: &str) -> Result<Self, ImportError> {
        match extension.to_ascii_lowercase().as_str() {
            "csv" => Ok(Self::Csv),
            "json" => Ok(Self::Json),
            other => Err(ImportError::UnsupportedFormat(other.to_owned())),
        }
    }
}

/// Parse and validate an import file. Every data row yields either a [`RuleDraft`] or a [`RowError`], in file order.
///
/// A row without a `redirect_code` (or with an empty one) gets `default_code`. `is_active` defaults to `true` (also
/// for an empty cell) and reads `false`, `0`, `no` and `off` as off.
///
/// # Errors
///
/// An [`ImportError`] when the file as a whole cannot be read (invalid JSON structure, no CSV header).
pub fn parse(format: Format, bytes: &[u8], default_code: u16) -> Result<Vec<Result<RuleDraft, RowError>>, ImportError> {
    let rows = match format {
        Format::Json => json_rows(bytes)?,
        Format::Csv => csv_rows(bytes)?,
    };

    Ok(rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            row.and_then(|row| draft(&row, default_code))
                .map_err(|error| RowError { row: index + 1, error })
        })
        .collect())
}

/// One row before validation: the values as text.
#[derive(Default)]
struct RawRow {
    from_url: Option<String>,
    to_url: Option<String>,
    redirect_code: Option<String>,
    is_active: Option<String>,
    note: Option<String>,
}

fn draft(row: &RawRow, default_code: u16) -> Result<RuleDraft, InvalidRedirect> {
    let from_url = row.from_url.as_deref().unwrap_or_default().trim().to_owned();
    let to_url = row.to_url.as_deref().unwrap_or_default().trim().to_owned();
    let code = match row.redirect_code.as_deref().map(str::trim) {
        None | Some("") => i64::from(default_code),
        Some(text) => text
            .parse::<i64>()
            .map_err(|_| InvalidRedirect::InvalidCodeValue(text.to_owned()))?,
    };

    validate_rule(&from_url, &to_url, code)?;

    let note = row
        .note
        .as_deref()
        .map(str::trim)
        .filter(|note| !note.is_empty())
        .map(str::to_owned);

    if note.as_ref().is_some_and(|note| note.chars().count() > MAX_NOTE_LEN) {
        return Err(InvalidRedirect::TooLong {
            field: "note",
            max: MAX_NOTE_LEN,
        });
    }

    Ok(RuleDraft {
        from_url,
        to_url,
        redirect_code: u16::try_from(code).map_err(|_| InvalidRedirect::InvalidCode(code))?,
        is_active: parse_active(row.is_active.as_deref())?,
        note,
    })
}

/// A missing or blank value means active, as in the PHP package. Anything that is not a recognised boolean is an
/// error rather than a guess.
fn parse_active(value: Option<&str>) -> Result<bool, InvalidRedirect> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(true);
    };

    match value.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(InvalidRedirect::InvalidActiveValue(value.to_owned())),
    }
}

fn json_rows(bytes: &[u8]) -> Result<Vec<Result<RawRow, InvalidRedirect>>, ImportError> {
    // A byte order mark is not valid JSON, but spreadsheet and editor exports often start with one.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(bytes) else {
        return Err(ImportError::InvalidJson);
    };

    Ok(items
        .iter()
        .map(|item| match item {
            Value::Object(object) => Ok(RawRow {
                from_url: string(object.get("from_url")),
                to_url: string(object.get("to_url")),
                redirect_code: scalar(object.get("redirect_code")),
                is_active: scalar(object.get("is_active")),
                note: scalar(object.get("note")),
            }),
            _ => Err(InvalidRedirect::MalformedRow("expected an object".into())),
        })
        .collect())
}

/// A JSON string. Anything else (numbers included) is absent, so the field counts as missing.
fn string(value: Option<&Value>) -> Option<String> {
    value?.as_str().map(str::to_owned)
}

/// A JSON string, number or boolean as text. `null`, arrays and objects are absent.
fn scalar(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn csv_rows(bytes: &[u8]) -> Result<Vec<Result<RawRow, InvalidRedirect>>, ImportError> {
    // Spreadsheet exports start with a byte order mark, which would end up in the first header name.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
    let headers: Vec<String> = reader
        .headers()
        .map_err(|_| ImportError::MissingHeader)?
        .iter()
        .map(|header| header.trim().to_owned())
        .collect();

    if headers.iter().all(String::is_empty) {
        return Err(ImportError::MissingHeader);
    }

    Ok(reader
        .records()
        .map(|record| {
            let record = record.map_err(|error| InvalidRedirect::MalformedRow(error.to_string()))?;

            if record.len() != headers.len() {
                return Err(InvalidRedirect::MalformedRow(format!(
                    "expected {} columns, found {}",
                    headers.len(),
                    record.len()
                )));
            }

            let mut row = RawRow::default();

            for (header, value) in headers.iter().zip(record.iter()) {
                let value = Some(value.trim().to_owned());

                match header.as_str() {
                    "from_url" => row.from_url = value,
                    "to_url" => row.to_url = value,
                    "redirect_code" => row.redirect_code = value,
                    "is_active" => row.is_active = value,
                    "note" => row.note = value,
                    _ => {}
                }
            }

            Ok(row)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(result: &Result<RuleDraft, RowError>) -> &RuleDraft {
        result.as_ref().expect("the row should be valid")
    }

    #[test]
    fn reads_csv_with_defaults_and_a_byte_order_mark() {
        let csv = "\u{feff}from_url,to_url,redirect_code,is_active,note\n/a,/b,,no,moved\n/c,/d,302,1,\n";
        let rows = parse(Format::Csv, csv.as_bytes(), 301).unwrap();

        assert_eq!(rows.len(), 2);
        assert_eq!(ok(&rows[0]).redirect_code, 301);
        assert!(!ok(&rows[0]).is_active);
        assert_eq!(ok(&rows[0]).note.as_deref(), Some("moved"));
        assert_eq!(ok(&rows[1]).redirect_code, 302);
        assert!(ok(&rows[1]).is_active);
        assert_eq!(ok(&rows[1]).note, None);
    }

    #[test]
    fn csv_rows_with_the_wrong_column_count_are_errors() {
        let rows = parse(Format::Csv, b"from_url,to_url\n/a,/b\n/c\n", 301).unwrap();

        assert!(rows[0].is_ok());
        assert!(matches!(
            rows[1],
            Err(RowError {
                row: 2,
                error: InvalidRedirect::MalformedRow(_)
            })
        ));
    }

    #[test]
    fn reads_json_values_of_any_scalar_type() {
        let json = r#"[{"from_url":"/a","to_url":"/b","redirect_code":302,"is_active":false},
                       {"from_url":"/c","to_url":"/d","redirect_code":"301"},
                       "oops",
                       {"from_url":"/e","to_url":"javascript:alert(1)"},
                       {"from_url":"/f","to_url":"/f"},
                       {"from_url":"/g","to_url":"/h","redirect_code":"abc"}]"#;
        let rows = parse(Format::Json, json.as_bytes(), 301).unwrap();

        assert_eq!(ok(&rows[0]).redirect_code, 302);
        assert!(!ok(&rows[0]).is_active);
        assert_eq!(ok(&rows[1]).redirect_code, 301);
        assert!(matches!(
            &rows[2],
            Err(RowError {
                row: 3,
                error: InvalidRedirect::MalformedRow(_)
            })
        ));
        assert!(matches!(
            &rows[3],
            Err(RowError {
                error: InvalidRedirect::UnsafeTarget(_),
                ..
            })
        ));
        assert!(matches!(
            &rows[4],
            Err(RowError {
                error: InvalidRedirect::Circular(_),
                ..
            })
        ));
        assert!(matches!(
            &rows[5],
            Err(RowError {
                error: InvalidRedirect::InvalidCodeValue(_),
                ..
            })
        ));
    }

    #[test]
    fn rejects_files_that_cannot_be_read() {
        assert!(matches!(
            parse(Format::Json, b"{\"a\":1}", 301),
            Err(ImportError::InvalidJson)
        ));
        assert!(matches!(
            parse(Format::Json, b"nope", 301),
            Err(ImportError::InvalidJson)
        ));
        assert!(matches!(parse(Format::Csv, b"", 301), Err(ImportError::MissingHeader)));
        assert!(matches!(
            Format::from_extension("xml"),
            Err(ImportError::UnsupportedFormat(_))
        ));
        assert_eq!(Format::from_extension("CSV").unwrap(), Format::Csv);
    }
}
