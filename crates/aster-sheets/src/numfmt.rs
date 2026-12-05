//! Number formats as the Format Cells dialog and the number buttons see
//! them: a [`Spec`] (a category and its options) that [`build`] makes a
//! format code of and [`analyze`] finds again in a code, as Excel does, and
//! the steps of the "increase decimals" and "decrease decimals" buttons.
//!
//! A code that is none of the dialog's own forms is [`Category::Custom`]
//! and keeps its text. Recognising works by making the codes a spec would
//! build and comparing them with the code, ignoring what does not change
//! the look (`_)` spaces, quotes, backslashes, spacing), so the codes
//! other programs write for the same look are found too.

use crate::format::{Format, date_serial};

/// The language of the interface, as far as number formats care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    ZhHans,
    ZhHant,
    Ja,
    Ko,
    En,
    Fr,
    De,
    Es,
}

impl Lang {
    /// From the interface language tag (`zh-Hans`, `ja`, `en` ...).
    pub fn of(tag: &str) -> Self {
        match tag {
            "zh-Hans" => Self::ZhHans,
            "zh-Hant" => Self::ZhHant,
            "ja" => Self::Ja,
            "ko" => Self::Ko,
            "fr" => Self::Fr,
            "de" => Self::De,
            "es" => Self::Es,
            _ => Self::En,
        }
    }

    pub const ALL: [Lang; 8] = [
        Self::ZhHans,
        Self::ZhHant,
        Self::Ja,
        Self::Ko,
        Self::En,
        Self::Fr,
        Self::De,
        Self::Es,
    ];
}

/// The categories of the dialog, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    General,
    Number,
    Currency,
    Accounting,
    Date,
    Time,
    Percent,
    Fraction,
    Scientific,
    Text,
    Custom,
}

impl Category {
    pub const ALL: [Category; 11] = [
        Self::General,
        Self::Number,
        Self::Currency,
        Self::Accounting,
        Self::Date,
        Self::Time,
        Self::Percent,
        Self::Fraction,
        Self::Scientific,
        Self::Text,
        Self::Custom,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }

    /// Whether the category has decimal places to choose.
    pub fn has_decimals(self) -> bool {
        matches!(
            self,
            Self::Number | Self::Currency | Self::Accounting | Self::Percent | Self::Scientific
        )
    }

    pub fn has_thousands(self) -> bool {
        self == Self::Number
    }

    pub fn has_symbols(self) -> bool {
        matches!(self, Self::Currency | Self::Accounting)
    }

    /// How many styles of negative numbers it offers.
    pub fn negative_styles(self) -> usize {
        match self {
            Self::Number | Self::Currency => 4,
            _ => 0,
        }
    }

    pub fn has_types(self) -> bool {
        matches!(self, Self::Date | Self::Time | Self::Fraction)
    }
}

/// The most decimal places a format takes in the dialog.
pub const MAX_DECIMALS: u8 = 30;

/// What the dialog's controls say about a format.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub category: Category,
    pub decimals: u8,
    pub thousands: bool,
    /// Which of the negative number styles.
    pub negative: usize,
    /// The symbol, as an index into [`symbols`]; 0 is "none".
    pub symbol: usize,
    /// The type of a date, time or fraction, as an index into [`types`].
    pub kind: usize,
    /// The code itself: what [`Category::Custom`] holds, and the type a
    /// date or time has that its list does not.
    pub code: String,
}

impl Spec {
    pub fn new(category: Category) -> Self {
        let decimals = match category {
            Category::Number | Category::Currency | Category::Accounting => 2,
            Category::Percent | Category::Scientific => 2,
            _ => 0,
        };
        Self {
            category,
            decimals,
            thousands: false,
            negative: 0,
            symbol: usize::from(category.has_symbols()),
            kind: 0,
            code: String::new(),
        }
    }
}

// --- Currency symbols ----------------------------------------------------------

/// A currency symbol the dialog offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// What the list shows.
    pub label: &'static str,
    /// What the cell shows.
    pub text: &'static str,
    /// The locale code Excel writes after the symbol (`[$¥-804]`).
    pub lcid: &'static str,
}

const fn sym(label: &'static str, text: &'static str, lcid: &'static str) -> Symbol {
    Symbol { label, text, lcid }
}

const CNY: Symbol = sym("¥ CNY", "¥", "804");
const JPY: Symbol = sym("¥ JPY", "¥", "411");
const USD: Symbol = sym("$ USD", "$", "409");
const EUR: Symbol = sym("€ EUR", "€", "407");
const GBP: Symbol = sym("£ GBP", "£", "809");
const KRW: Symbol = sym("₩ KRW", "₩", "412");
const TWD: Symbol = sym("NT$ TWD", "NT$", "404");
const HKD: Symbol = sym("HK$ HKD", "HK$", "C04");
const INR: Symbol = sym("₹ INR", "₹", "4009");
const CHF: Symbol = sym("CHF", "CHF", "807");
const RUB: Symbol = sym("₽ RUB", "₽", "419");

/// The symbols of the list, "none" first, then the one of the interface
/// language, then the others.
pub fn symbols(lang: Lang) -> Vec<Symbol> {
    let own = match lang {
        Lang::ZhHans => CNY,
        Lang::ZhHant => TWD,
        Lang::Ja => JPY,
        Lang::Ko => KRW,
        Lang::En => USD,
        Lang::Fr | Lang::De | Lang::Es => EUR,
    };
    let mut list = vec![sym("", "", "")];
    list.push(own);
    for other in [CNY, JPY, USD, EUR, GBP, KRW, TWD, HKD, INR, CHF, RUB] {
        if !list.contains(&other) {
            list.push(other);
        }
    }
    list
}

