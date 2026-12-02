//! Bounded plain-text extraction for untrusted evidence; never renders HTML.
pub(super) fn clean(text: &str, limit: usize, multiline: bool) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|c| {
            (!c.is_control() || (multiline && matches!(*c, '\n' | '\t')))
                && !matches!(
                    *c,
                    '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                        | '\u{2060}'..='\u{206f}' | '\u{feff}'
                )
        })
        .take(limit)
        .collect()
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number =
                if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok()?
                } else {
                    name.strip_prefix('#')?.parse().ok()?
                };
            char::from_u32(number)
        }
    }
}

pub(super) fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '&' {
            let suffix = &rest[1..];
            if let Some(end) = suffix.as_bytes().iter().take(16).position(|b| *b == b';') {
                if let Some(decoded) = entity(&suffix[..end]) {
                    out.push(decoded);
                    rest = &suffix[end + 1..];
                    continue;
                }
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

// Stack Exchange supplies HTML fragments. Only extract visible text from
// common markup; this is not an HTML renderer or a general HTML parser.
pub(super) fn html_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            if let Some(after) = rest.strip_prefix("<!--") {
                rest = after.find("-->").map_or("", |end| &after[end + 3..]);
                continue;
            }
            if let Some(end) = rest.find('>') {
                let tag = rest[1..end].trim();
                let name = tag
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !name.is_empty() && name.as_bytes()[0].is_ascii_alphabetic() {
                    rest = &rest[end + 1..];
                    if !tag.starts_with('/') && matches!(name.as_str(), "script" | "style") {
                        let closing = format!("</{name}");
                        let lower = rest.to_ascii_lowercase();
                        rest = lower.find(&closing).map_or("", |i| &rest[i..]);
                        continue;
                    }
                    if matches!(
                        name.as_str(),
                        "p" | "div"
                            | "br"
                            | "pre"
                            | "li"
                            | "ul"
                            | "ol"
                            | "blockquote"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "tr"
                            | "hr"
                    ) && !out.is_empty()
                        && !out.ends_with('\n')
                    {
                        out.push('\n');
                    }
                    continue;
                }
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    decode(out.trim())
}
