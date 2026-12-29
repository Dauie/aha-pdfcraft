//! Aha Imprint artwork for the editor.

use craft::ui::contract::Show as _;
use craft::ui::display::{Picture, PictureSize};

const MARK: &[u8] = include_bytes!("../../../docs/brand/aha-imprint-mark.svg");

/// The square Aha Imprint mark at `size`.
pub(crate) fn mark(ui: &mut egui::Ui, size: PictureSize) {
    let _ = Picture::svg("Aha Imprint".to_string(), MARK).extent(size).show(ui);
}
