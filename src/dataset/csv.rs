//! Minimal quote-aware CSV reader for the validated dataset files.

use crate::{Error, Result};

/// One CSV record with its starting line number.
#[derive(Clone, Debug)]
pub struct CsvRow {
    pub line: usize,
    pub fields: Vec<String>,
}

/// Parse an RFC-4180-like CSV document.
///
/// Fields may be quoted and may contain commas.  Doubled quotes inside a
/// quoted field represent one quote character.  Carriage returns are ignored
/// so both LF and CRLF files work.
pub fn parse(text: &str) -> Result<Vec<CsvRow>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut line = 1usize;
    let mut record_line = 1usize;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            match ch {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                }
                '\n' => {
                    line += 1;
                    field.push('\n');
                }
                _ => field.push(ch),
            }
            continue;
        }

        match ch {
            '"' => {
                if field.is_empty() {
                    in_quotes = true;
                } else {
                    field.push('"');
                }
            }
            ',' => {
                fields.push(std::mem::take(&mut field));
            }
            '\n' => {
                fields.push(std::mem::take(&mut field));
                rows.push(CsvRow {
                    line: record_line,
                    fields: std::mem::take(&mut fields),
                });
                line += 1;
                record_line = line;
            }
            '\r' => {}
            _ => field.push(ch),
        }
    }

    if in_quotes {
        return Err(Error::InvalidCsv {
            line,
            reason: "unterminated quoted field".to_string(),
        });
    }

    if !field.is_empty() || !fields.is_empty() {
        fields.push(field);
        rows.push(CsvRow {
            line: record_line,
            fields,
        });
    }

    Ok(rows)
}

/// Locate a named column in a header record.
pub fn column(row: &CsvRow, name: &str) -> Result<usize> {
    row.fields
        .iter()
        .position(|field| field == name)
        .ok_or_else(|| Error::InvalidCsv {
            line: row.line,
            reason: format!("missing column {name:?}"),
        })
}

/// Fetch a field by column index.
pub fn field<'a>(row: &'a CsvRow, index: usize, name: &str) -> Result<&'a str> {
    row.fields
        .get(index)
        .map(String::as_str)
        .ok_or_else(|| Error::InvalidCsv {
            line: row.line,
            reason: format!("missing value for column {name:?}"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_fields_with_commas() {
        let rows = parse("a,b\n\"[2, 0, -512]\",x\n").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].fields, vec!["[2, 0, -512]", "x"]);
    }

    #[test]
    fn parses_doubled_quotes() {
        let rows = parse("\"a\"\"b\",c\n").unwrap();
        assert_eq!(rows[0].fields, vec!["a\"b", "c"]);
    }

    #[test]
    fn handles_crlf_and_missing_final_newline() {
        let rows = parse("a,b\r\n1,2").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].fields, vec!["1", "2"]);
    }

    #[test]
    fn rejects_unterminated_quotes() {
        assert!(matches!(parse("\"a,b\n"), Err(Error::InvalidCsv { .. })));
    }
}
