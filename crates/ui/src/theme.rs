//! Monochrome tokens (light and dark) from the design canvas, as one process-wide palette.
//!
//! The palette is a plain `Copy` struct behind a lock so any view or helper can call [`p`] without
//! plumbing a context through. It is replaced when the Windows light/dark setting changes and the
//! windows refresh. The same values feed gpui-kit's `Theme` so its inputs match.
//!
//! Colours are written as oklch like the canvas and converted once; `docs/reference/design.md`
//! lists the tokens.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use std::sync::RwLock;

/// Brand sun colour: the Mail tab's unread dot and the logo's sun, nowhere else in the UI.
pub const SUNLIGHT: u32 = 0xF6B93B;

/// The dim layer behind a dialog.
pub fn scrim() -> Hsla {
    hsla(0.0, 0.0, 0.0, 0.35)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub background: u32,
    pub surface: u32,
    pub sidebar: u32,
    pub sidebar_accent: u32,
    pub popover: u32,
    pub hover: u32,
    pub foreground: u32,
    pub muted: u32,
    pub border: u32,
    /// Control border: inputs, outline buttons and the off state of switches.
    pub input: u32,
    pub border_sidebar: u32,
    pub divider: u32,
    pub grid_line: u32,
    pub accent: u32,
    pub accent_foreground: u32,
    pub destructive: u32,
}

/// `L` in 0..=1, `C` chroma, `h` hue in degrees; result is sRGB `0xRRGGBB`.
pub fn oklch(lightness: f32, chroma: f32, hue_degrees: f32) -> u32 {
    let hue = hue_degrees.to_radians();
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_35 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let linear = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_93 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    let encode = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        let gamma = if value <= 0.003_130_8 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };

        (gamma * 255.0).round() as u32
    };

    (encode(linear[0]) << 16) | (encode(linear[1]) << 8) | encode(linear[2])
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            background: oklch(0.991, 0.0, 0.0),
            surface: oklch(1.0, 0.0, 0.0),
            sidebar: oklch(0.979, 0.0, 0.0),
            sidebar_accent: oklch(0.94, 0.004, 91.4),
            popover: oklch(1.0, 0.0, 0.0),
            hover: oklch(0.958, 0.0, 0.0),
            foreground: oklch(0.31, 0.008, 84.6),
            muted: oklch(0.51, 0.0, 0.0),
            border: oklch(0.943, 0.0, 0.0),
            input: oklch(0.905, 0.0, 0.0),
            border_sidebar: oklch(0.958, 0.003, 84.6),
            divider: oklch(0.94, 0.004, 91.4),
            grid_line: oklch(0.961, 0.0, 0.0),
            accent: oklch(0.546, 0.245, 262.881),
            accent_foreground: oklch(1.0, 0.0, 0.0),
            destructive: oklch(0.577, 0.245, 27.325),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            background: oklch(0.205, 0.0, 0.0),
            surface: oklch(0.213, 0.0, 0.0),
            sidebar: oklch(0.244, 0.0, 0.0),
            sidebar_accent: oklch(0.289, 0.0, 0.0),
            popover: oklch(0.264, 0.0, 0.0),
            hover: oklch(0.289, 0.0, 0.0),
            foreground: oklch(0.985, 0.0, 0.0),
            muted: oklch(0.712, 0.013, 286.1),
            border: oklch(0.285, 0.0, 0.0),
            input: oklch(0.34, 0.0, 0.0),
            border_sidebar: oklch(0.269, 0.0, 0.0),
            divider: oklch(0.293, 0.0, 0.0),
            grid_line: oklch(0.235, 0.0, 0.0),
            accent: oklch(0.707, 0.165, 254.624),
            accent_foreground: oklch(0.145, 0.0, 0.0),
            destructive: oklch(0.704, 0.191, 22.216),
        }
    }
}

static PALETTE: RwLock<Option<Palette>> = RwLock::new(None);

/// The active palette. Dark until [`apply`] says otherwise.
pub fn p() -> Palette {
    PALETTE
        .read()
        .ok()
        .and_then(|palette| *palette)
        .unwrap_or_else(Palette::dark)
}

/// Switches the palette and pushes it into gpui-kit's theme. Call `refresh_windows` afterwards.
pub fn apply(dark: bool, context: &mut App) {
    let palette = if dark {
        Palette::dark()
    } else {
        Palette::light()
    };
    if let Ok(mut slot) = PALETTE.write() {
        *slot = Some(palette);
    }
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        context,
    );
    Theme::update(context, |theme| {
        let color = |value: u32| -> Hsla { rgb(value).into() };
        theme.font_family = crate::fonts::SANS.into();
        theme.background = color(palette.background);
        theme.foreground = color(palette.foreground);
        theme.border = color(palette.border);
        theme.input = color(palette.input);
        theme.muted = color(palette.hover);
        theme.muted_foreground = color(palette.muted);
        theme.popover = color(palette.popover);
        theme.popover_foreground = color(palette.foreground);
        theme.primary = color(palette.accent);
        theme.primary_foreground = color(palette.accent_foreground);
        theme.accent = color(palette.hover);
        theme.accent_foreground = color(palette.foreground);
        theme.ring = color(palette.accent);
        theme.caret = color(palette.accent);
        theme.selection = rgb(palette.accent).opacity(0.25).into();
        theme.sidebar = color(palette.sidebar);
        theme.sidebar_accent = color(palette.sidebar_accent);
        theme.sidebar_border = color(palette.border_sidebar);
        theme.title_bar = color(palette.background);
        theme.title_bar_border = transparent_black();
    });
}

/// Blends `color` into `base` by `amount` (0..=1); event blocks mix their colour at 36 % into the
/// background and keep it solid for the edge and the checkbox.
pub fn mix(color: u32, base: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((color >> shift) & 0xff) as f32;
        let b = ((base >> shift) & 0xff) as f32;

        (a * amount + b * (1.0 - amount)).round() as u32
    };

    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::{Palette, mix, oklch};

    #[test]
    fn oklch_extremes_convert_to_white_and_black() {
        assert_eq!(oklch(1.0, 0.0, 0.0), 0xffffff);
        assert_eq!(oklch(0.0, 0.0, 0.0), 0x000000);
    }

    #[test]
    fn dark_surfaces_are_charcoal_and_text_contrasts_with_them() {
        let dark = Palette::dark();
        let channel = |value: u32| value & 0xff;

        assert!(channel(dark.background) > 0x10 && channel(dark.background) < 0x30);
        assert!(channel(dark.foreground) > 0xf0);
        assert!(channel(Palette::light().foreground) < 0x50);
    }

    #[test]
    fn mixing_moves_the_colour_toward_the_base() {
        assert_eq!(mix(0xffffff, 0x000000, 0.0), 0x000000);
        assert_eq!(mix(0xffffff, 0x000000, 1.0), 0xffffff);
        assert_eq!(mix(0xff0000, 0x000000, 0.5), 0x800000);
    }
}