/// Whether the language writes the euro after the number.
fn symbol_after(lang: Lang, symbol: &Symbol) -> bool {
    matches!(lang, Lang::Fr | Lang::De | Lang::Es) && symbol.text == "€"
}

/// The symbol as a code writes it: the language's own quoted, the others
/// with their locale.
fn symbol_code(lang: Lang, symbol: &Symbol) -> String {
    if symbols(lang).get(1) == Some(symbol) {
        format!("\"{}\"", symbol.text)
    } else {
        format!("[${}-{}]", symbol.text, symbol.lcid)
    }
}

// --- Types of dates, times and fractions ------------------------------------------

/// The serial number the type lists show their samples for: 14 March 2012
/// 13:30:55, Excel's own sample.
pub fn sample_serial() -> f64 {
    date_serial(2012, 3, 14, false).unwrap_or(40982.0)
        + (13.0 * 3600.0 + 30.0 * 60.0 + 55.0) / 86400.0
}

/// The codes of the types a category lists in a language, the system's own
/// form first. Empty for categories without types.
pub fn types(category: Category, lang: Lang) -> Vec<&'static str> {
    match category {
        Category::Date => date_types(lang).to_vec(),
        Category::Time => time_types(lang).to_vec(),
        Category::Fraction => FRACTIONS.to_vec(),
        _ => Vec::new(),
    }
}

/// The types of a date format, in the order Excel lists them for the
/// language: the short date the system uses, then the long ones, then the
/// forms without a year, with two-digit years and with month names.
pub fn date_types(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::ZhHans => &[
            "yyyy/m/d",
            "yyyy\"年\"m\"月\"d\"日\"",
            "yyyy\"年\"m\"月\"",
            "m\"月\"d\"日\"",
            "yyyy-m-d",
            "yyyy-mm-dd",
            "yy-m-d",
            "m/d",
            "m/d/yy",
            "mm/dd/yy",
            "yyyy\"年\"m\"月\"d\"日\" aaaa",
            "aaaa",
            "aaa",
            "yyyy/m/d h:mm",
        ],
        Lang::ZhHant => &[
            "yyyy/m/d",
            "yyyy\"年\"m\"月\"d\"日\"",
            "yyyy\"年\"m\"月\"",
            "m\"月\"d\"日\"",
            "yyyy-m-d",
            "yyyy-mm-dd",
            "yy/m/d",
            "m/d",
            "m/d/yy",
            "mm/dd/yy",
            "[$-404]yyyy\"年\"m\"月\"d\"日\" aaaa",
            "[$-404]aaaa",
            "[$-404]aaa",
            "yyyy/m/d h:mm",
        ],
        Lang::Ja => &[
            "yyyy/m/d",
            "yyyy\"年\"m\"月\"d\"日\"",
            "yyyy\"年\"m\"月\"",
            "m\"月\"d\"日\"",
            "yyyy-mm-dd",
            "yyyy/mm/dd",
            "yy/m/d",
            "m/d",
            "[$-411]yyyy\"年\"m\"月\"d\"日\" aaaa",
            "[$-411]aaaa",
            "[$-411]aaa",
            "yyyy/m/d h:mm",
        ],
        Lang::Ko => &[
            "yyyy-mm-dd",
            "yyyy\"년\" m\"월\" d\"일\"",
            "yyyy\"년\" m\"월\"",
            "m\"월\" d\"일\"",
            "yy-mm-dd",
            "yyyy/m/d",
            "yy/m/d",
            "m/d",
            "[$-412]yyyy\"년\" m\"월\" d\"일\" aaaa",
            "[$-412]aaaa",
            "[$-412]aaa",
            "yyyy-mm-dd h:mm",
        ],
        Lang::En => &[
            "m/d/yyyy",
            "dddd, mmmm d, yyyy",
            "mmmm d, yyyy",
            "m/d",
            "m/d/yy",
            "mm/dd/yy",
            "d-mmm",
            "d-mmm-yy",
            "dd-mmm-yy",
            "mmm-yy",
            "mmmm-yy",
            "mmmmm",
            "mmmmm-yy",
            "yyyy-mm-dd",
            "m/d/yyyy h:mm",
        ],
        Lang::Fr => &[
            "dd/mm/yyyy",
            "[$-40C]dddd d mmmm yyyy",
            "[$-40C]d mmmm yyyy",
            "dd/mm/yy",
            "d/m/yyyy",
            "[$-40C]d-mmm",
            "[$-40C]d-mmm-yy",
            "[$-40C]mmm-yy",
            "[$-40C]mmmm yyyy",
            "yyyy-mm-dd",
            "dd/mm/yyyy hh:mm",
        ],
        Lang::De => &[
            "dd.mm.yyyy",
            "[$-407]dddd, d. mmmm yyyy",
            "[$-407]d. mmmm yyyy",
            "dd.mm.yy",
            "d.m.yyyy",
            "d.m.",
            "[$-407]d. mmm yy",
            "[$-407]mmm yy",
            "[$-407]mmmm yyyy",
            "yyyy-mm-dd",
            "dd.mm.yyyy hh:mm",
        ],
        Lang::Es => &[
            "d/m/yyyy",
            "[$-C0A]dddd, d\" de \"mmmm\" de \"yyyy",
            "[$-C0A]d\" de \"mmmm\" de \"yyyy",
            "d/m/yy",
            "dd/mm/yyyy",
            "[$-C0A]d-mmm",
            "[$-C0A]d-mmm-yy",
            "[$-C0A]mmm-yy",
            "[$-C0A]mmmm\" de \"yyyy",
            "yyyy-mm-dd",
            "d/m/yyyy h:mm",
        ],
    }
}

