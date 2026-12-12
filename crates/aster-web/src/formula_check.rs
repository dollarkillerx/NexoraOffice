//! Telling a formula that cannot be read from one that can, before it is
//! stored.
//!
//! The formula engine stages every formula as text and reads them all when
//! it calculates; one that does not parse makes the whole calculation fail,
//! for every formula of the workbook. On a server that anyone may type into,
//! one person's `=SUM(` must not stop the calculation for everyone, so a
//! formula that does not read is refused when it comes in.

use aster_calc::Formualizer;
use aster_sheets::{CalcEngine, Cancel, CellRef, Edit, SheetBuilder, SheetKind, Workbook};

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

/// The first of `formulas` (where each is to go, on the sheet called
/// `sheet`) that the engine cannot calculate, if there is one. A formula
/// that refers to its own cell is among them: the engine gives up on the
/// whole workbook for it, where Excel only warns.
pub fn first_unreadable(sheet: &str, formulas: &[(CellRef, &str)]) -> Option<usize> {
    if formulas.is_empty() || reads_all(sheet, formulas, &(0..formulas.len()).collect::<Vec<_>>()) {
        return None;
    }
    // Halve until one is left: every formula is read once or twice.
    let all: Vec<usize> = (0..formulas.len()).collect();
    let (mut from, mut to) = (0, formulas.len());
    while to - from > 1 {
        let middle = from + (to - from) / 2;
        if reads_all(sheet, formulas, &all[from..middle]) {
            from = middle;
        } else {
            to = middle;
        }
    }
    Some(from)
}

fn reads_all(sheet: &str, formulas: &[(CellRef, &str)], which: &[usize]) -> bool {
    // The formulas go in as edits, as they will when the room calculates:
    // that is where a formula that refers to itself is refused.
    let workbook = Workbook {
        sheets: vec![SheetBuilder::new(sheet, SheetKind::Worksheet).finish()],
        ..Workbook::default()
    };
    let Ok(mut engine) = Formualizer::load(&workbook) else {
        return false;
    };
    // The engine refuses a formula that refers to its own cell only when it
    // replaces something that was there, and then fails for the whole
    // workbook. So the cells are first given a value, then a formula, and
    // then the formulas to check, as an edit over an existing cell does.
    let phases: [Box<dyn Fn(usize) -> Edit>; 3] = [
        Box::new(|i| Edit::Value {
            sheet: 0,
            at: formulas[i].0,
            value: aster_sheets::Value::Number(1.0),
        }),
        Box::new(|i| Edit::Formula {
            sheet: 0,
            at: formulas[i].0,
            formula: "1".to_owned(),
        }),
        Box::new(|i| Edit::Formula {
            sheet: 0,
            at: formulas[i].0,
            formula: formulas[i].1.to_owned(),
        }),
    ];
    phases.iter().all(|phase| {
        let edits: Vec<Edit> = which.iter().map(|&i| phase(i)).collect();
        engine.apply(&edits, &Cancel::new()).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(r: u32, c: u32) -> CellRef {
        CellRef::new(r, c)
    }

    fn column(texts: &[&'static str]) -> Vec<(CellRef, &'static str)> {
        texts
            .iter()
            .enumerate()
            .map(|(i, t)| (at(i as u32 + 5, 3), *t))
            .collect()
    }

    #[test]
    fn formulas_that_read_pass_and_the_first_that_does_not_is_found() {
        assert_eq!(first_unreadable("S", &[]), None);
        let fine = column(&["SUM(A1:A3)", "B1*2", "FOO(1)", "IF(A1,\"x\",2)"]);
        assert_eq!(first_unreadable("S", &fine), None);
        assert_eq!(
            first_unreadable("S", &column(&["1+1", "SUM(", "2", "3+"])),
            Some(1)
        );
        assert_eq!(
            first_unreadable("S", &column(&["1+1", "2", "3", "\"abc"])),
            Some(3)
        );
        assert_eq!(first_unreadable("S", &column(&[")"])), Some(0));
    }

    #[test]
    fn a_formula_that_refers_to_its_own_cell_is_refused() {
        assert_eq!(first_unreadable("S", &[(at(0, 0), "A1+1")]), Some(0));
        assert_eq!(
            first_unreadable("S", &[(at(0, 0), "1"), (at(1, 1), "S!B2*2")]),
            Some(1)
        );
        // A circle through two cells is something the engine copes with
        // (the cells show 0, as in Excel).
        assert_eq!(
            first_unreadable("S", &[(at(0, 0), "B1"), (at(0, 1), "A1")]),
            None
        );
        assert_eq!(
            first_unreadable("S", &[(at(0, 0), "B1"), (at(5, 5), "A1")]),
            None
        );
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
