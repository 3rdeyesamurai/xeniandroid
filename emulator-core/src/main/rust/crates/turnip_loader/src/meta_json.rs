//! Strict parser for the top-level object of an `AdrenoTools` `meta.json` (RFC 8259).
//!
//! Only top-level string members are kept; nested values are checked and skipped. A key that
//! appears twice is refused so two readers can never disagree on which value counts.

use std::collections::BTreeMap;

/// Bytes a `meta.json` may have; the real ones are a few hundred.
pub const MAX_META_JSON_BYTES: usize = 64 * 1024;
const MAX_DEPTH: usize = 16;

/// The top-level string members of a `meta.json` object.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MetaJson {
    strings: BTreeMap<String, String>,
}

impl MetaJson {
    /// The string value of top-level member `key`; `None` when absent or not a string.
    #[must_use]
    pub fn string(&self, key: &str) -> Option<&str> {
        self.strings.get(key).map(String::as_str)
    }
}

/// Parses `text` as one JSON object.
///
/// # Errors
/// A reason when `text` is not exactly one well-formed JSON object, repeats a top-level key, or
/// nests deeper than 16 levels.
pub fn parse_meta_json(text: &str) -> Result<MetaJson, &'static str> {
    if text.len() > MAX_META_JSON_BYTES {
        return Err("is larger than 64 KiB");
    }
    let mut p = Parser {
        s: text.as_bytes(),
        at: 0,
    };
    p.ws();
    if p.next() != Some(b'{') {
        return Err("is not a JSON object");
    }
    let mut keys = std::collections::BTreeSet::new();
    let mut strings = BTreeMap::new();
    p.ws();
    if p.peek() == Some(b'}') {
        p.at += 1;
    } else {
        loop {
            p.ws();
            let key = p.string()?;
            p.ws();
            if p.next() != Some(b':') {
                return Err(MALFORMED);
            }
            p.ws();
            let value = if p.peek() == Some(b'"') {
                Some(p.string()?)
            } else {
                p.value(1)?;
                None
            };
            if !keys.insert(key.clone()) {
                return Err("repeats a key");
            }
            if let Some(v) = value {
                strings.insert(key, v);
            }
            p.ws();
            match p.next() {
                Some(b',') => {}
                Some(b'}') => break,
                _ => return Err(MALFORMED),
            }
        }
    }
    p.ws();
    if p.at != p.s.len() {
        return Err("has data after the object");
    }
    Ok(MetaJson { strings })
}

const MALFORMED: &str = "is not well-formed JSON";

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.at += 1;
        Some(b)
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn literal(&mut self, word: &[u8]) -> Result<(), &'static str> {
        let end = self.at.checked_add(word.len()).ok_or(MALFORMED)?;
        if self.s.get(self.at..end) != Some(word) {
            return Err(MALFORMED);
        }
        self.at = end;
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<(), &'static str> {
        if depth > MAX_DEPTH {
            return Err("nests too deeply");
        }
        match self.peek().ok_or(MALFORMED)? {
            b'"' => self.string().map(drop),
            b'{' => self.container(depth, b'}', true),
            b'[' => self.container(depth, b']', false),
            b't' => self.literal(b"true"),
            b'f' => self.literal(b"false"),
            b'n' => self.literal(b"null"),
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err(MALFORMED),
        }
    }

    fn container(&mut self, depth: usize, close: u8, keyed: bool) -> Result<(), &'static str> {
        self.at += 1;
        self.ws();
        if self.peek() == Some(close) {
            self.at += 1;
            return Ok(());
        }
        loop {
            self.ws();
            if keyed {
                self.string()?;
                self.ws();
                if self.next() != Some(b':') {
                    return Err(MALFORMED);
                }
                self.ws();
            }
            self.value(depth + 1)?;
            self.ws();
            match self.next() {
                Some(b',') => {}
                Some(c) if c == close => return Ok(()),
                _ => return Err(MALFORMED),
            }
        }
    }

    fn digits(&mut self) -> Result<(), &'static str> {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        if self.at == start {
            Err(MALFORMED)
        } else {
            Ok(())
        }
    }

    fn number(&mut self) -> Result<(), &'static str> {
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        if self.peek() == Some(b'0') {
            self.at += 1;
        } else {
            self.digits()?;
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            self.digits()?;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            self.digits()?;
        }
        Ok(())
    }

    fn hex4(&mut self) -> Result<u32, &'static str> {
        let end = self.at.checked_add(4).ok_or(MALFORMED)?;
        let digits = self.s.get(self.at..end).ok_or(MALFORMED)?;
        let text = core::str::from_utf8(digits).map_err(|_| MALFORMED)?;
        if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(MALFORMED);
        }
        self.at = end;
        u32::from_str_radix(text, 16).map_err(|_| MALFORMED)
    }

    fn string(&mut self) -> Result<String, &'static str> {
        if self.next() != Some(b'"') {
            return Err(MALFORMED);
        }
        let mut out = String::new();
        loop {
            let start = self.at;
            while matches!(self.peek(), Some(b) if b != b'"' && b != b'\\' && b >= 0x20) {
                self.at += 1;
            }
            // The input is a &str and the run stops only at ASCII bytes, so it is whole UTF-8.
            out.push_str(core::str::from_utf8(&self.s[start..self.at]).map_err(|_| MALFORMED)?);
            match self.next().ok_or(MALFORMED)? {
                b'"' => return Ok(out),
                b'\\' => {
                    let c = match self.next().ok_or(MALFORMED)? {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape()?,
                        _ => return Err(MALFORMED),
                    };
                    out.push(c);
                }
                _ => return Err(MALFORMED),
            }
        }
    }

    fn unicode_escape(&mut self) -> Result<char, &'static str> {
        let hi = self.hex4()?;
        let code = if (0xD800..0xDC00).contains(&hi) {
            if self.next() != Some(b'\\') || self.next() != Some(b'u') {
                return Err(MALFORMED);
            }
            let lo = self.hex4()?;
            if !(0xDC00..0xE000).contains(&lo) {
                return Err(MALFORMED);
            }
            0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
        } else {
            hi
        };
        char::from_u32(code).ok_or(MALFORMED)
    }
}

