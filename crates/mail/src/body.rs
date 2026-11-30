//! Turns a message body into the reader's block model. HTML is read by a small tolerant scanner and
//! reduced to text, bold, italic, links, bullets and quotes; everything else (styles, scripts,
//! forms, frames, tracking markup) is dropped. A remote image becomes [`Block::BlockedImage`] and is
//! never fetched, so no raw HTML ever reaches the screen.

use crate::{Block, Span};

/// Upper bound on the text kept from one message, so a hostile body cannot grow the cache or the
/// reader without limit.
const MAX_CHARACTERS: usize = 120_000;
const MAX_BLOCKS: usize = 1_500;
/// HTML beyond this many bytes is ignored: the scanner's work is bounded by the input it reads.
const MAX_INPUT_BYTES: usize = 1024 * 1024;
/// The longest tag read (an inline `data:` image can be tens of kilobytes). A longer one is text.
const MAX_TAG_BYTES: usize = 64 * 1024;
/// How many tags that look like tags but never close are scanned. Each costs up to
/// `MAX_TAG_BYTES`, so this bounds the total work on hostile input such as `<a <a <a ...`.
const MAX_UNCLOSED_TAGS: usize = 64;
/// Entity names are short; `&` without a `;` close by is plain text.
const MAX_ENTITY_BYTES: usize = 12;

/// Plain text: blank lines separate paragraphs, `>` lines are quotes, `- ` and `* ` lines are bullets.
pub fn blocks_from_plain(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut quote: Vec<String> = Vec::new();
    let mut bullets: Vec<String> = Vec::new();
    let mut characters = 0;

    let flush = |blocks: &mut Vec<Block>,
                 paragraph: &mut Vec<&str>,
                 quote: &mut Vec<String>,
                 bullets: &mut Vec<String>| {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(vec![Span::Text(paragraph.join("\n"))]));
            paragraph.clear();
        }
        if !quote.is_empty() {
            blocks.push(Block::Quote(quote.join("\n")));
            quote.clear();
        }
        if !bullets.is_empty() {
            blocks.push(Block::Bullets(std::mem::take(bullets)));
        }
    };

    for line in text.lines() {
        let line = truncate(line, MAX_CHARACTERS);
        characters += line.len() + 1;
        if characters > MAX_CHARACTERS || blocks.len() >= MAX_BLOCKS {
            break;
        }
        let trimmed = line.trim_end();
        let content = trimmed.trim_start();

        if content.is_empty() {
            flush(&mut blocks, &mut paragraph, &mut quote, &mut bullets);
        } else if let Some(quoted) = content.strip_prefix('>') {
            if !paragraph.is_empty() || !bullets.is_empty() {
                flush(&mut blocks, &mut paragraph, &mut quote, &mut bullets);
            }
            quote.push(quoted.trim_start_matches(['>', ' ']).to_owned());
        } else if let Some(item) = content
            .strip_prefix("- ")
            .or_else(|| content.strip_prefix("* "))
            .or_else(|| content.strip_prefix("\u{2022} "))
        {
            if !paragraph.is_empty() || !quote.is_empty() {
                flush(&mut blocks, &mut paragraph, &mut quote, &mut bullets);
            }
            bullets.push(item.trim().to_owned());
        } else {
            if !quote.is_empty() || !bullets.is_empty() {
                flush(&mut blocks, &mut paragraph, &mut quote, &mut bullets);
            }
            paragraph.push(trimmed);
        }
    }
    flush(&mut blocks, &mut paragraph, &mut quote, &mut bullets);

    blocks
}

/// Tags whose content is never shown.
const HIDDEN: [&str; 9] = [
    "script", "style", "head", "title", "template", "iframe", "object", "svg", "noscript",
];
/// Tags that end the current paragraph.
const BREAKING: [&str; 18] = [
    "p", "div", "section", "article", "header", "footer", "main", "aside", "nav", "table", "tr",
    "ul", "ol", "h1", "h2", "h3", "h4", "h5",
];

