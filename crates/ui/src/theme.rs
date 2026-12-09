//! Monochrome compact tokens (light and dark) of the V4 boards, as one process-wide palette.
//!
//! The palette is a plain `Copy` struct behind a lock so any view or helper can call [`p`] without
//! plumbing a context through. It is replaced when the Windows light/dark setting changes and the
//! windows refresh. The same values feed gpui-kit's `Theme` so its inputs match. Surface colours
//! are the design's hex values; event colours are written as oklch and converted once.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use std::sync::RwLock;

/// Brand sun colour: the logo's sun and the toast accent, nowhere else in the UI.
pub const SUNLIGHT: u32 = 0xF6B93B;

/// Hover fill of the window Close button (Windows convention); its icon turns white.
pub const WINDOW_CLOSE: u32 = 0xC42B1C;
/// The glyph of the Close button while it is red, in both themes.
pub const WINDOW_CLOSE_GLYPH: u32 = 0xFFFFFF;

/// Height of buttons, icon buttons, window buttons, sidebar rows and calendar rows.
pub const CONTROL_HEIGHT: f32 = 28.0;
/// Height of a segmented tab inside its 2 px track.
pub const SEGMENT_HEIGHT: f32 = 24.0;
/// Height of the sidebar's primary button and search field.
pub const SEARCH_HEIGHT: f32 = 30.0;
/// Height of the view header (title, controls, primary action, window buttons).
pub const HEADER_HEIGHT: f32 = 50.0;
/// Calendar sidebar, flush with the window edge (the board's SIDE).
pub const SIDEBAR_CALENDAR_WIDTH: f32 = 240.0;
/// The calendar events panel docked next to the sidebar.
pub const UPCOMING_PANEL_WIDTH: f32 = SIDEBAR_CALENDAR_WIDTH;
/// One hour in the week view.
pub const HOUR_HEIGHT: f32 = 48.0;
/// Corner of the today chip in the mini month.
pub const RADIUS_CHIP: f32 = 7.0;
/// Corner of an event block on the boards.
pub const RADIUS_EVENT: f32 = 7.0;
/// One hour in the day view.
pub const DAY_HOUR_HEIGHT: f32 = 52.0;

/// Radius scale: kbd keycaps, chips and events, rows and icon buttons, buttons and fields, cards
/// and menus, dialogs.
pub const RADIUS_XS: f32 = 5.0;
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 6.0;
/// Segmented tabs and tooltips.
pub const RADIUS_SEGMENT: f32 = 7.0;
pub const RADIUS_XL: f32 = 12.0;
/// The Settings dialog.
pub const RADIUS_DIALOG: f32 = 16.0;

