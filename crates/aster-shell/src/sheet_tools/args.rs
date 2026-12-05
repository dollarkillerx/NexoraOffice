//! What the workbook tools read out of their arguments: ranges (cells,
//! columns, rows), colours, switches, numbers and words from a fixed list.
//! Every refusal says which argument and what it may be.

use aster_sheets::{CellRange, CellRef, MAX_COLUMNS, MAX_ROWS, Rgba};
use serde_json::Value;

/// What a range names: cells, whole columns or whole rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Span {
    Cells,
    Columns,
    Rows,
}

/// A range as the tools write it: `B2:D9`, `B3`, `A:C`, `C`, `3:5`, `5`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub range: CellRange,
    pub span: Span,
}

#[cfg(test)]
impl Target {
    /// The columns or rows it covers, as first and last index.
    fn lines(&self) -> (u32, u32) {
        match self.span {
            Span::Columns => (self.range.first.col, self.range.last.col),
            _ => (self.range.first.row, self.range.last.row),
        }
    }
}

const HINT: &str = "write it like B2:D9, B3, columns like A:C or rows like 3:5";

/// Parse a range. `$` and case do not matter.
pub(super) fn parse_target(text: &str) -> Result<Target, String> {
    let cleaned: String = text
        .trim()
        .chars()
        .filter(|c| *c != '$')
        .collect::<String>()
        .to_ascii_uppercase();
    let bad = || format!("{text:?} is not a range; {HINT}");
    let (first, last) = match cleaned.split_once(':') {
        Some((a, b)) => (a, b),
        None => (cleaned.as_str(), cleaned.as_str()),
    };
    let letters = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_uppercase());
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if letters(first) && letters(last) {
        let a = aster_sheets::address::column_index(first).ok_or_else(bad)?;
        let b = aster_sheets::address::column_index(last).ok_or_else(bad)?;
        if a >= MAX_COLUMNS || b >= MAX_COLUMNS {
            return Err(bad());
        }
        return Ok(Target {
            range: CellRange::new(CellRef::new(0, a), CellRef::new(MAX_ROWS - 1, b)),
            span: Span::Columns,
        });
    }
    if digits(first) && digits(last) {
        let a: u32 = first.parse().map_err(|_| bad())?;
        let b: u32 = last.parse().map_err(|_| bad())?;
        if a == 0 || b == 0 || a > MAX_ROWS || b > MAX_ROWS {
            return Err(bad());
        }
        return Ok(Target {
            range: CellRange::new(CellRef::new(a - 1, 0), CellRef::new(b - 1, MAX_COLUMNS - 1)),
            span: Span::Rows,
        });
    }
    let range = CellRange::parse(&cleaned)
        .or_else(|| CellRef::parse(&cleaned).map(CellRange::single))
        .ok_or_else(bad)?;
    Ok(Target {
        range,
        span: Span::Cells,
    })
}

/// A range argument, required.
pub(super) fn target(args: &Value, name: &str) -> Result<Target, String> {
    let text = text(args, name).ok_or_else(|| format!("`{name}` is needed; {HINT}"))?;
    parse_target(text)
}

/// A range argument that may be left out.
pub(super) fn optional_target(args: &Value, name: &str) -> Result<Option<Target>, String> {
    text(args, name).map(parse_target).transpose()
}

/// A text argument, trimmed; `None` when missing or empty.
pub(super) fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// A text argument that may be empty (`""` removes a title); `None` when
/// it is not given at all.
pub(super) fn text_or_empty<'a>(args: &'a Value, name: &str) -> Result<Option<&'a str>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim())),
        Some(_) => Err(format!("`{name}` must be text")),
    }
}

pub(super) fn flag(args: &Value, name: &str) -> Result<Option<bool>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("`{name}` must be true or false")),
    }
}