/// The types of a time format.
pub fn time_types(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::ZhHans => &[
            "h:mm:ss",
            "h:mm",
            "h:mm AM/PM",
            "h:mm:ss AM/PM",
            "hh:mm",
            "hh:mm:ss",
            "h\"时\"mm\"分\"",
            "h\"时\"mm\"分\"ss\"秒\"",
            "mm:ss",
            "mm:ss.0",
            "[h]:mm:ss",
        ],
        Lang::ZhHant => &[
            "h:mm:ss",
            "h:mm",
            "h:mm AM/PM",
            "h:mm:ss AM/PM",
            "hh:mm",
            "hh:mm:ss",
            "h\"時\"mm\"分\"",
            "h\"時\"mm\"分\"ss\"秒\"",
            "mm:ss",
            "mm:ss.0",
            "[h]:mm:ss",
        ],
        Lang::Ja => &[
            "h:mm",
            "h:mm:ss",
            "h:mm AM/PM",
            "h:mm:ss AM/PM",
            "hh:mm",
            "hh:mm:ss",
            "h\"時\"mm\"分\"",
            "h\"時\"mm\"分\"ss\"秒\"",
            "mm:ss",
            "mm:ss.0",
            "[h]:mm:ss",
        ],
        Lang::Ko => &[
            "h:mm:ss",
            "h:mm",
            "h:mm AM/PM",
            "h:mm:ss AM/PM",
            "hh:mm",
            "hh:mm:ss",
            "h\"시\" mm\"분\"",
            "h\"시\" mm\"분\" ss\"초\"",
            "mm:ss",
            "mm:ss.0",
            "[h]:mm:ss",
        ],
        Lang::En => &[
            "h:mm:ss AM/PM",
            "h:mm AM/PM",
            "h:mm:ss",
            "h:mm",
            "hh:mm",
            "hh:mm:ss",
            "mm:ss",
            "mm:ss.0",
            "[h]:mm:ss",
        ],
        Lang::Fr | Lang::De | Lang::Es => &[
            "hh:mm:ss",
            "hh:mm",
            "h:mm:ss",
            "h:mm",
            "h:mm:ss AM/PM",
            "h:mm AM/PM",
            "mm:ss",
            "mm:ss.0",
            "[h]:mm:ss",
        ],
    }
}

const FRACTIONS: [&str; 9] = [
    "# ?/?",
    "# ??/??",
    "# ???/???",
    "# ?/2",
    "# ?/4",
    "# ?/8",
    "# ??/16",
    "# ?/10",
    "# ??/100",
];

/// The sample each type of a list shows: a date or time for date and time
/// types, 3.1416 for fractions.
pub fn type_samples(category: Category, codes: &[String]) -> Vec<String> {
    let value = if category == Category::Fraction {
        std::f64::consts::PI
    } else {
        sample_serial()
    };
    codes
        .iter()
        .map(|code| Format::parse(code).number(value, false))
        .collect()
}

/// The list a dialog shows for a spec's category: the language's types,
/// and the code of the spec at the end when it is none of them.
pub fn type_list(spec: &Spec, lang: Lang) -> Vec<String> {
    let mut list: Vec<String> = types(spec.category, lang)
        .into_iter()
        .map(str::to_owned)
        .collect();
    if spec.category.has_types()
        && !spec.code.is_empty()
        && !list.iter().any(|c| same_code(c, &spec.code))
    {
        list.push(spec.code.clone());
    }
    list
}

// --- Building ------------------------------------------------------------------

/// `0`, `0.00`, `#,##0.00`.
fn digits(decimals: u8, thousands: bool) -> String {
    let mut out = String::from(if thousands { "#,##0" } else { "0" });
    if decimals > 0 {
        out.push('.');
        out.push_str(&"0".repeat(usize::from(decimals.min(MAX_DECIMALS))));
    }
    out
}

/// The code of a spec.
pub fn build(spec: &Spec, lang: Lang) -> String {
    let decimals = spec.decimals.min(MAX_DECIMALS);
    match spec.category {
        Category::General => "General".to_owned(),
        Category::Text => "@".to_owned(),
        Category::Custom => spec.code.clone(),
        Category::Percent => format!("{}%", digits(decimals, false)),
        Category::Scientific => format!("{}E+00", digits(decimals, false)),
        Category::Number => {
            let n = digits(decimals, spec.thousands);
            match spec.negative {
                1 => format!("{n};[Red]{n}"),
                2 => format!("{n}_);({n})"),
                3 => format!("{n}_);[Red]({n})"),
                _ => n,
            }
        }
        Category::Currency => {
            let list = symbols(lang);
            let symbol = list.get(spec.symbol).copied().unwrap_or(list[0]);
            let n = digits(decimals, true);
            // The symbol goes on one side of every section.
            let with = |n: &str| -> String {
                if symbol.text.is_empty() {
                    n.to_owned()
                } else if symbol_after(lang, &symbol) {
                    format!("{n}\\ {}", symbol_code(lang, &symbol))
                } else {
                    format!("{}{n}", symbol_code(lang, &symbol))
                }
            };
            let plain = with(&n);
            match spec.negative {
                1 => format!("{plain};[Red]{plain}"),
                2 => format!("{plain}_);({plain})"),
                3 => format!("{plain}_);[Red]({plain})"),
                _ => plain,
            }
        }
        Category::Accounting => {
            let list = symbols(lang);
            let symbol = list.get(spec.symbol).copied().unwrap_or(list[0]);
            let n = digits(decimals, true);
            let zero = if decimals == 0 {
                "\"-\"".to_owned()
            } else {
                format!("\"-\"{}", "?".repeat(usize::from(decimals)))
            };
            let after = symbol_after(lang, &symbol);
            let code = (!symbol.text.is_empty()).then(|| symbol_code(lang, &symbol));
            let part = |body: &str| -> String {
                match (&code, after) {
                    (Some(code), false) => format!("_({code}* {body}_)"),
                    (Some(code), true) => format!("_(* {body}_){code}"),
                    (None, _) => format!("_(* {body}_)"),
                }
            };
            format!(
                "{};{};{};_(@_)",
                part(&n),
                part(&format!("\\({n}\\)")),
                part(&zero),
            )
        }
        Category::Date | Category::Time | Category::Fraction => {
            let list = type_list(spec, lang);
            list.get(spec.kind)
                .cloned()
                .unwrap_or_else(|| spec.code.clone())
        }
    }
}

