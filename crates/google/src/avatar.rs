//! Profile photos. The picture URL comes from the OpenID userinfo answer; the image itself is a
//! public Google-hosted file, fetched without any credential and only from a Google image host.

use crate::{Error, Google, check};
use std::time::Duration;

/// The edge, in pixels, that is asked for: twice the largest size the UI draws at.
pub const AVATAR_PIXELS: u32 = 128;
/// A larger answer is refused; a 128 px photo is a few kilobytes.
pub const MAX_AVATAR_BYTES: u64 = 256 * 1024;
/// A picture wider or taller than this is refused, whatever its byte size: the UI decodes the whole
/// image, and a small file can still expand to a very large bitmap.
pub const MAX_AVATAR_PIXELS: u32 = 1024;
/// How long one avatar request may take in all. Short, because it runs on the thread that also
/// writes events.
pub(crate) const AVATAR_TIMEOUT: Duration = Duration::from_secs(8);
const GOOGLE_IMAGE_HOST_SUFFIX: &str = ".googleusercontent.com";

/// The picture formats the UI can decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl ImageFormat {
    /// Recognises a format by its leading bytes; anything else (an HTML error page, an SVG) is
    /// `None`, so only a real raster picture is ever stored or handed to the UI.
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some(Self::Png),
            [0xFF, 0xD8, 0xFF, ..] => Some(Self::Jpeg),
            [b'G', b'I', b'F', b'8', ..] => Some(Self::Gif),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::Webp),
            _ => None,
        }
    }
}

impl ImageFormat {
    /// The pixel width and height from the file's own header, without decoding the picture.
    /// `None` when the header is truncated or malformed, so such a body is never accepted.
    pub fn pixel_size(self, bytes: &[u8]) -> Option<(u32, u32)> {
        match self {
            Self::Png => png_size(bytes),
            Self::Gif => gif_size(bytes),
            Self::Jpeg => jpeg_size(bytes),
            Self::Webp => webp_size(bytes),
        }
    }
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    let pair = bytes.get(at..at + 2)?;

    Some(u32::from(u16::from_be_bytes([pair[0], pair[1]])))
}

fn le16(bytes: &[u8], at: usize) -> Option<u32> {
    let pair = bytes.get(at..at + 2)?;

    Some(u32::from(u16::from_le_bytes([pair[0], pair[1]])))
}

fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    // Signature, then the IHDR chunk: length, "IHDR", width and height as big-endian u32.
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);

    Some((width, height))
}

fn gif_size(bytes: &[u8]) -> Option<(u32, u32)> {
    Some((le16(bytes, 6)?, le16(bytes, 8)?))
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        // Any number of 0xFF bytes may pad a marker.
        while *bytes.get(at + 1)? == 0xFF {
            at += 1;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            // Markers without a length: restart markers and the temporary one.
            0x01 | 0xD0..=0xD7 => at += 2,
            // The picture's data starts, or it ends, with no frame header seen.
            0xD8..=0xDA => return None,
            _ => {
                let length = be16(bytes, at + 2)? as usize;
                let is_frame =
                    (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker);
                if is_frame {
                    return Some((be16(bytes, at + 7)?, be16(bytes, at + 5)?));
                }
                if length < 2 {
                    return None;
                }
                at += 2 + length;
            }
        }
    }
}

fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    match bytes.get(12..16)? {
        // Lossy: a three-byte frame tag, the start code 9d 01 2a, then 14-bit sizes.
        b"VP8 " => {
            if bytes.get(23..26)? != [0x9D, 0x01, 0x2A] {
                return None;
            }
            Some((le16(bytes, 26)? & 0x3FFF, le16(bytes, 28)? & 0x3FFF))
        }
        // Lossless: a signature byte, then two 14-bit sizes stored minus one.
        b"VP8L" => {
            if *bytes.get(20)? != 0x2F {
                return None;
            }
            let packed = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);

            Some(((packed & 0x3FFF) + 1, ((packed >> 14) & 0x3FFF) + 1))
        }
        // Extended: the canvas size as 24-bit little-endian values stored minus one.
        b"VP8X" => {
            let canvas = |at: usize| -> Option<u32> {
                let triple = bytes.get(at..at + 3)?;

                Some(u32::from_le_bytes([triple[0], triple[1], triple[2], 0]) + 1)
            };

            Some((canvas(24)?, canvas(27)?))
        }
        _ => None,
    }
}

/// A downloaded profile photo.
pub struct AvatarImage {
    pub format: ImageFormat,
    pub bytes: Vec<u8>,
}

/// Whether a picture URL is one this client may request: `https` on a `*.googleusercontent.com`
/// host, with no user info, port or odd characters in the authority.
pub(crate) fn is_google_image_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_characters = authority
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '.' || character == '-');

    host_characters
        && authority.len() > GOOGLE_IMAGE_HOST_SUFFIX.len()
        && authority
            .to_ascii_lowercase()
            .ends_with(GOOGLE_IMAGE_HOST_SUFFIX)
}

/// The URL with the size Brief draws at (`=s128-c`: a square crop). A Google profile photo URL
/// ends in `=s96-c` style options or none at all; a URL with a query, a fragment or a file
/// extension in its last segment (an older layout that carries the size elsewhere) stays as it is.
pub fn sized_avatar_url(url: &str) -> String {
    if url.contains(['?', '#']) {
        return url.to_owned();
    }
    let Some((directory, last_segment)) = url.rsplit_once('/') else {
        return url.to_owned();
    };
    let size = format!("=s{AVATAR_PIXELS}-c");

    match last_segment.split_once('=') {
        Some((name, _)) => format!("{directory}/{name}{size}"),
        None if !last_segment.is_empty() && !last_segment.contains('.') => format!("{url}{size}"),
        None => url.to_owned(),
    }
}

impl Google {
    /// Downloads an account's profile photo from `picture_url` (as stored from userinfo, without a
    /// size). The request carries no `Authorization` header: the image is public, and it goes to
    /// a different host than the APIs. A URL outside Google's image hosts, a failed request, an
    /// answer over [`MAX_AVATAR_BYTES`], a body that is not a PNG, JPEG, GIF or WebP, a header that
    /// cannot be read and a picture wider or taller than [`MAX_AVATAR_PIXELS`] are errors, never
    /// an empty picture. The whole request is bounded by [`AVATAR_TIMEOUT`].
    pub fn download_avatar(&self, picture_url: &str) -> Result<AvatarImage, Error> {
        if !self.endpoints.allows_avatar_url(picture_url) {
            return Err(Error::InvalidResponse);
        }

        let mut response = check(
            self.agent
                .get(&sized_avatar_url(picture_url))
                .config()
                .timeout_global(Some(self.avatar_timeout))
                .build()
                .call(),
        )?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_AVATAR_BYTES)
            .read_to_vec()
            .map_err(|_| Error::InvalidResponse)?;
        let format = ImageFormat::sniff(&bytes).ok_or(Error::InvalidResponse)?;
        let (width, height) = format.pixel_size(&bytes).ok_or(Error::InvalidResponse)?;
        if width == 0 || height == 0 || width > MAX_AVATAR_PIXELS || height > MAX_AVATAR_PIXELS {
            return Err(Error::InvalidResponse);
        }

        Ok(AvatarImage { format, bytes })
    }
}

/// For tests, here and in dependants (`test-support`): the smallest PNG header that reads as
/// `width` x `height`. It is not a decodable picture.
#[cfg(any(test, feature = "test-support"))]
pub fn test_png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);

    bytes
}