pub(super) fn number(args: &Value, name: &str) -> Result<Option<f64>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|v| v.is_finite())
            .map(Some)
            .ok_or_else(|| format!("`{name}` must be a number")),
        Some(_) => Err(format!("`{name}` must be a number")),
    }
}

/// A whole number within `min..=max`.
pub(super) fn integer(args: &Value, name: &str, min: i64, max: i64) -> Result<Option<i64>, String> {
    let Some(value) = number(args, name)? else {
        return Ok(None);
    };
    if value.fract() != 0.0 || value < min as f64 || value > max as f64 {
        return Err(format!(
            "`{name}` must be a whole number from {min} to {max}"
        ));
    }
    Ok(Some(value as i64))
}

/// One of a fixed list of words.
pub(super) fn word<'a>(
    args: &'a Value,
    name: &str,
    allowed: &[&str],
) -> Result<Option<&'a str>, String> {
    let Some(value) = text(args, name) else {
        return Ok(None);
    };
    match allowed.iter().find(|a| a.eq_ignore_ascii_case(value)) {
        Some(_) => Ok(Some(value)),
        None => Err(format!(
            "`{name}` must be one of {}; got {value:?}",
            allowed.join(", ")
        )),
    }
}

/// A colour: `#RRGGBB` or a name; `None` for none and automatic.
pub(super) fn colour(text: &str) -> Result<Option<Rgba>, String> {
    crate::doc_tools::parse_color(text)
}

/// A colour that must be one (not "none").
pub(super) fn solid(text: &str, name: &str) -> Result<Rgba, String> {
    colour(text)?.ok_or_else(|| format!("`{name}` needs a colour, not \"none\""))
}

/// The cell a text names, as `B2`.
pub(super) fn cell(text: &str, name: &str) -> Result<CellRef, String> {
    let target = parse_target(text)?;
    if target.span != Span::Cells || target.range.first != target.range.last {
        return Err(format!("`{name}` must be one cell like B2"));
    }
    Ok(target.range.first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_name_cells_columns_and_rows() {
        let t = parse_target("$b$2:d9").unwrap();
        assert_eq!(
            (t.range.to_string().as_str(), t.span),
            ("B2:D9", Span::Cells)
        );
        let t = parse_target("b3").unwrap();
        assert_eq!(t.range.to_string(), "B3");
        let t = parse_target("A:C").unwrap();
        assert_eq!((t.span, t.lines()), (Span::Columns, (0, 2)));
        assert_eq!(parse_target("c").unwrap().lines(), (2, 2));
        let t = parse_target("3:5").unwrap();
        assert_eq!((t.span, t.lines()), (Span::Rows, (2, 4)));
        assert_eq!(parse_target("7").unwrap().lines(), (6, 6));
        for bad in ["", "A0", "0:3", "1:2000000", "ZZZZZ:A", "B2:", "x y"] {
            assert!(
                parse_target(bad).unwrap_err().contains("not a range"),
                "{bad}"
            );
        }
    }

    #[test]
    fn arguments_are_checked_by_name() {
        let args = serde_json::json!({"n": 2.5, "k": 3, "w": "Left", "b": "yes", "t": "  "});
        assert_eq!(number(&args, "n"), Ok(Some(2.5)));
        assert_eq!(integer(&args, "k", 0, 5), Ok(Some(3)));
        assert!(integer(&args, "n", 0, 5).unwrap_err().contains("`n`"));
        assert!(integer(&args, "k", 4, 5).unwrap_err().contains("4 to 5"));
        assert_eq!(word(&args, "w", &["left", "right"]), Ok(Some("Left")));
        assert!(word(&args, "w", &["up"]).unwrap_err().contains("one of up"));
        assert!(flag(&args, "b").unwrap_err().contains("true or false"));
        assert_eq!(text(&args, "t"), None);
        assert_eq!(flag(&args, "missing"), Ok(None));
        assert!(cell("B2:C3", "to").is_err());
        assert_eq!(cell("c4", "to").unwrap().to_string(), "C4");
    }
}
