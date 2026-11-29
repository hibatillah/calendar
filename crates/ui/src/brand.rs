//! Bundled brand artwork plus the full icon catalogue, served as one asset source.
//!
//! The logo is two single-colour SVGs (the tile follows the text colour, the sun is Sunlight) so
//! it recolours with the theme like any icon. Master files are in `assets/brand/`.

use crate::theme::SUNLIGHT;
use gpui_kit::{assets::AllAssets, *};
use std::borrow::Cow;

const MARK_TILE: &[u8] = include_bytes!("../../../assets/brand/mark-tile.svg");
const MARK_SUN: &[u8] = include_bytes!("../../../assets/brand/mark-sun.svg");

pub const TILE: &str = "brand/mark-tile.svg";
pub const SUN: &str = "brand/mark-sun.svg";

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path {
            TILE => Ok(Some(Cow::Borrowed(MARK_TILE))),
            SUN => Ok(Some(Cow::Borrowed(MARK_SUN))),
            _ => AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut entries = AllAssets.list(path)?;
        if "brand/".starts_with(path) || path.starts_with("brand") {
            entries.extend([TILE.into(), SUN.into()]);
        }

        Ok(entries)
    }
}

/// The logo at `size`: tile in `tile_color`, sun in Sunlight, stacked as the master SVGs define.
pub fn mark(size: f32, tile_color: u32) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .size(px(size))
        .child(svg().path(TILE).size(px(size)).text_color(rgb(tile_color)))
        .child(
            svg()
                .path(SUN)
                .absolute()
                .top_0()
                .left_0()
                .size(px(size))
                .text_color(rgb(SUNLIGHT)),
        )
}