/// The dim layer behind a dialog.
pub fn scrim() -> Hsla {
    hsla(0.0, 0.0, 0.0, if p().dark { 0.5 } else { 0.28 })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// The app sidebar and the outer band of popovers and the tray flyout.
    pub sidebar: u32,
    pub sidebar_hover: u32,
    /// The current sidebar row. Fill only.
    pub sidebar_selected: u32,
    /// Main content, flush to the window edges.
    pub background: u32,
    /// Controls that sit on a tinted ground: secondary buttons, search fields, inner cards.
    pub surface: u32,
    pub popover: u32,
    /// Hover fill of a menu row.
    pub menu_hover: u32,
    /// The recessed track behind a segmented control.
    pub track: u32,
    /// Hover fill on the background: list rows, header icon buttons, window buttons.
    pub hover: u32,
    /// The open list row. Fill only.
    pub selected: u32,
    pub foreground: u32,
    /// Inner card and settings group outlines.
    pub foreground_secondary: u32,
    /// Meta text, previews, micro-labels and icons at rest (`muted-foreground`).
    pub muted: u32,
    /// 1 px lines: sidebar edge, header dividers, field outlines, raised-control rings.
    pub border: u32,
    pub border_subtle: u32,
    /// Calendar hour lines and day column rules.
    pub grid_line: u32,
    /// The 135-degree hatch over past calendar time.
    pub past_hatch: Hsla,
    /// The blue of focus rings, links and the unread dot. Never the colour
    /// of a primary action.
    pub accent: u32,
    pub accent_foreground: u32,
    /// The monochrome primary: white on the dark theme, near-black on the light one. Primary
    /// buttons, today markers, the working-hours bars, switches that are on, unread count badges
    /// and the now line use it.
    pub primary: u32,
    /// Text and icons on `primary`: the inverse.
    pub on_primary: u32,
    pub destructive: u32,
    /// Notion's red: today's date chip, the now line with its time chip. Never a button.
    pub today: u32,
    /// Text on `today`.
    pub on_today: u32,
    /// Dates of the neighbouring months in the mini month: dimmer than `muted`.
    pub faint: u32,
    pub warning: u32,
    pub warning_foreground: u32,
    pub warning_border: u32,
    /// The sync status dot.
    pub success: u32,
    /// The off state of a switch.
    pub switch_off: u32,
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
            sidebar: 0xf7f7f5,
            sidebar_hover: 0xeeeeec,
            sidebar_selected: 0xe8e8e6,
            background: 0xffffff,
            surface: 0xffffff,
            popover: 0xffffff,
            menu_hover: 0xf2f2f1,
            track: 0xeeeeec,
            hover: 0xf5f5f4,
            selected: 0xefefee,
            foreground: 0x37352f,
            foreground_secondary: 0x57554f,
            muted: 0x787774,
            border: 0xe9e9e7,
            border_subtle: 0xefefed,
            grid_line: 0xf0f0ee,
            past_hatch: hsla(0.0, 0.0, 0.0, 0.06),
            accent: 0x2563eb,
            accent_foreground: 0xffffff,
            primary: 0x1c1c1c,
            on_primary: 0xffffff,
            destructive: 0xd83a34,
            today: 0xea4f49,
            on_today: 0xffffff,
            faint: 0xb9b8b3,
            warning: 0xfff7ed,
            warning_foreground: 0x9a3412,
            warning_border: 0xfed7aa,
            success: 0x22c55e,
            switch_off: 0xd6d6d4,
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            sidebar: 0x202020,
            sidebar_hover: 0x262626,
            sidebar_selected: 0x2c2c2c,
            background: 0x191919,
            surface: 0x2b2b2b,
            popover: 0x252525,
            menu_hover: 0x2f2f2f,
            track: 0x2b2b2b,
            hover: 0x232323,
            selected: 0x2a2a2a,
            foreground: 0xdadada,
            foreground_secondary: 0xbdbdbd,
            muted: 0x838383,
            border: 0x2b2b2b,
            border_subtle: 0x262626,
            grid_line: 0x202020,
            past_hatch: hsla(0.0, 0.0, 1.0, 0.07),
            accent: 0x60a5fa,
            accent_foreground: 0x171717,
            primary: 0xfafafa,
            on_primary: 0x171717,
            destructive: 0xf15550,
            today: 0xf15550,
            on_today: 0xffffff,
            faint: 0x5b5b5b,
            warning: 0x2a1d10,
            warning_foreground: 0xfdba74,
            warning_border: 0x4a2f14,
            success: 0x22c55e,
            switch_off: 0x3f3f46,
        }
    }
}

impl Palette {
    /// The fill of a settings note: the settings card's own fill with 3 % of the foreground mixed
    /// in (`mix(color, base, amount)` keeps `amount` of `color`, so the foreground is the first
    /// argument).
    pub fn note_fill(&self) -> u32 {
        mix(self.foreground, self.sidebar, 0.03)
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
        theme.mono_font_family = crate::fonts::MONO.into();
        theme.background = color(palette.background);
        theme.foreground = color(palette.foreground);
        theme.border = color(palette.border);
        theme.input = color(palette.border);
        theme.muted = color(palette.hover);
        theme.muted_foreground = color(palette.muted);
        theme.popover = color(palette.popover);
        theme.popover_foreground = color(palette.foreground);
        theme.primary = color(palette.primary);
        theme.primary_foreground = color(palette.on_primary);
        theme.accent = color(palette.hover);
        theme.accent_foreground = color(palette.foreground);
        theme.ring = color(palette.accent);
        theme.caret = color(palette.accent);
        theme.selection = rgb(palette.accent).opacity(0.25).into();
        theme.sidebar = color(palette.sidebar);
        theme.sidebar_accent = color(palette.sidebar_selected);
        theme.sidebar_border = color(palette.border);
        theme.title_bar = color(palette.background);
        theme.title_bar_border = transparent_black();
    });
}

