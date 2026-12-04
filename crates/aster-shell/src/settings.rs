//! Application-wide switches that outlive the session: a small text file in
//! the data folder with one `key=value` per line.
//!
//! Only the keys this build knows are interpreted; every other line is kept
//! as it was and written back, so a newer or older build sharing the folder
//! does not lose its switches. A missing, empty or damaged file is not an
//! error: the switches are then their defaults.

use std::path::Path;

/// The longest file read, in bytes. A settings file is a few lines.
const MAX_BYTES: usize = 64 * 1024;

/// The name of the file in the data folder.
pub const FILE_NAME: &str = "settings";

/// The switches of this build, and the lines of keys it does not know.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// "View, Show Formatting Marks" (key `show_marks`).
    pub show_marks: bool,
    /// "Slide, Use Presenter View" (key `presenter_view`); `None` until the
    /// person chose, then it follows the number of screens.
    pub presenter_view: Option<bool>,
    /// "View, Smart Guides" (key `smart_guides`); `None` until the person
    /// chose, then it is on.
    pub smart_guides: Option<bool>,
    /// Lines that are not ours (unknown keys, comments), in file order.
    other: Vec<String>,
}

impl Settings {
    /// What a file's text says. A line that is not `key=value`, or a known
    /// key with a value that is not understood, leaves the default.
    pub fn decode(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match trimmed.split_once('=') {
                Some(("show_marks", value)) => {
                    if let Some(on) = parse_bool(value) {
                        settings.show_marks = on;
                    }
                }
                Some(("presenter_view", value)) => {
                    if let Some(on) = parse_bool(value) {
                        settings.presenter_view = Some(on);
                    }
                }
                Some(("smart_guides", value)) => {
                    if let Some(on) = parse_bool(value) {
                        settings.smart_guides = Some(on);
                    }
                }
                _ => {
                    // Control characters other than the tab do not belong in
                    // a text file we wrote; a damaged file's noise is not
                    // carried on.
                    if !trimmed.chars().any(|c| c.is_control() && c != '\t') {
                        settings.other.push(trimmed.to_owned());
                    }
                }
            }
        }
        settings
    }

    /// The file's text: our keys, then the lines of others.
    pub fn encode(&self) -> String {
        let mut text = format!("show_marks={}\n", self.show_marks);
        if let Some(on) = self.presenter_view {
            text.push_str(&format!("presenter_view={on}\n"));
        }
        if let Some(on) = self.smart_guides {
            text.push_str(&format!("smart_guides={on}\n"));
        }
        for line in &self.other {
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    /// Read the file; the defaults when it is not there, too big or not
    /// text.
    pub fn load(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        if bytes.len() > MAX_BYTES {
            return Self::default();
        }
        String::from_utf8(bytes)
            .map(|text| Self::decode(&text))
            .unwrap_or_default()
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim() {
        "true" | "1" | "on" => Some(true),
        "false" | "0" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_survives_the_file() {
        let on = Settings {
            show_marks: true,
            ..Settings::default()
        };
        assert_eq!(Settings::decode(&on.encode()), on);
        assert!(!Settings::decode(&Settings::default().encode()).show_marks);
    }

    #[test]
    fn the_presenter_view_is_a_choice_that_may_not_have_been_made() {
        // Not chosen: no line, and it reads back as not chosen.
        let text = Settings::default().encode();
        assert!(!text.contains("presenter_view"));
        assert_eq!(Settings::decode(&text).presenter_view, None);
        for on in [true, false] {
            let chosen = Settings {
                presenter_view: Some(on),
                ..Settings::default()
            };
            assert_eq!(Settings::decode(&chosen.encode()), chosen);
        }
        // A value that is not understood leaves it not chosen.
        assert_eq!(
            Settings::decode("presenter_view=maybe\n").presenter_view,
            None
        );
    }

    #[test]
    fn smart_guides_are_remembered_only_once_chosen() {
        let text = Settings::default().encode();
        assert!(!text.contains("smart_guides"));
        assert_eq!(Settings::decode(&text).smart_guides, None);
        for on in [true, false] {
            let chosen = Settings {
                smart_guides: Some(on),
                ..Settings::default()
            };
            assert_eq!(Settings::decode(&chosen.encode()), chosen);
        }
        assert_eq!(Settings::decode("smart_guides=maybe\n").smart_guides, None);
    }

    #[test]
    fn a_missing_empty_or_damaged_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        assert_eq!(Settings::load(&file), Settings::default());
        std::fs::write(&file, "").unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        std::fs::write(&file, "show_marks=maybe\n===\n=\n\u{1}x=y\n").unwrap();
        assert!(!Settings::load(&file).show_marks);
        std::fs::write(&file, vec![b'a'; MAX_BYTES + 1]).unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        // A directory where the file should be.
        let sub = dir.path().join("folder");
        std::fs::create_dir(&sub).unwrap();
        assert_eq!(Settings::load(&sub), Settings::default());
    }

    #[test]
    fn unknown_keys_are_kept_when_the_file_is_rewritten() {
        let read = Settings::decode("future_switch=3\nshow_marks=1\n# a note\n");
        assert!(read.show_marks);
        let written = read.encode();
        assert!(written.contains("future_switch=3\n"), "{written}");
        assert!(written.contains("# a note\n"), "{written}");
        assert_eq!(Settings::decode(&written), read);
        // The last value of a repeated key wins.
        assert!(!Settings::decode("show_marks=1\nshow_marks=0\n").show_marks);
    }
}
