//! Header and charset handling for incoming Gmail messages (RFC 2047 words, address lists) and the
//! header encoding for outgoing ones. Pure functions on text; no I/O.

use base64::{Engine, engine::general_purpose::STANDARD};

/// Decodes bytes in the charsets mail still uses in practice. UTF-8, ASCII, ISO-8859-1 and
/// windows-1252 are exact; every other charset is read as UTF-8 with replacement characters rather
/// than guessed.
pub fn decode_charset(bytes: &[u8], charset: &str) -> String {
    match charset
        .trim()
        .trim_matches('"')
        .to_ascii_lowercase()
        .as_str()
    {
        "iso-8859-1" | "latin1" | "l1" => bytes.iter().map(|byte| char::from(*byte)).collect(),
        "windows-1252" | "cp1252" | "iso-8859-15" => {
            bytes.iter().map(|byte| windows_1252(*byte)).collect()
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn windows_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}',
        '\u{8f}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}',
        '\u{178}',
    ];

    match byte {
        0x80..=0x9f => HIGH[usize::from(byte - 0x80)],
        other => char::from(other),
    }
}

/// Unfolds a header value and decodes its RFC 2047 encoded words (`=?UTF-8?B?...?=`).
pub fn decode_header(value: &str) -> String {
    let unfolded = value.replace("\r\n", "").replace(['\r', '\n'], "");
    let mut output = String::new();
    let mut rest = unfolded.as_str();
    // Whitespace between two encoded words is not part of the text.
    let mut after_word = false;

    while let Some(start) = rest.find("=?") {
        let (before, candidate) = rest.split_at(start);
        match parse_encoded_word(candidate) {
            Some((decoded, length)) => {
                if !(after_word && before.trim().is_empty()) {
                    output.push_str(before);
                }
                output.push_str(&decoded);
                rest = &candidate[length..];
                after_word = true;
            }
            None => {
                output.push_str(before);
                output.push_str("=?");
                rest = &candidate[2..];
                after_word = false;
            }
        }
    }
    output.push_str(rest);

    output
}

/// `=?charset?encoding?text?=` at the start of `input`: the decoded text and the bytes used.
fn parse_encoded_word(input: &str) -> Option<(String, usize)> {
    let body = input.strip_prefix("=?")?;
    let (charset, body) = body.split_once('?')?;
    let (encoding, body) = body.split_once('?')?;
    let (text, _) = body.split_once("?=")?;
    if text.contains(char::is_whitespace) || charset.is_empty() {
        return None;
    }
    // RFC 2231 allows `charset*language`.
    let charset = charset.split('*').next().unwrap_or(charset);
    let bytes = match encoding {
        "B" | "b" => STANDARD.decode(text).ok()?,
        "Q" | "q" => decode_q(text)?,
        _ => return None,
    };
    let length = 2 + charset.len() + 1 + encoding.len() + 1 + text.len() + 2;

    Some((decode_charset(&bytes, charset), length))
}

fn decode_q(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'_' => output.push(b' '),
            b'=' => {
                let pair = bytes.get(index + 1..index + 3)?;
                let value = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
                output.push(value);
                index += 2;
            }
            other => output.push(other),
        }
        index += 1;
    }

    Some(output)
}

/// The first mailbox of an address header as `(display name, address)`. The name may be empty.
pub fn parse_address(value: &str) -> (String, String) {
    let decoded = decode_header(value);
    let first = split_addresses(&decoded).into_iter().next();
    let Some(first) = first else {
        return (String::new(), String::new());
    };

    match (first.rfind('<'), first.rfind('>')) {
        (Some(open), Some(close)) if open < close => {
            let address = first[open + 1..close].trim().to_owned();
            let name = unquote(first[..open].trim());

            (name, address)
        }
        _ => (String::new(), first.trim().to_owned()),
    }
}

/// Splits an address list at commas that are outside quotes and angle brackets.
pub fn split_addresses(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut current, mut quoted, mut escaped, mut angle) = (String::new(), false, false, false);
    for character in value.chars() {
        match character {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' if !quoted && !angle => {
                if !current.trim().is_empty() {
                    parts.push(current.trim().to_owned());
                }
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_owned());
    }

    parts
}

fn unquote(value: &str) -> String {
    let inner = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value);
    let mut output = String::new();
    let mut escaped = false;
    for character in inner.chars() {
        if escaped || character != '\\' {
            output.push(character);
            escaped = false;
        } else {
            escaped = true;
        }
    }

    output.trim().to_owned()
}

/// Why an outgoing header or address cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// A line break, angle bracket, quote or missing `@` in an address.
    InvalidAddress,
    /// A control character that would end the header line early.
    InvalidText,
}