pub fn blocks_from_html(html: &str) -> Vec<Block> {
    let mut reader = Reader::default();
    let mut rest = truncate(html, MAX_INPUT_BYTES);
    let mut unclosed_budget = MAX_UNCLOSED_TAGS;

    while !rest.is_empty() && !reader.full() {
        let Some(open) = rest.find('<') else {
            reader.text(rest);
            break;
        };
        reader.text(&rest[..open]);
        rest = &rest[open..];

        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->").map_or("", |(_, tail)| tail);
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.split_once('>').map_or("", |(_, tail)| tail);
        } else if let Some((tag, consumed)) = read_tag(rest, &mut unclosed_budget) {
            reader.tag(&tag);
            rest = &rest[consumed..];
        } else {
            // A lone `<` that starts no tag, or a tag that never closes, is text.
            reader.text("<");
            rest = &rest[1..];
        }
    }

    reader.finish()
}

/// The tag at the start of `rest` and how many bytes it takes. Only text that starts like a tag
/// (`<name` or `</name`) is scanned, at most `MAX_TAG_BYTES` of it, and only `budget` unclosed ones
/// are ever tried, so no input makes the scan quadratic.
fn read_tag(rest: &str, budget: &mut usize) -> Option<(Tag, usize)> {
    let starts_like_a_tag = rest[1..]
        .trim_start_matches('/')
        .starts_with(|character: char| character.is_ascii_alphabetic());
    if !starts_like_a_tag || *budget == 0 {
        return None;
    }
    let window = truncate(rest, MAX_TAG_BYTES);
    match parse_tag(window) {
        Some((tag, tail)) => Some((tag, window.len() - tail.len())),
        None => {
            *budget -= 1;

            None
        }
    }
}

struct Tag {
    name: String,
    closing: bool,
    attributes: Vec<(String, String)>,
}

impl Tag {
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Reads `<name attributes>` at the start of `input`; `None` when it is not a tag.
fn parse_tag(input: &str) -> Option<(Tag, &str)> {
    let body = input.strip_prefix('<')?;
    let (closing, body) = body
        .strip_prefix('/')
        .map_or((false, body), |rest| (true, rest));
    let name_length = body
        .find(|character: char| !(character.is_ascii_alphanumeric() || character == '-'))
        .unwrap_or(body.len());
    if name_length == 0 {
        return None;
    }
    let name = body[..name_length].to_ascii_lowercase();
    let mut rest = &body[name_length..];
    let mut attributes = Vec::new();

    loop {
        rest = rest
            .trim_start_matches(|character: char| character.is_whitespace() || character == '/');
        if let Some(tail) = rest.strip_prefix('>') {
            return Some((
                Tag {
                    name,
                    closing,
                    attributes,
                },
                tail,
            ));
        }
        if rest.is_empty() {
            return None;
        }
        let key_length = rest
            .find(|character: char| {
                character.is_whitespace() || matches!(character, '=' | '>' | '/')
            })
            .unwrap_or(rest.len());
        if key_length == 0 {
            rest = &rest[1..];
            continue;
        }
        let key = rest[..key_length].to_ascii_lowercase();
        rest = rest[key_length..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            if let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                let inner = &after[1..];
                let end = inner.find(quote)?;
                value = decode_entities(&inner[..end]);
                rest = &inner[end + 1..];
            } else {
                let end = after
                    .find(|character: char| character.is_whitespace() || character == '>')
                    .unwrap_or(after.len());
                value = decode_entities(&after[..end]);
                rest = &after[end..];
            }
        }
        attributes.push((key, value));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    Bold,
    Italic,
}

#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    spans: Vec<Span>,
    hidden_depth: usize,
    bold_depth: usize,
    italic_depth: usize,
    link: Option<(String, String)>,
    /// Text of the `<li>` being read, and the items gathered for the current list.
    item: Option<String>,
    items: Vec<String>,
    quote_depth: usize,
    quote: String,
    characters: usize,
}

impl Reader {
    fn full(&self) -> bool {
        self.characters >= MAX_CHARACTERS || self.blocks.len() >= MAX_BLOCKS
    }

    fn style(&self) -> Style {
        if self.bold_depth > 0 {
            Style::Bold
        } else if self.italic_depth > 0 {
            Style::Italic
        } else {
            Style::Plain
        }
    }

    fn text(&mut self, raw: &str) {
        let raw = truncate(raw, MAX_CHARACTERS.saturating_sub(self.characters));
        if self.hidden_depth > 0 || raw.is_empty() {
            return;
        }
        let decoded = decode_entities(raw);
        let target: &mut String = if let Some((_, text)) = self.link.as_mut() {
            text
        } else if let Some(item) = self.item.as_mut() {
            item
        } else if self.quote_depth > 0 {
            &mut self.quote
        } else {
            // Plain paragraph text goes through `push_span`, which merges equal styles.
            let collapsed = collapse(&decoded, self.last_is_space());
            self.characters += collapsed.len();
            let style = self.style();
            self.push_span(style, &collapsed);
            return;
        };
        let collapsed = collapse(&decoded, target.is_empty() || target.ends_with([' ', '\n']));
        self.characters += collapsed.len();
        target.push_str(&collapsed);
    }

