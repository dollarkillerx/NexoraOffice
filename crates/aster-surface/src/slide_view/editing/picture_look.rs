//! The three numbers of a picture's colours set together, for a dialog that
//! has all three fields: one step of undo for the whole.

use aster_slides::PictureLook;

use super::SlideView;

impl SlideView {
    /// Set any of the transparency (0 to 100), brightness and contrast (-100
    /// to 100), in percent, of every selected picture, as one step of undo.
    /// A value that is not a number is refused (nothing changes); values
    /// outside the range are brought in. False when nothing changed.
    pub fn set_picture_looks(
        &mut self,
        transparency: Option<f64>,
        brightness: Option<f64>,
        contrast: Option<f64>,
    ) -> bool {
        let fine = |v: &Option<f64>| v.is_none_or(|v| v.is_finite());
        if !fine(&transparency) || !fine(&brightness) || !fine(&contrast) {
            return false;
        }
        let share = |v: Option<f64>, low: f64| v.map(|v| (v.clamp(low, 100.0) / 100.0) as f32);
        let (t, b, c) = (
            share(transparency, 0.0),
            share(brightness, -100.0),
            share(contrast, -100.0),
        );
        self.edit_looks(move |look| PictureLook {
            transparency: t.unwrap_or(look.transparency),
            brightness: b.unwrap_or(look.brightness),
            contrast: c.unwrap_or(look.contrast),
            ..*look
        })
    }
}
