//! Guides: the named numbers of a custom geometry (`a:avLst` and
//! `a:gdLst`), worked out from formulas such as `*/ w 1 2` or `sin wd2
//! 5400000`, in the order the file gives them.
//!
//! Angles are in 60000ths of a degree, as in the file. Every result is a
//! finite number of moderate size (division by zero, square roots of
//! negative numbers and absurd products give zero or are held), and a list
//! of guides is bounded ([`MAX_GUIDES`]), so a strange file cannot hang or
//! poison a drawing with NaN.

use std::collections::HashMap;

/// The most guides a shape keeps; the rest are left out.
pub const MAX_GUIDES: usize = 1_000;

/// The largest absolute value of a guide.
const LIMIT: f64 = 1e13;

/// A set of named guides for a shape of the given size.
#[derive(Clone, Debug)]
pub struct Guides {
    names: HashMap<String, f64>,
    defined: usize,
}

impl Guides {
    /// The built-in names (`w`, `h`, `hc`, `vc`, `wd2`, `ss`, `cd4` ...) for
    /// a shape `w` by `h`.
    pub fn new(w: f64, h: f64) -> Self {
        let (w, h) = (clamp(w).max(0.0), clamp(h).max(0.0));
        let mut names = HashMap::new();
        let mut put = |name: &str, value: f64| {
            names.insert(name.to_owned(), value);
        };
        put("l", 0.0);
        put("t", 0.0);
        put("r", w);
        put("b", h);
        put("w", w);
        put("h", h);
        put("hc", w / 2.0);
        put("vc", h / 2.0);
        for k in [2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 32.0] {
            put(&format!("wd{k}"), w / k);
            put(&format!("hd{k}"), h / k);
        }
        let (ss, ls) = (w.min(h), w.max(h));
        put("ss", ss);
        put("ls", ls);
        for k in [2.0, 4.0, 6.0, 8.0, 16.0, 32.0] {
            put(&format!("ssd{k}"), ss / k);
        }
        put("cd2", 10_800_000.0);
        put("cd4", 5_400_000.0);
        put("cd8", 2_700_000.0);
        put("3cd4", 16_200_000.0);
        put("3cd8", 8_100_000.0);
        put("5cd8", 13_500_000.0);
        put("7cd8", 18_900_000.0);
        Self { names, defined: 0 }
    }

    /// A number or the name of a guide; zero for a name that is not known.
    pub fn value(&self, token: &str) -> f64 {
        self.lookup(token).unwrap_or(0.0)
    }

    /// A number or the name of a guide; `None` for a name that is not
    /// known.
    pub fn lookup(&self, token: &str) -> Option<f64> {
        let token = token.trim();
        if let Ok(v) = token.parse::<f64>() {
            return Some(clamp(v));
        }
        self.names.get(token).copied()
    }

    /// Define the guide `name` by `formula`. The name may replace an
    /// earlier one (the shape's own adjust values replace the defaults).
    /// `false` when the list is full or the name is too long.
    pub fn define(&mut self, name: &str, formula: &str) -> bool {
        if name.is_empty() || name.len() > 64 || self.defined >= MAX_GUIDES {
            return false;
        }
        self.defined += 1;
        let value = self.evaluate(formula);
        self.names.insert(name.to_owned(), value);
        true
    }

    /// The value of a formula (`op arg arg arg`); zero for one that is not
    /// understood.
    pub fn evaluate(&self, formula: &str) -> f64 {
        let mut words = formula.split_whitespace();
        let Some(op) = words.next() else {
            return 0.0;
        };
        let mut args = [0.0_f64; 3];
        for slot in &mut args {
            match words.next() {
                Some(word) => *slot = self.value(word),
                None => break,
            }
        }
        let [x, y, z] = args;
        let degrees = |v: f64| (v / 60_000.0).to_radians();
        let divide = |a: f64, b: f64| if b == 0.0 { 0.0 } else { a / b };
        let result = match op {
            "val" => x,
            "*/" => divide(x * y, z),
            "+-" => x + y - z,
            "+/" => divide(x + y, z),
            "?:" => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            "abs" => x.abs(),
            "at2" => y.atan2(x).to_degrees() * 60_000.0,
            "cat2" => x * z.atan2(y).cos(),
            "cos" => x * degrees(y).cos(),
            "max" => x.max(y),
            "min" => x.min(y),
            "mod" => (x * x + y * y + z * z).sqrt(),
            "pin" => y.max(x).min(z.max(x)),
            "sat2" => x * z.atan2(y).sin(),
            "sin" => x * degrees(y).sin(),
            "sqrt" => x.max(0.0).sqrt(),
            "tan" => x * degrees(y).tan(),
            _ => 0.0,
        };
        clamp(result)
    }
}

/// A finite number of moderate size.
fn clamp(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-LIMIT, LIMIT)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_names_and_formulas() {
        let mut g = Guides::new(1000.0, 400.0);
        assert_eq!(g.value("hc"), 500.0);
        assert_eq!(g.value("ss"), 400.0);
        assert_eq!(g.value("3cd4"), 16_200_000.0);
        assert!(g.define("x1", "*/ w 1 4"));
        assert_eq!(g.value("x1"), 250.0);
        g.define("x2", "+- x1 hd2 100");
        assert_eq!(g.value("x2"), 350.0);
        g.define("y", "pin 10 5 20");
        assert_eq!(g.value("y"), 10.0);
        g.define("m", "?: -1 3 7");
        assert_eq!(g.value("m"), 7.0);
        g.define("s", "sin 100 5400000");
        assert!((g.value("s") - 100.0).abs() < 1e-9);
        g.define("c", "cos 100 cd2");
        assert!((g.value("c") + 100.0).abs() < 1e-9);
        g.define("a", "at2 0 1");
        assert!((g.value("a") - 5_400_000.0).abs() < 1e-6);
        g.define("q", "sqrt 81");
        assert_eq!(g.value("q"), 9.0);
        g.define("d", "mod 3 4 0");
        assert_eq!(g.value("d"), 5.0);
    }

    #[test]
    fn strange_input_stays_finite() {
        let mut g = Guides::new(f64::NAN, 1e300);
        for formula in [
            "*/ 1e300 1e300 1e-300",
            "*/ 1 1 0",
            "sqrt -4",
            "tan 1 5400000",
            "at2 0 0",
            "nonsense 1 2 3",
            "",
            "+/ 1",
            "val nan",
            "val inf",
        ] {
            let v = g.evaluate(formula);
            assert!(v.is_finite() && v.abs() <= LIMIT, "{formula}: {v}");
        }
        for i in 0..(MAX_GUIDES + 10) {
            g.define(&format!("g{i}"), "val 1");
        }
        assert!(!g.define("one-too-many", "val 1"));
        assert!(!g.define("", "val 1"));
        assert_eq!(g.value("unknown"), 0.0);
        assert!(g.lookup("unknown").is_none());
    }
}
