//! Labels the list and reader derive from metadata: relative dates and sender tiles.

use chrono::{DateTime, Datelike, Duration, TimeZone, Utc};

/// `10:42` today, `Yesterday`, `Oct 21` this year, `Oct 21, 2025` earlier. `now` and the message
/// time are compared in the same zone, passed in as `zone`.
pub fn received_label<Zone: TimeZone>(
    received: DateTime<Utc>,
    now: DateTime<Utc>,
    zone: &Zone,
) -> String
where
    Zone::Offset: std::fmt::Display,
{
    let received = received.with_timezone(zone);
    let now = now.with_timezone(zone);
    let today = now.date_naive();
    let day = received.date_naive();
    if day == today {
        received.format("%H:%M").to_string()
    } else if day == today - Duration::days(1) {
        "Yesterday".to_owned()
    } else if day.year() == today.year() {
        received.format("%b %-d").to_string()
    } else {
        received.format("%b %-d, %Y").to_string()
    }
}

/// Placeholder for a sender icon: no network fetch of sender images in 1a (zero outbound
/// requests), so a tile with the first letter and a colour derived from the name stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SenderTile {
    pub color: u32,
    pub letter: char,
}

const TILE_COLORS: [u32; 8] = [
    0x6d5bd0, 0x1f6feb, 0xd9643a, 0x2f9e6e, 0xb2488f, 0xe08a1e, 0x3b7ea1, 0x4b5563,
];

pub fn sender_tile(name: &str) -> SenderTile {
    let letter = name
        .chars()
        .find(|character| character.is_alphanumeric())
        .map(|character| character.to_uppercase().next().unwrap_or(character))
        .unwrap_or('?');
    let hash = name.bytes().fold(5381u32, |hash, byte| {
        hash.wrapping_mul(33).wrapping_add(u32::from(byte))
    });

    SenderTile {
        color: TILE_COLORS[hash as usize % TILE_COLORS.len()],
        letter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn at(day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, day, hour, 42, 0).unwrap()
    }

    #[test]
    fn dates_are_relative_to_today() {
        let now = at(23, 12);

        assert_eq!(received_label(at(23, 10), now, &Utc), "10:42");
        assert_eq!(received_label(at(22, 20), now, &Utc), "Yesterday");
        assert_eq!(received_label(at(3, 9), now, &Utc), "Oct 3");
        let last_year = Utc.with_ymd_and_hms(2025, 10, 3, 9, 0, 0).unwrap();
        assert_eq!(received_label(last_year, now, &Utc), "Oct 3, 2025");
    }

    #[test]
    fn a_sender_always_gets_the_same_tile() {
        assert_eq!(sender_tile("Rina Putri"), sender_tile("Rina Putri"));
        assert_eq!(sender_tile("rina").letter, 'R');
        assert_eq!(sender_tile("").letter, '?');
    }
}