// --- Recognising ----------------------------------------------------------------

/// Split at `;` outside quotes, brackets and after backslashes.
fn sections(code: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = code.chars();
    let mut in_quote = false;
    let mut in_bracket = false;
    while let Some(c) = chars.next() {
        match c {
            '"' if !in_bracket => in_quote = !in_quote,
            '[' if !in_quote => in_bracket = true,
            ']' if !in_quote => in_bracket = false,
            '\\' => {
                if let Some(last) = out.last_mut() {
                    last.push(c);
                    if let Some(next) = chars.next() {
                        last.push(next);
                    }
                }
                continue;
            }
            ';' if !in_quote && !in_bracket => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out
}

/// A code with what does not change the look taken out: `_x` spacing, the
/// `*` fill, quotes and backslashes, locale tags (`[$€-407]` is `€`),
/// spaces, case; so that `"¥"#,##0.00_)` and `[$¥-804]#,##0.00` compare
/// equal when they look alike.
pub fn normalize(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '_' | '*' => i += 2,
            '\\' => {
                if let Some(next) = chars.get(i + 1).filter(|c| !c.is_whitespace()) {
                    out.extend(next.to_lowercase());
                }
                i += 2;
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    out.extend(chars[i].to_lowercase());
                    i += 1;
                }
                i += 1;
            }
            '[' => {
                let end = chars[i..]
                    .iter()
                    .position(|&c| c == ']')
                    .map_or(chars.len(), |at| i + at);
                let inner: String = chars[i + 1..end.min(chars.len())].iter().collect();
                if let Some(rest) = inner.strip_prefix('$') {
                    // `[$€-407]`: the symbol.
                    out.push_str(&rest.split('-').next().unwrap_or("").to_lowercase());
                } else {
                    let lower = inner.to_lowercase();
                    // `[h]` and its kind are time; the rest are colours.
                    out.push('[');
                    out.push_str(&lower);
                    out.push(']');
                }
                i = end + 1;
            }
            ' ' | '\u{a0}' => i += 1,
            _ => {
                out.extend(c.to_lowercase());
                i += 1;
            }
        }
    }
    out
}

/// Whether two codes look the same.
pub fn same_code(a: &str, b: &str) -> bool {
    a == b || normalize(a) == normalize(b)
}

/// The category and options of a code, as the dialog shows them.
pub fn analyze(code: &str, lang: Lang) -> Spec {
    let trimmed = code.trim();
    let custom = || Spec {
        code: code.to_owned(),
        ..Spec::new(Category::Custom)
    };
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("general") {
        return Spec::new(Category::General);
    }
    if trimmed == "@" {
        return Spec::new(Category::Text);
    }
    let found = |category: Category, kind: usize| Spec {
        kind,
        code: code.to_owned(),
        ..Spec::new(category)
    };
    // The lists of dates, times and fractions, any language's.
    let find = |category: Category| -> Option<usize> {
        types(category, lang)
            .iter()
            .position(|c| same_code(c, code))
    };
    if let Some(kind) = find(Category::Date) {
        return found(Category::Date, kind);
    }
    if let Some(kind) = find(Category::Time) {
        return found(Category::Time, kind);
    }
    if let Some(kind) = find(Category::Fraction) {
        return found(Category::Fraction, kind);
    }
    let format = Format::parse(code);
    if format.is_date() {
        // A date or time of another language's list, or one of the
        // built-in ones: still a date or time, with its code kept.
        let place = |category: Category| {
            Lang::ALL
                .iter()
                .any(|l| types(category, *l).iter().any(|c| same_code(c, code)))
        };
        let category = if place(Category::Time) && !place(Category::Date) {
            Category::Time
        } else if place(Category::Date) {
            Category::Date
        } else {
            return custom();
        };
        let list = types(category, lang);
        let kind = list.len();
        return Spec {
            kind,
            code: code.to_owned(),
            ..Spec::new(category)
        };
    }
    let parts = sections(code);
    let normal: Vec<String> = parts.iter().map(|p| normalize(p)).collect();
    let first = &normal[0];
    // Percent and scientific are one section of plain digits.
    if parts.len() == 1 {
        if let Some(decimals) = plain_digits(first.strip_suffix('%').unwrap_or("?")) {
            return Spec {
                decimals,
                ..Spec::new(Category::Percent)
            };
        }
        if let Some(decimals) = first.strip_suffix("e+00").and_then(plain_digits) {
            return Spec {
                decimals,
                ..Spec::new(Category::Scientific)
            };
        }
    }
    // Accounting has its own sections and the fill.
    if code.contains('*') && parts.len() == 4 {
        if let Some(spec) = recognise_accounting(code, &normal, lang) {
            return spec;
        }
        return custom();
    }
    // Number and currency: the first section holds the digits and maybe a
    // symbol; the others are one of the dialog's styles of negatives.
    recognise_number(&normal, lang, code).unwrap_or_else(custom)
}

