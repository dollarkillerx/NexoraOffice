//! The More Colours dialog: one dialog for every colour a command takes.
//!
//! The dialog (`ui/colour_dialog.slint`) holds a hex value, a preview and the
//! palette as quick picks. What the colour is for is a [`ColourFor`]: it is
//! kept in the shell while the dialog is open (with the tab it was opened
//! on), and [`accept`] hands the colour to the command that asked. A new use
//! (the text colour, a cell's fill) is a new variant, one arm in [`apply`] and
//! one in [`title`](ColourFor) when its title differs; the dialog itself does
//! not change.

use aster_shell::toolbar::PALETTE;
use slint::{Color, ModelRc, SharedString, VecModel};

use super::{AppWindow, Shell, slides_ui};

/// What the colour being chosen is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// Every use so far is a presentation's; a use in another kind needs no rename.
#[allow(clippy::enum_variant_names)]
pub(crate) enum ColourFor {
    /// The fill of the selected shapes of a presentation.
    SlideFill,
    /// The outline colour of the selected shapes of a presentation.
    SlideOutline,
    /// The colour of the selected text of a presentation.
    SlideText,
    /// One of the two colours (0 or 1) of the Background dialog's solid
    /// colour or gradient; the field takes it.
    DeckColour(u8),
}

/// A colour typed as `RRGGBB`, with or without a `#`: six hexadecimal
/// digits and nothing else (no sign, no spaces inside).
pub(crate) fn parse_hex(text: &str) -> Option<[u8; 4]> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b, 0xFF])
}

/// A colour as the dialog shows it: six upper-case hexadecimal digits.
pub(crate) fn hex_of(color: [u8; 4]) -> String {
    format!("{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

fn swatch(color: [u8; 4]) -> Color {
    Color::from_rgb_u8(color[0], color[1], color[2])
}

/// Open the dialog for `purpose` on the tab in front, showing `current` (the
/// colour in effect, if there is one; else black).
pub(crate) fn open(
    ui: &AppWindow,
    shell: &mut Shell,
    purpose: ColourFor,
    current: Option<[u8; 4]>,
) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let color = current.unwrap_or([0, 0, 0, 0xFF]);
    ui.set_colour_swatches(ModelRc::new(VecModel::from(
        PALETTE.iter().map(|c| swatch(*c)).collect::<Vec<_>>(),
    )));
    ui.set_colour_hex(hex_of(color).into());
    ui.set_colour_preview(swatch(color));
    ui.set_colour_problem(SharedString::new());
    shell.colour_for = Some((id, purpose));
    ui.set_colour_open(true);
}

/// The hex field was typed into: the preview follows when the value is a
/// colour, and the complaint goes.
pub(crate) fn edited(ui: &AppWindow) {
    let typed = ui.get_colour_hex();
    if let Some(color) = parse_hex(typed.as_str()) {
        ui.set_colour_preview(swatch(color));
    } else {
        ui.set_colour_preview(Color::from_argb_u8(0, 0, 0, 0));
    }
    ui.set_colour_problem(SharedString::new());
}

/// A quick pick was clicked.
pub(crate) fn picked(ui: &AppWindow, index: i32) {
    let Some(color) = usize::try_from(index).ok().and_then(|i| PALETTE.get(i)) else {
        return;
    };
    ui.set_colour_hex(hex_of(*color).into());
    ui.set_colour_preview(swatch(*color));
    ui.set_colour_problem(SharedString::new());
}

/// OK or Return: a value that is no colour is said so and the dialog stays;
/// else it closes and the command takes the colour.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) {
    let Some((tab, purpose)) = shell.colour_for else {
        ui.set_colour_open(false);
        return;
    };
    let typed = ui.get_colour_hex();
    let Some(color) = parse_hex(typed.as_str()) else {
        ui.set_colour_problem(shell.language.strings().colour_err_hex.into());
        return;
    };
    ui.set_colour_open(false);
    shell.colour_for = None;
    // The tab in front may be another one by now (it cannot be while the
    // dialog is modal, but nothing here depends on that).
    if shell.tabs.active_id() == Some(tab) && apply(ui, shell, purpose, color) {
        slides_ui::after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel.
pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    ui.set_colour_open(false);
    shell.colour_for = None;
    ui.invoke_focus_document();
}

/// Hand the colour to the command the dialog was opened for. Returns whether
/// anything changed.
fn apply(ui: &AppWindow, shell: &mut Shell, purpose: ColourFor, color: [u8; 4]) -> bool {
    match purpose {
        ColourFor::SlideFill => super::slides_shapes::set_fill(shell, Some(color)),
        ColourFor::SlideOutline => super::slides_shapes::set_outline_color(shell, color),
        ColourFor::SlideText => super::slides_text::set_colour(shell, color),
        ColourFor::DeckColour(which) => super::slides_deck::set_colour(ui, which, color),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hex_value_is_six_digits_with_or_without_a_hash() {
        assert_eq!(parse_hex("1F6FEB"), Some([0x1F, 0x6F, 0xEB, 0xFF]));
        assert_eq!(parse_hex("#1f6feb"), Some([0x1F, 0x6F, 0xEB, 0xFF]));
        assert_eq!(parse_hex("  #000000 "), Some([0, 0, 0, 0xFF]));
        for bad in [
            "",
            "#",
            "12345",
            "1234567",
            "GGGGGG",
            "+12345",
            "#-12345",
            "12 456",
            "１２３４５６",
            "##123456",
        ] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_colour_round_trips_through_its_hex_text() {
        for color in PALETTE {
            assert_eq!(parse_hex(&hex_of(color)), Some(color));
        }
    }
}