    fn last_is_space(&self) -> bool {
        match self.spans.last() {
            Some(
                Span::Text(text) | Span::Bold(text) | Span::Italic(text) | Span::Link { text, .. },
            ) => text.ends_with([' ', '\n']),
            None => true,
        }
    }

    fn push_span(&mut self, style: Style, text: &str) {
        if text.is_empty() {
            return;
        }
        match (self.spans.last_mut(), style) {
            (Some(Span::Text(last)), Style::Plain)
            | (Some(Span::Bold(last)), Style::Bold)
            | (Some(Span::Italic(last)), Style::Italic) => last.push_str(text),
            _ => self.spans.push(match style {
                Style::Plain => Span::Text(text.to_owned()),
                Style::Bold => Span::Bold(text.to_owned()),
                Style::Italic => Span::Italic(text.to_owned()),
            }),
        }
    }

    fn tag(&mut self, tag: &Tag) {
        let name = tag.name.as_str();
        if HIDDEN.contains(&name) {
            if tag.closing {
                self.hidden_depth = self.hidden_depth.saturating_sub(1);
            } else {
                self.hidden_depth += 1;
            }
            return;
        }
        if self.hidden_depth > 0 {
            return;
        }

        match (name, tag.closing) {
            ("br", _) => self.line_break(),
            ("b" | "strong", false) => self.bold_depth += 1,
            ("b" | "strong", true) => self.bold_depth = self.bold_depth.saturating_sub(1),
            ("i" | "em", false) => self.italic_depth += 1,
            ("i" | "em", true) => self.italic_depth = self.italic_depth.saturating_sub(1),
            ("a", false) => {
                self.close_link();
                self.link = Some((
                    tag.attribute("href").unwrap_or("").trim().to_owned(),
                    String::new(),
                ));
            }
            ("a", true) => self.close_link(),
            ("li", false) => {
                self.close_item();
                self.flush_spans();
                self.item = Some(String::new());
            }
            ("li", true) => self.close_item(),
            ("ul" | "ol", closing) => {
                self.close_item();
                if closing {
                    self.flush_items();
                } else {
                    self.flush_paragraph();
                }
            }
            ("blockquote", false) => {
                self.flush_paragraph();
                self.quote_depth += 1;
            }
            ("blockquote", true) => {
                self.quote_depth = self.quote_depth.saturating_sub(1);
                if self.quote_depth == 0 {
                    let text = std::mem::take(&mut self.quote);
                    let text = text.trim();
                    if !text.is_empty() {
                        self.blocks.push(Block::Quote(text.to_owned()));
                    }
                }
            }
            ("img", _) => {
                let remote = tag.attribute("src").is_some_and(|source| {
                    let source = source.trim().to_ascii_lowercase();
                    source.starts_with("http://")
                        || source.starts_with("https://")
                        || source.starts_with("//")
                });
                if remote {
                    self.flush_paragraph();
                    if self.blocks.last() != Some(&Block::BlockedImage) {
                        self.blocks.push(Block::BlockedImage);
                    }
                }
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", closing) => {
                self.flush_paragraph();
                self.bold_depth = if closing {
                    self.bold_depth.saturating_sub(1)
                } else {
                    self.bold_depth + 1
                };
            }
            (other, _) if BREAKING.contains(&other) || other == "hr" => self.flush_paragraph(),
            _ => {}
        }
    }

    fn line_break(&mut self) {
        if let Some((_, text)) = self.link.as_mut() {
            text.push(' ');
        } else if let Some(item) = self.item.as_mut() {
            item.push(' ');
        } else if self.quote_depth > 0 {
            self.quote.push('\n');
        } else if !self.last_is_space() || self.spans.is_empty() {
            self.push_span(Style::Plain, "\n");
        } else {
            // A second break in a row ends the paragraph.
            self.flush_paragraph();
        }
    }