/// `0`, `0.0`, `0.00` and so on: the number of decimals.
fn plain_digits(text: &str) -> Option<u8> {
    let rest = text.strip_prefix('0')?;
    if rest.is_empty() {
        return Some(0);
    }
    let zeros = rest.strip_prefix('.')?;
    (!zeros.is_empty()
        && zeros.len() <= usize::from(MAX_DECIMALS)
        && zeros.bytes().all(|b| b == b'0'))
    .then_some(zeros.len() as u8)
}

/// `0.00` or `#,##0.00`: decimals and whether there are thousands.
fn number_digits(text: &str) -> Option<(u8, bool)> {
    match text.strip_prefix("#,##0") {
        Some(rest) => plain_digits(&format!("0{rest}")).map(|d| (d, true)),
        None => plain_digits(text).map(|d| (d, false)),
    }
}

fn recognise_number(normal: &[String], lang: Lang, code: &str) -> Option<Spec> {
    let first = &normal[0];
    let list = symbols(lang);
    // The specs whose digits and symbol the first section may be.
    let mut candidates: Vec<Spec> = Vec::new();
    if let Some((decimals, thousands)) = number_digits(first) {
        for negative in 0..4 {
            candidates.push(Spec {
                decimals,
                thousands,
                negative,
                ..Spec::new(Category::Number)
            });
        }
    }
    for (index, symbol) in list.iter().enumerate().skip(1) {
        let text = symbol.text.to_lowercase();
        for body in [first.strip_prefix(&text), first.strip_suffix(&text)]
            .into_iter()
            .flatten()
        {
            if let Some((decimals, true)) = number_digits(body) {
                for negative in 0..4 {
                    candidates.push(Spec {
                        decimals,
                        thousands: true,
                        negative,
                        symbol: index,
                        ..Spec::new(Category::Currency)
                    });
                }
            }
        }
    }
    // The code as the dialog writes it first (it tells `[$¥-804]` from
    // `[$¥-411]`), then any that looks the same.
    candidates
        .iter()
        .find(|spec| build(spec, lang) == code)
        .or_else(|| {
            candidates
                .iter()
                .find(|spec| same_code(&build(spec, lang), code))
        })
        .cloned()
}

fn recognise_accounting(code: &str, _normal: &[String], lang: Lang) -> Option<Spec> {
    let list = symbols(lang);
    let candidates: Vec<Spec> = (0..=MAX_DECIMALS)
        .flat_map(|decimals| {
            (0..list.len()).map(move |symbol| Spec {
                decimals,
                symbol,
                ..Spec::new(Category::Accounting)
            })
        })
        .collect();
    candidates
        .iter()
        .find(|spec| build(spec, lang) == code)
        .or_else(|| {
            candidates
                .iter()
                .find(|spec| same_code(&build(spec, lang), code))
        })
        .cloned()
}

/// The id Excel gives a code that is built in to it (its file then needs
/// no entry in `numFmts`), if it is one. The date and time formats that
/// follow the system's settings (ids 14, 22 and the East Asian ones) are not
/// listed: their look would change from one computer to another.
pub fn builtin_id(code: &str) -> Option<u32> {
    const IDS: [u32; 28] = [
        0, 1, 2, 3, 4, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 37, 38, 39, 40, 41, 43, 45,
        46, 47, 48, 49,
    ];
    IDS.iter()
        .copied()
        .find(|id| Format::builtin(*id).code() == code)
}

// --- The number buttons ------------------------------------------------------------

/// The code of Excel's accounting button for a language: the currency of
/// the language, two decimals.
pub fn accounting(lang: Lang) -> String {
    build(&Spec::new(Category::Accounting), lang)
}

/// The code of the comma style button: thousands, two decimals, negative
/// numbers in parentheses, aligned like accounting without a symbol. It is
/// Excel's built-in format 43.
pub fn comma_style() -> (u32, &'static str) {
    (43, "_(* #,##0.00_);_(* \\(#,##0.00\\);_(* \"-\"??_);_(@_)")
}

/// The code the increase or decrease decimals button gives a code. `shown`
/// is what a number looks like in General (the button counts its digits);
/// ignored for other codes. `None` when the button does nothing: dates,
/// text, fractions, no decimals left to take away, 30 decimals already.
pub fn change_decimals(code: &str, more: bool, shown: Option<&str>) -> Option<String> {
    let trimmed = code.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("general") {
        let shown = shown?;
        let body = shown.strip_prefix('-').unwrap_or(shown);
        if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        let places = body.split_once('.').map_or(0, |(_, f)| f.len());
        let places = if more {
            places + 1
        } else {
            places.checked_sub(1)?
        };
        if places > usize::from(MAX_DECIMALS) {
            return None;
        }
        return Some(format!(
            "0{}{}",
            if places > 0 { "." } else { "" },
            "0".repeat(places)
        ));
    }
    let format = Format::parse(code);
    if format.is_date() || format.has_fraction() || trimmed == "@" {
        return None;
    }
    let mut changed = false;
    let mut parts = Vec::new();
    for section in raw_sections(code) {
        match step_section(&section, more) {
            Step::Changed(new) => {
                changed = true;
                parts.push(new);
            }
            Step::Same => parts.push(section),
            Step::Refuse => return None,
        }
    }
    changed.then(|| parts.join(";"))
}

enum Step {
    Changed(String),
    Same,
    Refuse,
}

/// The sections of a code, as written.
fn raw_sections(code: &str) -> Vec<String> {
    sections(code)
}