/// Header text for a subject or display name: plain ASCII passes through, anything else becomes
/// RFC 2047 UTF-8 base64 words of at most 75 characters, joined with a folding space.
pub fn encode_header_text(value: &str) -> Result<String, HeaderError> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(HeaderError::InvalidText);
    }
    if value.is_ascii() {
        return Ok(value.to_owned());
    }

    // 45 source bytes become 60 base64 characters: `=?UTF-8?B?` + 60 + `?=` is 72.
    const CHUNK_BYTES: usize = 45;
    let mut words = Vec::new();
    let mut chunk = String::new();
    for character in value.chars() {
        if chunk.len() + character.len_utf8() > CHUNK_BYTES {
            words.push(std::mem::take(&mut chunk));
        }
        chunk.push(character);
    }
    if !chunk.is_empty() {
        words.push(chunk);
    }

    Ok(words
        .iter()
        .map(|word| format!("=?UTF-8?B?{}?=", STANDARD.encode(word.as_bytes())))
        .collect::<Vec<_>>()
        .join("\r\n "))
}

/// `address`, or `Name <address>` with the name quoted or encoded as needed.
pub fn encode_mailbox(name: &str, address: &str) -> Result<String, HeaderError> {
    let address = address.trim();
    let valid = address.contains('@')
        && !address.contains(|character: char| {
            character.is_whitespace()
                || character.is_control()
                || matches!(character, '<' | '>' | '"' | ',' | ';' | '(' | ')')
        });
    if !valid || address.starts_with('@') || address.ends_with('@') {
        return Err(HeaderError::InvalidAddress);
    }
    let name = name.trim();
    if name.is_empty() {
        return Ok(address.to_owned());
    }
    if name.contains(['\r', '\n', '\0']) {
        return Err(HeaderError::InvalidText);
    }
    if !name.is_ascii() {
        return Ok(format!("{} <{address}>", encode_header_text(name)?));
    }
    let plain = name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == ' ');
    if plain {
        return Ok(format!("{name} <{address}>"));
    }
    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");

    Ok(format!("\"{escaped}\" <{address}>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_words_decode_in_both_encodings_and_join_without_the_gap() {
        assert_eq!(decode_header("=?UTF-8?B?SGFsbG8gV2VsdA==?="), "Hallo Welt");
        assert_eq!(
            decode_header("=?utf-8?Q?Caf=C3=A9_au_lait?="),
            "Café au lait"
        );
        assert_eq!(
            decode_header("=?UTF-8?B?SGFs?= =?UTF-8?B?bG8=?= plain"),
            "Hallo plain"
        );
        assert_eq!(decode_header("=?ISO-8859-1?Q?J=F6rg?="), "Jörg");
        assert_eq!(decode_header("Re: =?bogus"), "Re: =?bogus");
        assert_eq!(decode_header("line one\r\n line two"), "line one line two");
    }

    #[test]
    fn addresses_split_outside_quotes_and_keep_the_first_mailbox() {
        assert_eq!(
            parse_address("\"Doe, Jane\" <jane@example.com>, Bob <bob@example.com>"),
            ("Doe, Jane".into(), "jane@example.com".into())
        );
        assert_eq!(
            parse_address("plain@example.com"),
            (String::new(), "plain@example.com".into())
        );
        assert_eq!(
            parse_address("=?UTF-8?Q?Andr=C3=A9?= <a@example.com>"),
            ("André".into(), "a@example.com".into())
        );
        assert_eq!(parse_address(""), (String::new(), String::new()));
        assert_eq!(split_addresses("a@x.com, \"B, C\" <b@x.com>").len(), 2);
    }

    #[test]
    fn non_ascii_header_text_becomes_short_encoded_words() {
        assert_eq!(encode_header_text("Hello").unwrap(), "Hello");

        let encoded = encode_header_text(&"é".repeat(60)).unwrap();
        assert!(encoded.starts_with("=?UTF-8?B?"));
        assert!(encoded.split("\r\n ").all(|word| word.len() <= 75));
        assert_eq!(decode_header(&encoded), "é".repeat(60));
        assert_eq!(
            encode_header_text("a\r\nBcc: x@y.com"),
            Err(HeaderError::InvalidText)
        );
    }

    #[test]
    fn mailboxes_are_quoted_or_encoded_and_injection_is_refused() {
        assert_eq!(encode_mailbox("", "a@x.com").unwrap(), "a@x.com");
        assert_eq!(
            encode_mailbox("Jane Doe", "a@x.com").unwrap(),
            "Jane Doe <a@x.com>"
        );
        assert_eq!(
            encode_mailbox("Doe, \"J\"", "a@x.com").unwrap(),
            "\"Doe, \\\"J\\\"\" <a@x.com>"
        );
        assert!(
            encode_mailbox("André", "a@x.com")
                .unwrap()
                .starts_with("=?UTF-8?B?")
        );
        for bad in [
            "a@x.com\r\nBcc: b@x.com",
            "no-at",
            "a b@x.com",
            "<a@x.com>",
            "@x.com",
        ] {
            assert_eq!(
                encode_mailbox("", bad),
                Err(HeaderError::InvalidAddress),
                "{bad}"
            );
        }
    }

    #[test]
    fn latin_and_windows_charsets_decode_exactly() {
        assert_eq!(
            decode_charset(&[0x4a, 0xf6, 0x72, 0x67], "iso-8859-1"),
            "Jörg"
        );
        assert_eq!(
            decode_charset(&[0x93, 0x68, 0x69, 0x94], "windows-1252"),
            "“hi”"
        );
        assert_eq!(decode_charset("é".as_bytes(), "utf-8"), "é");
    }
}
