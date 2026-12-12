//! Telling a formula that cannot be read from one that can, before it is
//! stored.
//!
//! The formula engine stages every formula as text and reads them all when
//! it calculates; one that does not parse makes the whole calculation fail,
//! for every formula of the workbook. On a server that anyone may type into,
//! one person's `=SUM(` must not stop the calculation for everyone, so a
//! formula that does not read is refused when it comes in.

use std::sync::Arc;

use aster_calc::Formualizer;
use aster_sheets::{CalcEngine, Cancel, Cell, SheetBuilder, SheetKind, Value, Workbook};

/// Excel's own limits: a formula of at most 8,192 characters, nested at most
/// 64 deep.
const MAX_LENGTH: usize = 8_192;
const MAX_DEPTH: usize = 64;

/// Why a formula (without its `=`) is not taken, in words for the caller.
pub fn problem(formula: &str) -> Option<String> {
    if formula.chars().count() > MAX_LENGTH {
        return Some("a formula may have at most 8,192 characters".to_owned());
    }
    // The parser recurses on nesting: refuse what Excel refuses before it
    // gets there.
    let (mut depth, mut deepest, mut in_text) = (0usize, 0usize, false);
    for c in formula.chars() {
        match c {
            '"' => in_text = !in_text,
            '(' | '{' if !in_text => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            ')' | '}' if !in_text => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if deepest > MAX_DEPTH {
        return Some("a formula may be nested at most 64 levels deep".to_owned());
    }
    None
}

/// The first of `formulas` that the engine cannot read, if there is one.
pub fn first_unreadable(formulas: &[&str]) -> Option<usize> {
    if formulas.is_empty() || reads_all(formulas) {
        return None;
    }
    // Halve until one is left: every formula is read once or twice.
    let (mut from, mut to) = (0, formulas.len());
    while to - from > 1 {
        let middle = from + (to - from) / 2;
        if reads_all(&formulas[from..middle]) {
            from = middle;
        } else {
            to = middle;
        }
    }
    Some(from)
}

fn reads_all(formulas: &[&str]) -> bool {
    let mut sheet = SheetBuilder::new("Probe", SheetKind::Worksheet);
    for (i, formula) in formulas.iter().enumerate() {
        let mut cell = Cell::new(0, Value::Empty);
        cell.formula = Some(Arc::from(*formula));
        sheet.push(i as u32, cell);
    }
    let workbook = Workbook {
        sheets: vec![sheet.finish()],
        ..Workbook::default()
    };
    match Formualizer::load(&workbook) {
        Ok(mut engine) => engine.apply(&[], &Cancel::new()).is_ok(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_that_read_pass_and_the_first_that_does_not_is_found() {
        assert_eq!(first_unreadable(&[]), None);
        assert_eq!(
            first_unreadable(&["SUM(A1:A3)", "B1*2", "FOO(1)", "IF(A1,\"x\",2)"]),
            None
        );
        assert_eq!(first_unreadable(&["1+1", "SUM(", "2", "3+"]), Some(1));
        assert_eq!(first_unreadable(&["1+1", "2", "3", "\"abc"]), Some(3));
        assert_eq!(first_unreadable(&[")"]), Some(0));
    }

    #[test]
    fn excels_limits_are_kept() {
        assert!(problem("SUM(A1)").is_none());
        let deep = format!("{}1{}", "(".repeat(65), ")".repeat(65));
        assert!(problem(&deep).is_some());
        let fine = format!("{}1{}", "(".repeat(64), ")".repeat(64));
        assert!(problem(&fine).is_none());
        // Brackets in text do not count.
        assert!(problem(&format!("\"{}\"", "(".repeat(100))).is_none());
        assert!(problem(&"1+".repeat(5_000)).is_some());
    }
}