/// Add or take away one decimal place in the first run of digit
/// placeholders of a section.
fn step_section(section: &str, more: bool) -> Step {
    let chars: Vec<char> = section.chars().collect();
    // Find the first run of `0 # ? , .` outside quotes, brackets and
    // escapes.
    let mut i = 0;
    let mut run: Option<(usize, usize)> = None;
    while i < chars.len() {
        match chars[i] {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += 1;
                }
                i += 1;
            }
            '\\' | '_' | '*' => i += 2,
            '[' => {
                while i < chars.len() && chars[i] != ']' {
                    i += 1;
                }
                i += 1;
            }
            '0' | '#' | '?' | '.' => {
                let start = i;
                while i < chars.len() && matches!(chars[i], '0' | '#' | '?' | ',' | '.') {
                    i += 1;
                }
                run = Some((start, i));
                break;
            }
            _ => i += 1,
        }
    }
    let Some((start, end)) = run else {
        return Step::Same;
    };
    // A fraction (`# ?/?`) has no decimals to change.
    if chars.get(end) == Some(&'/') {
        return Step::Refuse;
    }
    let body: Vec<char> = chars[start..end].to_vec();
    // Only runs with a `0` or `#` are numbers of their own (the `??` of
    // an accounting zero is not).
    if !body.iter().any(|c| matches!(c, '0' | '#')) {
        return Step::Same;
    }
    let point = body.iter().position(|c| *c == '.');
    let digit = |c: &char| matches!(c, '0' | '#' | '?');
    let new_body: Vec<char> = match (point, more) {
        (Some(point), true) => {
            let mut end_of_fraction = point + 1;
            while end_of_fraction < body.len() && digit(&body[end_of_fraction]) {
                end_of_fraction += 1;
            }
            if end_of_fraction - point > usize::from(MAX_DECIMALS) {
                return Step::Refuse;
            }
            let mut out = body.clone();
            out.insert(end_of_fraction, '0');
            out
        }
        (None, true) => {
            // After the last placeholder; commas that follow scale.
            let last = body.iter().rposition(digit).unwrap_or(body.len() - 1);
            let mut out = body.clone();
            out.insert(last + 1, '0');
            out.insert(last + 1, '.');
            out
        }
        (Some(point), false) => {
            let mut end_of_fraction = point + 1;
            while end_of_fraction < body.len() && digit(&body[end_of_fraction]) {
                end_of_fraction += 1;
            }
            if end_of_fraction == point + 1 {
                return Step::Same;
            }
            let mut out = body.clone();
            out.remove(end_of_fraction - 1);
            if end_of_fraction - 1 == point + 1 {
                out.remove(point);
            }
            out
        }
        (None, false) => return Step::Same,
    };
    let mut out: String = chars[..start].iter().collect();
    out.extend(new_body);
    out.extend(chars[end..].iter());
    Step::Changed(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(category: Category) -> Spec {
        Spec::new(category)
    }

    #[test]
    fn every_category_comes_back_from_its_code_in_every_language() {
        for lang in Lang::ALL {
            // Plain categories.
            for category in [
                Category::General,
                Category::Text,
                Category::Percent,
                Category::Scientific,
            ] {
                for decimals in [0u8, 2, 5, 30] {
                    let mut made = spec(category);
                    made.decimals = if category.has_decimals() { decimals } else { 0 };
                    let code = build(&made, lang);
                    assert_eq!(analyze(&code, lang), made, "{lang:?} {code}");
                }
            }
            // Number: every decimals, thousands and negative style.
            for decimals in [0u8, 1, 2, 7, 30] {
                for thousands in [false, true] {
                    for negative in 0..4 {
                        let made = Spec {
                            decimals,
                            thousands,
                            negative,
                            ..spec(Category::Number)
                        };
                        let code = build(&made, lang);
                        assert_eq!(analyze(&code, lang), made, "{lang:?} {code}");
                    }
                }
            }
            // Currency and accounting: every symbol of the language's list.
            for symbol in 0..symbols(lang).len() {
                for decimals in [0u8, 2, 4] {
                    for negative in 0..4 {
                        let made = Spec {
                            decimals,
                            symbol,
                            negative,
                            thousands: true,
                            ..spec(Category::Currency)
                        };
                        let code = build(&made, lang);
                        let back = analyze(&code, lang);
                        // Without a symbol it is a number with thousands.
                        if symbol == 0 {
                            assert_eq!(back.category, Category::Number, "{lang:?} {code}");
                            continue;
                        }
                        assert_eq!(back, made, "{lang:?} {code}");
                    }
                    let made = Spec {
                        decimals,
                        symbol,
                        ..spec(Category::Accounting)
                    };
                    let code = build(&made, lang);
                    assert_eq!(analyze(&code, lang), made, "{lang:?} {code}");
                }
            }
            // Types of dates, times and fractions.
            for category in [Category::Date, Category::Time, Category::Fraction] {
                let list = types(category, lang);
                for (kind, code) in list.iter().enumerate() {
                    let made = Spec {
                        kind,
                        code: (*code).to_owned(),
                        ..spec(category)
                    };
                    assert_eq!(build(&made, lang), *code);
                    let back = analyze(code, lang);
                    assert_eq!(back.category, category, "{lang:?} {code}");
                    assert_eq!(back.kind, kind, "{lang:?} {code}");
                }
            }
        }
    }

    #[test]
    fn the_lists_have_no_duplicates_and_render() {
        for lang in Lang::ALL {
            for category in [Category::Date, Category::Time, Category::Fraction] {
                let list = types(category, lang);
                for (i, a) in list.iter().enumerate() {
                    for b in &list[i + 1..] {
                        assert!(!same_code(a, b), "{lang:?} {a} {b}");
                    }
                    let codes: Vec<String> = list.iter().map(|c| (*c).to_owned()).collect();
                    for shown in type_samples(category, &codes) {
                        assert!(
                            !shown.is_empty() && !shown.contains('#'),
                            "{lang:?} {shown}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn date_lists_show_the_forms_of_each_language() {
        let sample = |lang: Lang, kind: usize| {
            Format::parse(date_types(lang)[kind]).number(sample_serial(), false)
        };
        assert_eq!(sample(Lang::ZhHans, 0), "2012/3/14");
        assert_eq!(sample(Lang::ZhHans, 1), "2012年3月14日");
        assert_eq!(sample(Lang::ZhHans, 3), "3月14日");
        assert_eq!(sample(Lang::ZhHans, 10), "2012年3月14日 星期三");
        assert_eq!(sample(Lang::ZhHans, 12), "周三");
        assert_eq!(sample(Lang::ZhHant, 1), "2012年3月14日");
        assert_eq!(sample(Lang::Ja, 1), "2012年3月14日");
        assert_eq!(sample(Lang::Ja, 8), "2012年3月14日 水曜日");
        assert_eq!(sample(Lang::Ko, 0), "2012-03-14");
        assert_eq!(sample(Lang::Ko, 1), "2012년 3월 14일");
        assert_eq!(sample(Lang::En, 0), "3/14/2012");
        assert_eq!(sample(Lang::En, 1), "Wednesday, March 14, 2012");
        assert_eq!(sample(Lang::Fr, 0), "14/03/2012");
        assert_eq!(sample(Lang::Fr, 1), "mercredi 14 mars 2012");
        assert_eq!(sample(Lang::De, 0), "14.03.2012");
        assert_eq!(sample(Lang::De, 1), "Mittwoch, 14. März 2012");
        assert_eq!(sample(Lang::Es, 1), "miércoles, 14 de marzo de 2012");
    }

    #[test]
    fn excels_own_codes_are_recognised() {
        let l = Lang::ZhHans;
        // Number.
        assert_eq!(analyze("0.00", l).category, Category::Number);
        let n = analyze("#,##0.00_);[Red](#,##0.00)", l);
        assert_eq!(
            (n.category, n.decimals, n.thousands, n.negative),
            (Category::Number, 2, true, 3)
        );
        let n = analyze("0.00;[Red]0.00", l);
        assert_eq!((n.category, n.negative), (Category::Number, 1));
        // Currency written the way Excel does.
        let c = analyze("\"¥\"#,##0.00", l);
        assert_eq!(
            (c.category, c.decimals, c.symbol),
            (Category::Currency, 2, 1)
        );
        let c = analyze("[$¥-804]#,##0.00_);[Red]([$¥-804]#,##0.00)", l);
        assert_eq!((c.category, c.negative), (Category::Currency, 3));
        let c = analyze("#,##0.00\\ [$€-407]", Lang::De);
        assert_eq!((c.category, c.symbol), (Category::Currency, 1));
        let c = analyze("\"$\"#,##0.00_);\\(\"$\"#,##0.00\\)", Lang::En);
        assert_eq!((c.category, c.negative), (Category::Currency, 2));
        // Accounting, as Excel's built-ins 43 and 44 and the button write it.
        let a = analyze("_(* #,##0.00_);_(* \\(#,##0.00\\);_(* \"-\"??_);_(@_)", l);
        assert_eq!(
            (a.category, a.symbol, a.decimals),
            (Category::Accounting, 0, 2)
        );
        let a = analyze(&accounting(l), l);
        assert_eq!((a.category, a.symbol), (Category::Accounting, 1));
        // The rest.
        assert_eq!(analyze("0%", l).category, Category::Percent);
        assert_eq!(analyze("0.00E+00", l).category, Category::Scientific);
        assert_eq!(analyze("# ?/?", l).category, Category::Fraction);
        assert_eq!(analyze("@", l).category, Category::Text);
        assert_eq!(analyze("General", l).category, Category::General);
        assert_eq!(analyze("", l).category, Category::General);
        assert_eq!(analyze("yyyy/m/d", l).category, Category::Date);
        assert_eq!(analyze("h:mm:ss", l).category, Category::Time);
        // Anything else is custom, and keeps its text.
        for code in [
            "0.00\" kg\"",
            "000-0000",
            "[>100]0",
            "0.0,,\"M\"",
            "yyyy-mm-dd hh:mm:ss.000",
        ] {
            let found = analyze(code, l);
            assert_eq!(found.category, Category::Custom, "{code}");
            assert_eq!(found.code, code);
            assert_eq!(build(&found, l), code);
        }
    }

    #[test]
    fn a_date_of_another_language_keeps_its_code() {
        let spec = analyze("dd.mm.yyyy", Lang::ZhHans);
        assert_eq!(spec.category, Category::Date);
        let list = type_list(&spec, Lang::ZhHans);
        assert_eq!(list.last().map(String::as_str), Some("dd.mm.yyyy"));
        assert_eq!(build(&spec, Lang::ZhHans), "dd.mm.yyyy");
    }

    #[test]
    fn samples_follow_the_options() {
        let l = Lang::ZhHans;
        let show = |s: &Spec, v: f64| Format::parse(&build(s, l)).number(v, false);
        let n = Spec {
            decimals: 2,
            thousands: true,
            ..spec(Category::Number)
        };
        assert_eq!(show(&n, 1234.1), "1,234.10");
        for (negative, expected) in [
            (0, "-1,234.10"),
            (1, "1,234.10"),
            (2, "(1,234.10)"),
            (3, "(1,234.10)"),
        ] {
            let s = Spec {
                negative,
                ..n.clone()
            };
            assert_eq!(show(&s, -1234.1), expected);
        }
        assert_eq!(
            Format::parse(&build(
                &Spec {
                    negative: 1,
                    ..n.clone()
                },
                l
            ))
            .color(-1.0),
            Some([255, 0, 0, 255])
        );
        assert_eq!(Format::parse(&build(&n, l)).color(-1.0), None);
        let c = Spec {
            symbol: 1,
            ..spec(Category::Currency)
        };
        assert_eq!(show(&c, 1234.5), "¥1,234.50");
        assert_eq!(show(&c, -1234.5), "-¥1,234.50");
        let c = Spec {
            symbol: 3,
            ..spec(Category::Currency)
        };
        assert_eq!(show(&c, 1234.5), "$1,234.50");
        let c = Spec {
            symbol: 1,
            ..spec(Category::Currency)
        };
        let euro = Spec {
            symbol: 1,
            ..spec(Category::Currency)
        };
        assert_eq!(
            Format::parse(&build(&euro, Lang::De)).number(1234.5, false),
            "1,234.50 €"
        );
        let _ = c;
        let p = Spec {
            decimals: 1,
            ..spec(Category::Percent)
        };
        assert_eq!(show(&p, 0.256), "25.6%");
        let e = spec(Category::Scientific);
        assert_eq!(show(&e, 12345.0), "1.23E+04");
        let f = |kind: usize, v: f64| {
            let s = Spec {
                kind,
                code: String::new(),
                ..spec(Category::Fraction)
            };
            Format::parse(&build(&s, l)).number(v, false)
        };
        assert_eq!(f(0, 3.5), "3 1/2");
        assert_eq!(f(0, 3.25), "3 1/4");
        assert_eq!(f(1, std::f64::consts::PI), "3 14/99");
        assert_eq!(f(2, std::f64::consts::PI), "3  16/113");
        assert_eq!(f(3, 3.4), "3 1/2");
        assert_eq!(f(4, 3.3), "3 1/4");
        assert_eq!(f(5, 3.3), "3 2/8");
        assert_eq!(f(6, 3.3), "3  5/16");
        assert_eq!(f(0, 2.0), "2    ");
        assert_eq!(f(0, 0.5), " 1/2");
        let acc = Format::parse(&accounting(l));
        assert_eq!(acc.number(1234.5, false).trim(), "¥1,234.50");
        assert_eq!(acc.number(-1234.5, false).trim(), "¥(1,234.50)");
        assert_eq!(acc.number(0.0, false).trim(), "¥-");
        assert_eq!(acc.text("abc").trim(), "abc");
    }

    #[test]
    fn the_decimal_buttons_work_from_the_displayed_format() {
        // General: from the digits shown.
        assert_eq!(
            change_decimals("General", true, Some("1234")).as_deref(),
            Some("0.0")
        );
        assert_eq!(
            change_decimals("General", true, Some("3.14159")).as_deref(),
            Some("0.000000")
        );
        assert_eq!(
            change_decimals("General", false, Some("3.14159")).as_deref(),
            Some("0.0000")
        );
        assert_eq!(change_decimals("General", false, Some("12")), None);
        assert_eq!(change_decimals("General", true, Some("1.5E+20")), None);
        assert_eq!(change_decimals("General", true, None), None);
        // Others keep their other parts.
        for (code, more, expected) in [
            ("0", true, "0.0"),
            ("0.0", true, "0.00"),
            ("0.00", false, "0.0"),
            ("0.0", false, "0"),
            ("0", false, ""),
            ("#,##0.00", true, "#,##0.000"),
            ("#,##0", true, "#,##0.0"),
            ("0%", true, "0.0%"),
            ("0.00%", false, "0.0%"),
            ("0.00E+00", true, "0.000E+00"),
            ("0.00E+00", false, "0.0E+00"),
            ("\"¥\"#,##0.00", false, "\"¥\"#,##0.0"),
            ("0.00_);[Red](0.00)", true, "0.000_);[Red](0.000)"),
            ("#,##0.00\" kg\"", false, "#,##0.0\" kg\""),
            ("0.0,", true, "0.00,"),
            ("#,##0,", true, "#,##0.0,"),
            ("[Red]0.00", false, "[Red]0.0"),
            ("0.0#", true, "0.0#0"),
        ] {
            let got = change_decimals(code, more, None);
            if expected.is_empty() {
                assert_eq!(got, None, "{code}");
            } else {
                assert_eq!(got.as_deref(), Some(expected), "{code} {more}");
            }
        }
        // Accounting: the zero section's `??` stays.
        let acc = accounting(Lang::ZhHans);
        let more = change_decimals(&acc, true, None).unwrap();
        assert!(
            more.contains("#,##0.000") && more.contains("\"-\"??"),
            "{more}"
        );
        // Dates, text and fractions: nothing.
        for code in ["yyyy/m/d", "h:mm", "@", "# ?/?", "0\" \"?/8"] {
            assert_eq!(change_decimals(code, true, None), None, "{code}");
        }
        // 30 is the limit.
        let thirty = format!("0.{}", "0".repeat(30));
        assert_eq!(change_decimals(&thirty, true, None), None);
        assert!(change_decimals(&thirty, false, None).is_some());
    }

    #[test]
    fn the_buttons_codes_are_built_in_or_recognised() {
        assert_eq!(builtin_id("0%"), Some(9));
        assert_eq!(builtin_id("0.00"), Some(2));
        assert_eq!(builtin_id("#,##0.00"), Some(4));
        assert_eq!(builtin_id("General"), Some(0));
        assert_eq!(builtin_id("yyyy/m/d"), None);
        assert_eq!(builtin_id("\"¥\"#,##0.00"), None);
        assert_eq!(builtin_id(comma_style().1), Some(comma_style().0));
        for lang in Lang::ALL {
            assert_eq!(
                analyze(&accounting(lang), lang).category,
                Category::Accounting
            );
        }
    }
}
