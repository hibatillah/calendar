//! Google's event colour palette and the hex helpers the colour writes need. Pure data.

/// One entry of Google's `event` colour set; `color_id` is the value of an event's `colorId`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventColor {
    pub color_id: &'static str,
    pub name: &'static str,
    pub rgb: u32,
}

/// The eleven event colours Google offers, in `colorId` order. The values are Google's documented
/// defaults and were not read from the live `colors.get` answer.
pub const EVENT_COLORS: [EventColor; 11] = [
    EventColor {
        color_id: "1",
        name: "Lavender",
        rgb: 0xa4bdfc,
    },
    EventColor {
        color_id: "2",
        name: "Sage",
        rgb: 0x7ae7bf,
    },
    EventColor {
        color_id: "3",
        name: "Grape",
        rgb: 0xdbadff,
    },
    EventColor {
        color_id: "4",
        name: "Flamingo",
        rgb: 0xff887c,
    },
    EventColor {
        color_id: "5",
        name: "Banana",
        rgb: 0xfbd75b,
    },
    EventColor {
        color_id: "6",
        name: "Tangerine",
        rgb: 0xffb878,
    },
    EventColor {
        color_id: "7",
        name: "Peacock",
        rgb: 0x46d6db,
    },
    EventColor {
        color_id: "8",
        name: "Graphite",
        rgb: 0xe1e1e1,
    },
    EventColor {
        color_id: "9",
        name: "Blueberry",
        rgb: 0x5484ed,
    },
    EventColor {
        color_id: "10",
        name: "Basil",
        rgb: 0x51b749,
    },
    EventColor {
        color_id: "11",
        name: "Tomato",
        rgb: 0xdc2127,
    },
];

/// The palette entry for an event's `colorId`; `None` for an id Google may add later.
pub fn event_color(color_id: &str) -> Option<&'static EventColor> {
    EVENT_COLORS.iter().find(|color| color.color_id == color_id)
}

/// `0x0088aa` as `#0088aa`.
pub fn hex_color(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0xffffff)
}

/// `#0088aa` (or `0088aa`) as `0x0088aa`; `None` for anything that is not six hex digits.
pub fn parse_hex_color(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() != 6
        || !digits
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return None;
    }

    u32::from_str_radix(digits, 16).ok()
}

/// Black or white, whichever reads better on `rgb` (WCAG relative luminance, threshold 0.179).
pub fn readable_foreground(rgb: u32) -> u32 {
    let channel = |shift: u32| {
        let value = f64::from((rgb >> shift) & 0xff) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0);

    if luminance > 0.179 {
        0x000000
    } else {
        0xffffff
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_has_eleven_unique_ids_in_order() {
        for (index, color) in EVENT_COLORS.iter().enumerate() {
            assert_eq!(color.color_id, (index + 1).to_string());
        }
        assert_eq!(event_color("11").map(|color| color.name), Some("Tomato"));
        assert!(event_color("0").is_none() && event_color("12").is_none());
        assert!(event_color("").is_none());
    }

    #[test]
    fn hex_round_trips_and_rejects_everything_else() {
        assert_eq!(hex_color(0x0088aa), "#0088aa");
        assert_eq!(hex_color(0), "#000000");
        assert_eq!(parse_hex_color("#0088AA"), Some(0x0088aa));
        assert_eq!(parse_hex_color(" 0088aa "), Some(0x0088aa));
        for bad in ["", "#fff", "#12345", "#1234567", "#gggggg", "##000000"] {
            assert_eq!(parse_hex_color(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_foreground_contrasts_with_light_and_dark_backgrounds() {
        assert_eq!(readable_foreground(0xffffff), 0x000000);
        assert_eq!(readable_foreground(0xfbd75b), 0x000000);
        assert_eq!(readable_foreground(0x000000), 0xffffff);
        assert_eq!(readable_foreground(0xdc2127), 0xffffff);
    }
}