/// True for Unicode general category Cf (format characters, as of Unicode 15.1).
fn is_format_char(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// Drops control and format characters (bidi overrides, zero-width marks) from a display string.
#[must_use]
pub fn strip_invisible(s: &str) -> String {
    s.chars()
        .filter(|&c| !c.is_control() && !is_format_char(c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_level_strings_are_read_and_other_values_skipped() {
        let meta = parse_meta_json(
            r#" {"schemaVersion": 1, "name": "Turnip \"A8XX\" \u00e9\ud83d\ude00",
                "nested": {"a": [1, -2.5e3, true, false, null, {"b": "c"}]},
                "libraryName": "vulkan.ad08xx.so"} "#,
        )
        .expect("parsed");
        assert_eq!(meta.string("name"), Some("Turnip \"A8XX\" \u{e9}\u{1f600}"));
        assert_eq!(meta.string("libraryName"), Some("vulkan.ad08xx.so"));
        assert_eq!(meta.string("schemaVersion"), None);
        assert_eq!(meta.string("a"), None);
    }

    #[test]
    fn duplicate_keys_are_refused_even_when_one_is_not_a_string() {
        for text in [
            r#"{"libraryName":"a.so","libraryName":"b.so"}"#,
            r#"{"libraryName":1,"libraryName":"b.so"}"#,
            r#"{"libraryName":"a.so","libraryN\u0061me":"b.so"}"#,
        ] {
            assert_eq!(parse_meta_json(text), Err("repeats a key"), "{text}");
        }
    }

    #[test]
    fn malformed_and_hostile_input_is_refused_without_panicking() {
        let deep = format!("{{\"a\":{}{}}}", "[".repeat(10_000), "]".repeat(10_000));
        for text in [
            "",
            "[]",
            "{",
            "{\"a\"}",
            "{\"a\":}",
            "{\"a\":1,}",
            "{\"a\":01}",
            "{\"a\":\"x\ny\"}",
            "{\"a\":\"\\x\"}",
            "{\"a\":\"\\ud83d\"}",
            "{\"a\":\"\\udc00\"}",
            "{\"a\":\"\\u12\"}",
            "{\"a\":tru}",
            "{} {}",
            "{\"a\":\"unterminated",
            deep.as_str(),
        ] {
            assert!(parse_meta_json(text).is_err(), "{text:.40}");
        }
        assert!(parse_meta_json(&" ".repeat(MAX_META_JSON_BYTES + 1)).is_err());
        assert_eq!(parse_meta_json("{}"), Ok(MetaJson::default()));
    }

    #[test]
    fn invisible_characters_are_stripped_from_display_text() {
        assert_eq!(
            strip_invisible("Tur\u{202e}nip\u{200b} A8\u{7}XX\u{feff}\u{e0041}\n"),
            "Turnip A8XX"
        );
        assert_eq!(strip_invisible("Turnip \u{e9} 1.4"), "Turnip \u{e9} 1.4");
    }
}
