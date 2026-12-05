//! What a sheet's file says about printing it: the paper's direction, the
//! scale, fitting to pages and whether grid lines print. Read from the file
//! (`pageSetup`, `printOptions` and `sheetPr/pageSetUpPr`), never changed here
//! and never written back (saving keeps the file's own); the PDF export takes
//! it as the defaults of its dialog.

/// Printing options of a sheet, as the file has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSetup {
    /// `orientation="landscape"`.
    pub landscape: bool,
    /// The scale in percent when the sheet is not fitted to pages: 100 if the
    /// file says nothing.
    pub scale: u32,
    /// "Fit to" is on (`fitToPage`): `fit_width` and `fit_height` pages wide
    /// and tall, 0 for as many as it takes.
    pub fit_to_page: bool,
    pub fit_width: u32,
    pub fit_height: u32,
    /// Grid lines print (`printOptions gridLines`).
    pub grid_lines: bool,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            landscape: false,
            scale: 100,
            fit_to_page: false,
            fit_width: 1,
            fit_height: 1,
            grid_lines: false,
        }
    }
}