/// Event and calendar colours of the design: (palette colour, light oklch, dark oklch). The
/// account palette is stored as fixed hex values; on screen each one is replaced by the matching
/// design token for the active theme so the blocks read like the board. The first palette entry
/// (blue) is the design's sky, the colour of its default calendar.
const TONES: [(u32, [f32; 3], [f32; 3]); 9] = [
    (0x51a2ff, [0.828, 0.111, 230.318], [0.746, 0.16, 232.661]),
    (0x4ade80, [0.871, 0.15, 154.449], [0.792, 0.209, 151.711]),
    (0xfb923c, [0.837, 0.128, 66.29], [0.75, 0.183, 55.934]),
    (0xc084fc, [0.827, 0.119, 306.383], [0.714, 0.203, 305.504]),
    (0x2dd4bf, [0.855, 0.138, 181.071], [0.777, 0.152, 181.912]),
    (0xf472b6, [0.823, 0.12, 346.018], [0.718, 0.202, 349.761]),
    (0xfbbf24, [0.879, 0.169, 91.605], [0.828, 0.189, 84.429]),
    (0x94a3b8, [0.872, 0.01, 258.338], [0.707, 0.022, 261.325]),
    // Google's Graphite (#e1e1e1) is near-white, so it gets a mid grey on the light theme.
    (0xe1e1e1, [0.49, 0.0, 0.0], [0.72, 0.0, 0.0]),
];

/// The on-screen colour of an account or event colour in the active theme; a colour outside the
/// account palette is returned unchanged.
pub fn tone(color: u32) -> u32 {
    let dark = p().dark;

    TONES
        .iter()
        .find(|(palette, _, _)| *palette == color)
        .map(|(_, light, night)| {
            let [lightness, chroma, hue] = if dark { *night } else { *light };

            oklch(lightness, chroma, hue)
        })
        .unwrap_or(color)
}

/// Blends `color` into `base` by `amount` (0..=1). Event blocks mix their colour at 22 % (26 % on
/// dark) into the background with a 1 px ring at 45 %.
pub fn mix(color: u32, base: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((color >> shift) & 0xff) as f32;
        let b = ((base >> shift) & 0xff) as f32;

        (a * amount + b * (1.0 - amount)).round() as u32
    };

    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Fill of an event block or chip: the colour at 26 % into the background, as on the boards.
pub fn event_fill(color: u32) -> u32 {
    let palette = p();

    mix(tone(color), palette.background, 0.26)
}

/// Fill of the selected (or Ctrl+selected) event block: a stronger tint, with no outline.
pub fn event_fill_selected(color: u32) -> u32 {
    mix(tone(color), p().background, 0.44)
}

/// Fill of the draft block of a new event: a soft tint, quieter than a saved event.
pub fn event_fill_draft(color: u32) -> u32 {
    mix(tone(color), p().background, 0.16)
}

/// The 1 px ring of an event block: the colour at 45 % into the background.
pub fn event_ring(color: u32) -> u32 {
    mix(tone(color), p().background, 0.45)
}

#[cfg(test)]
mod tests {
    use super::{Palette, TONES, event_fill, event_ring, mix, oklch, tone};

    #[test]
    fn a_settings_note_stays_within_a_few_percent_of_the_card_fill_in_both_themes() {
        for palette in [Palette::dark(), Palette::light()] {
            let (note, card) = (palette.note_fill(), palette.sidebar);
            for shift in [0, 8, 16] {
                let difference =
                    (((note >> shift) & 0xff) as i32 - ((card >> shift) & 0xff) as i32).abs();
                assert!(
                    difference <= 8,
                    "dark {}: {note:06x} vs {card:06x}",
                    palette.dark
                );
            }
        }
    }