    fn close_link(&mut self) {
        let Some((destination, text)) = self.link.take() else {
            return;
        };
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let lowered = destination.to_ascii_lowercase();
        let safe = lowered.starts_with("http://")
            || lowered.starts_with("https://")
            || lowered.starts_with("mailto:");

        if let Some(item) = self.item.as_mut() {
            item.push_str(text);
        } else if self.quote_depth > 0 {
            self.quote.push_str(text);
        } else if safe {
            self.spans.push(Span::Link {
                text: text.to_owned(),
                destination,
            });
        } else {
            let style = self.style();
            self.push_span(style, text);
        }
        self.characters += text.len();
    }

    fn close_item(&mut self) {
        if let Some(item) = self.item.take() {
            let item = item.trim();
            if !item.is_empty() {
                self.items.push(item.to_owned());
            }
        }
    }

    fn flush_items(&mut self) {
        if !self.items.is_empty() {
            self.blocks
                .push(Block::Bullets(std::mem::take(&mut self.items)));
        }
    }

    fn flush_paragraph(&mut self) {
        self.flush_items();
        self.flush_spans();
    }

    fn flush_spans(&mut self) {
        self.close_link();
        let mut spans = std::mem::take(&mut self.spans);
        if let Some(Span::Text(first) | Span::Bold(first) | Span::Italic(first)) = spans.first_mut()
        {
            *first = first.trim_start().to_owned();
        }
        if let Some(Span::Text(last) | Span::Bold(last) | Span::Italic(last)) = spans.last_mut() {
            *last = last.trim_end().to_owned();
        }
        spans.retain(|span| match span {
            Span::Text(text) | Span::Bold(text) | Span::Italic(text) => !text.is_empty(),
            Span::Link { .. } => true,
        });
        if !spans.is_empty() {
            self.blocks.push(Block::Paragraph(spans));
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.close_item();
        self.flush_paragraph();
        if self.quote_depth > 0 && !self.quote.trim().is_empty() {
            self.blocks.push(Block::Quote(self.quote.trim().to_owned()));
        }
        self.blocks.truncate(MAX_BLOCKS);

        self.blocks
    }
}

/// The longest prefix of `text` that is at most `limit` bytes and ends on a character boundary.
fn truncate(text: &str, limit: usize) -> &str {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }

    &text[..end]
}

