//! Who reviews a Word document, and when: the reviewer's name and initials
//! (an application setting, kept in a small file in the data folder and used
//! for every Word document) and the clock the date of a tracked change or a
//! comment is read from.
//!
//! The document model never reads the clock and never asks the operating
//! system who the user is: the shell hands the view the reviewer and the
//! date before each edit.

use std::cell::RefCell;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The longest name or initials kept, in characters.
const MAX_NAME: usize = 64;

/// The author of tracked changes and comments. An empty name records as
/// "Author" in the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reviewer {
    pub name: String,
    pub initials: String,
}

impl Reviewer {
    /// A name or initials as typed: leading and trailing blanks off, control
    /// characters (line ends too) turned into spaces, cut at 64 characters.
    pub fn clean(text: &str) -> String {
        let spaced: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        spaced.trim().chars().take(MAX_NAME).collect()
    }

    /// The initials a name gets when none are given: the first letter of
    /// each word (at most four, upper case for letters that have it), for a
    /// name of one word without spaces (as Chinese and Japanese names are
    /// written) its first character.
    pub fn default_initials(name: &str) -> String {
        name.split_whitespace()
            .filter_map(|word| word.chars().next())
            .take(4)
            .flat_map(char::to_uppercase)
            .collect()
    }

    /// The file's text: the name, then the initials, one to a line.
    pub fn encode(&self) -> String {
        format!("{}\n{}\n", self.name, self.initials)
    }

    /// What `encode` wrote; anything else (a damaged file) gives what it
    /// can: nothing is an error, the reviewer is only a setting.
    pub fn decode(text: &str) -> Self {
        let mut lines = text.lines();
        let name = Self::clean(lines.next().unwrap_or_default());
        let initials = Self::clean(lines.next().unwrap_or_default());
        Self { name, initials }
    }

    /// Read the file; an empty reviewer when it is not there or not text.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .map(|text| Self::decode(&text))
            .unwrap_or_default()
    }
}

thread_local! {
    /// A date to be used instead of the clock, for tests.
    static FIXED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Use `date` (as [`utc_iso`] writes it) in place of the clock on this
/// thread; `None` goes back to the clock. For tests.
pub fn fix_clock(date: Option<&str>) {
    FIXED.with(|fixed| *fixed.borrow_mut() = date.map(str::to_owned));
}

/// The date edits and comments are made at now: UTC, as the file format
/// writes it (`2024-05-01T09:30:00Z`). The one place the clock is read.
pub fn now() -> String {
    if let Some(date) = FIXED.with(|fixed| fixed.borrow().clone()) {
        return date;
    }
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    utc_iso(seconds)
}

/// Seconds since 1970-01-01 as `2024-05-01T09:30:00Z`.
pub fn utc_iso(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_written_as_the_file_format_has_them() {
        assert_eq!(utc_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_iso(1_714_555_800), "2024-05-01T09:30:00Z");
        assert_eq!(utc_iso(4_102_444_799), "2099-12-31T23:59:59Z");
    }

    #[test]
    fn a_fixed_clock_stands_in_for_the_real_one() {
        fix_clock(Some("2030-01-02T03:04:05Z"));
        assert_eq!(now(), "2030-01-02T03:04:05Z");
        fix_clock(None);
        assert!(now().starts_with("20"), "{}", now());
    }

    #[test]
    fn the_reviewer_survives_the_file_and_a_damaged_file_is_not_an_error() {
        let reviewer = Reviewer {
            name: "Ann Lee".into(),
            initials: "AL".into(),
        };
        assert_eq!(Reviewer::decode(&reviewer.encode()), reviewer);
        assert_eq!(Reviewer::decode(""), Reviewer::default());
        assert_eq!(Reviewer::decode("\u{1}\u{2}\n").name, "");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("reviewer");
        assert_eq!(Reviewer::load(&file), Reviewer::default());
        std::fs::write(&file, reviewer.encode()).unwrap();
        assert_eq!(Reviewer::load(&file), reviewer);
        std::fs::write(&file, [0xff, 0xfe]).unwrap();
        assert_eq!(Reviewer::load(&file), Reviewer::default());
    }

    #[test]
    fn names_are_cleaned_and_initials_made() {
        assert_eq!(Reviewer::clean("  Ann\nLee\t "), "Ann Lee");
        assert_eq!(Reviewer::clean(&"x".repeat(200)).chars().count(), 64);
        assert_eq!(Reviewer::default_initials("ann lee"), "AL");
        assert_eq!(Reviewer::default_initials("张三"), "张");
        assert_eq!(Reviewer::default_initials(""), "");
        assert_eq!(Reviewer::default_initials("a b c d e f"), "ABCD");
    }
}
