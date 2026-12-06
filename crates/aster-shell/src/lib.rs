//! The Aster Office application shell.
//!
//! This library half holds everything about the shell that is not drawing:
//! which tabs are open, what the toolbar offers, the design tokens, the
//! interface text in each language, the counts in the status bar. None of it refers to the GUI toolkit, so it can be tested
//! without a window and survives a change of toolkit. The binary in `main.rs`
//! binds it to the Slint UI under `ui/`.

pub mod activity;
pub mod assistant;
pub mod change_names;
pub mod chat_view;
pub mod cli;
pub mod content;
pub mod dialog_forms;
pub mod doc_tools;
pub mod files;
pub mod formula_hints;
pub mod i18n;
pub mod i18n_activity;
pub mod i18n_anim;
#[cfg(test)]
mod i18n_anim_tests;
pub mod i18n_cells;
pub mod i18n_chart;
pub mod i18n_clip;
pub mod i18n_csv;
pub mod i18n_data;
pub mod i18n_fill;
pub mod i18n_inline;
pub mod i18n_panel;
pub mod i18n_shapes;
#[cfg(test)]
mod i18n_shapes_tests;
pub mod i18n_sheet_tools;
pub mod i18n_sheet_words;
pub mod icons;
pub mod inline_ai;
pub mod list_forms;
pub mod office;
pub mod page_form;
pub mod para_border_form;
pub mod pdf;
pub mod pdf_tools;
pub mod quick_actions;
pub mod recovery;
pub mod review;
pub mod settings;
pub mod sheet_cells_form;
pub mod sheet_csv;
pub mod sheet_objects;
pub mod sheet_tools;
pub mod sidebar;
pub mod slide_tools;
pub mod stats;
pub mod style_forms;
pub mod tabs;
pub mod theme;
pub mod toolbar;
pub mod toolbar_overflow;
pub mod writer_tab;

#[cfg(test)]
mod tests {
    /// The modules above must stay free of the GUI toolkit. The crate as a whole
    /// links Slint for the binary, so the compiler cannot enforce this.
    #[test]
    fn shell_logic_does_not_mention_the_toolkit() {
        let sources = [
            ("cli.rs", include_str!("cli.rs")),
            ("files.rs", include_str!("files.rs")),
            ("i18n.rs", include_str!("i18n.rs")),
            ("icons.rs", include_str!("icons.rs")),
            ("recovery.rs", include_str!("recovery.rs")),
            ("settings.rs", include_str!("settings.rs")),
            ("sidebar.rs", include_str!("sidebar.rs")),
            ("stats.rs", include_str!("stats.rs")),
            ("tabs.rs", include_str!("tabs.rs")),
            ("theme.rs", include_str!("theme.rs")),
            ("toolbar.rs", include_str!("toolbar.rs")),
            ("toolbar_overflow.rs", include_str!("toolbar_overflow.rs")),
        ];
        for (name, source) in sources {
            for (number, line) in source.lines().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                for toolkit in ["slint", "winit", "aster_surface"] {
                    assert!(
                        !code.contains(toolkit),
                        "{name}:{} refers to {toolkit}",
                        number + 1
                    );
                }
            }
        }
    }
}