    #[test]
    fn oklch_extremes_convert_to_white_and_black() {
        assert_eq!(oklch(1.0, 0.0, 0.0), 0xffffff);
        assert_eq!(oklch(0.0, 0.0, 0.0), 0x000000);
    }

    #[test]
    fn the_primary_is_the_inverse_of_the_theme_and_never_the_blue() {
        let (dark, light) = (Palette::dark(), Palette::light());
        let channel = |value: u32| value & 0xff;

        assert!(channel(dark.primary) > 0xf0 && channel(dark.on_primary) < 0x30);
        assert!(channel(light.primary) < 0x30 && channel(light.on_primary) > 0xf0);
        assert_ne!(dark.primary, dark.accent);
        assert_ne!(light.primary, light.accent);
    }

    #[test]
    fn dark_surfaces_are_charcoal_and_text_contrasts_with_them() {
        let dark = Palette::dark();
        let channel = |value: u32| value & 0xff;

        assert_eq!(dark.background, 0x191919);
        assert_eq!(dark.sidebar, 0x202020);
        assert!(channel(dark.foreground) > 0xc0);
        assert!(channel(Palette::light().foreground) < 0x50);
    }

    #[test]
    fn sidebar_selection_is_stronger_than_hover_in_both_themes() {
        let channel = |value: u32| value & 0xff;

        for palette in [Palette::light(), Palette::dark()] {
            assert!(
                (channel(palette.sidebar_selected) as i32 - channel(palette.sidebar) as i32).abs()
                    > (channel(palette.sidebar_hover) as i32 - channel(palette.sidebar) as i32)
                        .abs(),
                "selected is stronger than hover"
            );
        }
    }

    #[test]
    fn today_and_destructive_are_red_and_the_primary_stays_neutral() {
        for palette in [Palette::light(), Palette::dark()] {
            let (red, green) = (palette.today >> 16, (palette.today >> 8) & 0xff);
            assert!(red > green + 0x50, "today is red");
            assert!(palette.destructive >> 16 > (palette.destructive >> 8) & 0xff);
            assert_eq!(palette.primary & 0xff, (palette.primary >> 8) & 0xff);
        }
    }

    #[test]
    fn graphite_is_a_readable_mid_grey_in_both_themes() {
        fn luminance(rgb: u32) -> f32 {
            let channel = |shift: u32| {
                let value = ((rgb >> shift) & 0xff) as f32 / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        let contrast = |first: u32, second: u32| {
            let (a, b) = (luminance(first), luminance(second));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let graphite = 0xe1e1e1;
        for (name, palette, night) in [
            ("light", Palette::light(), false),
            ("dark", Palette::dark(), true),
        ] {
            let [lightness, chroma, hue] = TONES
                .iter()
                .find(|(color, _, _)| *color == graphite)
                .map(|(_, light, dark)| if night { *dark } else { *light })
                .expect("graphite has a tone");
            let shown = oklch(lightness, chroma, hue);
            assert!(
                contrast(shown, palette.background) >= 3.0,
                "{name}: {shown:06x} on {:06x}",
                palette.background
            );
        }
        assert!(
            contrast(graphite, Palette::light().background) < 1.5,
            "the raw colour is what vanishes on light"
        );
    }

    #[test]
    fn palette_colours_take_the_theme_tone_and_others_stay() {
        assert_ne!(tone(0x51a2ff), 0x51a2ff);
        assert_eq!(tone(0x123456), 0x123456);
    }

    #[test]
    fn mixing_moves_the_colour_toward_the_base() {
        assert_eq!(mix(0xffffff, 0x000000, 0.0), 0x000000);
        assert_eq!(mix(0xffffff, 0x000000, 1.0), 0xffffff);
        assert_eq!(mix(0xff0000, 0x000000, 0.5), 0x800000);
    }

    #[test]
    fn an_event_ring_is_stronger_than_its_fill() {
        let channel = |value: u32| (value & 0xff) as i32;
        let background = super::p().background as i32 & 0xff;

        assert!(
            (channel(event_ring(0x51a2ff)) - background).abs()
                > (channel(event_fill(0x51a2ff)) - background).abs()
        );
    }
}