/// HTML whitespace rules: any run of whitespace is one space, none at the start of a line.
fn collapse(text: &str, after_space: bool) -> String {
    let mut output = String::with_capacity(text.len());
    let mut last_space = after_space;
    for character in text.chars() {
        if character.is_whitespace() && character != '\u{a0}' {
            if !last_space {
                output.push(' ');
            }
            last_space = true;
        } else {
            output.push(character);
            last_space = false;
        }
    }

    output
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let decoded = rest
            .as_bytes()
            .iter()
            .take(MAX_ENTITY_BYTES)
            .position(|byte| *byte == b';')
            .and_then(|end| entity(&rest[1..end]).map(|value| (value, end + 1)));
        match decoded {
            Some((value, length)) => {
                output.push(value);
                rest = &rest[length..];
            }
            None => {
                output.push('&');
                rest = &rest[1..];
            }
        }
    }
    output.push_str(rest);

    output
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let value = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(value).filter(|character| *character != '\0');
    }

    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "bull" => '\u{2022}',
        "middot" => '\u{b7}',
        "euro" => '\u{20ac}',
        "laquo" => '\u{ab}',
        "raquo" => '\u{bb}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Span {
        Span::Text(value.into())
    }

    #[test]
    fn html_keeps_paragraphs_emphasis_and_safe_links_only() {
        let blocks = blocks_from_html(
            "<html><head><style>p{color:red}</style><title>t</title></head><body>\
             <p>Hello <b>big</b> and <i>small</i> <a href=\"https://example.com/x?a=1&amp;b=2\">world</a>.</p>\
             <div>Second<br>line</div></body></html>",
        );

        assert_eq!(
            blocks,
            vec![
                Block::Paragraph(vec![
                    text("Hello "),
                    Span::Bold("big".into()),
                    text(" and "),
                    Span::Italic("small".into()),
                    text(" "),
                    Span::Link {
                        text: "world".into(),
                        destination: "https://example.com/x?a=1&b=2".into()
                    },
                    text("."),
                ]),
                Block::Paragraph(vec![text("Second\nline")]),
            ]
        );
    }

    #[test]
    fn scripts_styles_forms_and_unsafe_links_never_reach_the_reader() {
        let blocks = blocks_from_html(
            "<p>Click <a href=\"javascript:alert(1)\">here</a></p>\
             <script>alert('x')</script><iframe src=\"https://evil\">frame</iframe>\
             <p onclick=\"steal()\">Safe</p>",
        );

        assert_eq!(
            blocks,
            vec![
                Block::Paragraph(vec![text("Click here")]),
                Block::Paragraph(vec![text("Safe")]),
            ]
        );
    }

    #[test]
    fn remote_images_become_one_blocked_marker_and_inline_images_vanish() {
        let blocks = blocks_from_html(
            "<img src=\"https://tracker.example/pixel.gif\"><img src=\"http://a/b.png\">\
             <p>Text</p><img src=\"cid:logo\"><img src=\"data:image/png;base64,AAAA\">",
        );

        assert_eq!(
            blocks,
            vec![Block::BlockedImage, Block::Paragraph(vec![text("Text")])]
        );
    }

    #[test]
    fn lists_quotes_and_entities_map_to_blocks() {
        let blocks = blocks_from_html(
            "<ul><li>One &amp; two</li><li>Three</li></ul>\
             <blockquote>On Monday, <b>Ann</b> wrote:<br>hi &#8212; &#x41;</blockquote>",
        );

        assert_eq!(
            blocks,
            vec![
                Block::Bullets(vec!["One & two".into(), "Three".into()]),
                Block::Quote("On Monday, Ann wrote:\nhi \u{2014} A".into()),
            ]
        );
    }

    #[test]
    fn broken_html_and_huge_input_stay_bounded() {
        assert_eq!(
            blocks_from_html("a < b <p>x"),
            vec![
                Block::Paragraph(vec![text("a < b")]),
                Block::Paragraph(vec![text("x")])
            ]
        );
        let huge = format!("<p>{}</p>", "word ".repeat(100_000));
        let kept: usize = blocks_from_html(&huge)
            .iter()
            .map(|block| match block {
                Block::Paragraph(spans) => spans.len(),
                _ => 0,
            })
            .sum();

        assert!(kept > 0);
        assert!(blocks_from_html(&huge).len() <= MAX_BLOCKS);
        let characters: usize = blocks_from_html(&huge)
            .iter()
            .map(|block| match block {
                Block::Paragraph(spans) => spans
                    .iter()
                    .map(|span| match span {
                        Span::Text(text) => text.len(),
                        _ => 0,
                    })
                    .sum(),
                _ => 0,
            })
            .sum();
        assert!(characters <= MAX_CHARACTERS);
    }

    #[test]
    fn hostile_html_is_scanned_in_linear_time() {
        let hostile = [
            "<a ".repeat(350_000),
            "&".repeat(1_000_000),
            "&#".repeat(500_000),
            "<a href=\"".repeat(120_000),
            "<!-- ".repeat(200_000),
            "<p>".repeat(300_000),
            "<img src=\"https://x/".repeat(50_000),
            "</".repeat(500_000),
        ];
        for input in hostile {
            let started = std::time::Instant::now();
            let blocks = blocks_from_html(&input);

            assert!(
                started.elapsed() < std::time::Duration::from_secs(2),
                "{} bytes starting {:?} took {:?}",
                input.len(),
                &input[..8],
                started.elapsed()
            );
            assert!(blocks.len() <= MAX_BLOCKS);
        }
    }

    #[test]
    fn a_long_inline_image_tag_still_parses_and_an_unclosed_one_is_text() {
        let image = format!("<img src=\"https://x/{}\">", "a".repeat(30_000));
        assert_eq!(blocks_from_html(&image), vec![Block::BlockedImage]);

        let unclosed = format!("<a href=\"{}", "a".repeat(100_000));
        assert!(
            !blocks_from_html(&unclosed).is_empty(),
            "kept as text, not dropped"
        );
    }

    #[test]
    fn plain_text_splits_into_paragraphs_quotes_and_bullets() {
        let blocks = blocks_from_plain(
            "Hi Sam,\nsecond line\n\n> earlier\n> message\n\n- one\n- two\n\nBye",
        );

        assert_eq!(
            blocks,
            vec![
                Block::Paragraph(vec![text("Hi Sam,\nsecond line")]),
                Block::Quote("earlier\nmessage".into()),
                Block::Bullets(vec!["one".into(), "two".into()]),
                Block::Paragraph(vec![text("Bye")]),
            ]
        );
        assert!(blocks_from_plain("").is_empty());
    }
}
