//! Bundled Geist fonts (SIL Open Font License, text in `assets/fonts/OFL.txt`).
//!
//! Static Latin subsets: Geist 400, 500, 600 and 400 italic, Geist Mono 400 and 500. Static
//! files are bundled instead of the variable font so DirectWrite picks each weight by name.
//! `scripts/subset-fonts.py` regenerates them. Other scripts fall back to system fonts.

use gpui_kit::*;
use std::borrow::Cow;

/// Family name of the sans face used for all UI text.
pub const SANS: &str = "Geist";

/// Family name of the mono face used for shortcuts and micro-labels.
pub const MONO: &str = "Geist Mono";

const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../../../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../../../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../../../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/Geist-Italic.ttf"),
    include_bytes!("../../../assets/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/GeistMono-Medium.ttf"),
];

/// Registers the bundled fonts with the text system; call before the first window opens.
pub fn register(context: &mut App) {
    let fonts = FONT_FILES
        .iter()
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect();
    if let Err(error) = context.text_system().add_fonts(fonts) {
        tracing::warn!(action = "register_fonts", outcome = "failed", %error);
    }
}

#[cfg(test)]
mod tests {
    use super::{FONT_FILES, MONO, SANS};

    /// Reads the first `name` table record with `name_id` as UTF-16BE text.
    fn name_record(font: &[u8], name_id: u16) -> Option<String> {
        let be16 = |offset: usize| u16::from_be_bytes([font[offset], font[offset + 1]]) as usize;
        let table_count = be16(4);
        let name_table = (0..table_count)
            .map(|index| 12 + index * 16)
            .find(|record| &font[*record..*record + 4] == b"name")?;
        let table_offset =
            u32::from_be_bytes(font[name_table + 8..name_table + 12].try_into().ok()?) as usize;
        let record_count = be16(table_offset + 2);
        let strings_offset = table_offset + be16(table_offset + 4);
        (0..record_count)
            .map(|index| table_offset + 6 + index * 12)
            .find(|record| be16(record + 6) == name_id as usize && be16(*record) == 3)
            .map(|record| {
                let start = strings_offset + be16(record + 10);
                let units: Vec<u16> = font[start..start + be16(record + 8)]
                    .chunks(2)
                    .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            })
    }

    /// Typographic family (id 16) when present, else the legacy family (id 1).
    fn family(font: &[u8]) -> String {
        name_record(font, 16)
            .or_else(|| name_record(font, 1))
            .expect("font has a family name")
    }

    #[test]
    fn bundled_fonts_expose_the_theme_family_names() {
        let families: Vec<String> = FONT_FILES.iter().map(|font| family(font)).collect();
        assert_eq!(families.iter().filter(|name| *name == SANS).count(), 4);
        assert_eq!(families.iter().filter(|name| *name == MONO).count(), 2);
    }
}
