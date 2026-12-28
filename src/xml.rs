//! Minimal XML reader and writer.
//!
//! Used for `state.xml` (compatible with the .NET XmlSerializer format) and
//! for the MediaWiki API response. Document type declarations and entity
//! declarations are rejected, so no external entities can be resolved.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn starts(&self, pat: &[u8]) -> bool {
        self.s[self.i..].starts_with(pat)
    }

    fn skip_ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn skip_until(&mut self, end: &[u8], what: &str) -> Result<(), String> {
        match find(self.s, self.i, end) {
            Some(pos) => {
                self.i = pos + end.len();
                Ok(())
            }
            None => Err(format!("Unexpected end of file in {what}.")),
        }
    }

    fn skip_misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_ws();
            if self.starts(b"<?") {
                self.i += 2;
                self.skip_until(b"?>", "processing instruction")?;
            } else if self.starts(b"<!--") {
                self.i += 4;
                self.skip_until(b"-->", "comment")?;
            } else {
                return Ok(());
            }
        }
    }

    fn name(&mut self) -> Result<String, String> {
        let start = self.i;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':') || c >= 0x80 {
                self.i += 1;
            } else {
                break;
            }
        }
        if self.i == start {
            return Err("Expected an XML name.".into());
        }
        String::from_utf8(self.s[start..self.i].to_vec()).map_err(|_| "Invalid UTF-8 in XML.".into())
    }

    fn element(&mut self) -> Result<Element, String> {
        if self.depth > 64 {
            return Err("XML nesting is too deep.".into());
        }
        if !self.starts(b"<") {
            return Err("Expected an element.".into());
        }
        self.i += 1;
        let name = self.name()?;
        let mut attrs = Vec::new();
        loop {
            self.skip_ws();
            if self.starts(b"/>") {
                self.i += 2;
                return Ok(Element { name, attrs, children: Vec::new(), text: String::new() });
            }
            if self.starts(b">") {
                self.i += 1;
                break;
            }
            if self.i >= self.s.len() {
                return Err("Unexpected end of file in a start tag.".into());
            }
            let attr = self.name()?;
            self.skip_ws();
            if !self.starts(b"=") {
                return Err(format!("Attribute '{attr}' has no value."));
            }
            self.i += 1;
            self.skip_ws();
            if self.i >= self.s.len() || (self.s[self.i] != b'"' && self.s[self.i] != b'\'') {
                return Err(format!("Attribute '{attr}' is not quoted."));
            }
            let quote = self.s[self.i];
            self.i += 1;
            let start = self.i;
            while self.i < self.s.len() && self.s[self.i] != quote {
                if self.s[self.i] == b'<' {
                    return Err("Invalid character in attribute value.".into());
                }
                self.i += 1;
            }
            if self.i >= self.s.len() {
                return Err("Unexpected end of file in an attribute value.".into());
            }
            let raw = std::str::from_utf8(&self.s[start..self.i])
                .map_err(|_| "Invalid UTF-8 in XML.".to_string())?;
            let value = decode_entities(raw, true)?;
            self.i += 1;
            if attrs.iter().any(|(k, _)| k == &attr) {
                return Err(format!("Duplicate attribute '{attr}'."));
            }
            attrs.push((attr, value));
        }

        let mut elem = Element { name, attrs, children: Vec::new(), text: String::new() };
        self.depth += 1;
        loop {
            if self.i >= self.s.len() {
                return Err(format!("Element '{}' is not closed.", elem.name));
            }
            if self.starts(b"</") {
                self.i += 2;
                let end = self.name()?;
                self.skip_ws();
                if !self.starts(b">") {
                    return Err("Expected '>' in an end tag.".into());
                }
                self.i += 1;
                if end != elem.name {
                    return Err(format!("Mismatched end tag: expected '{}', found '{}'.", elem.name, end));
                }
                self.depth -= 1;
                return Ok(elem);
            } else if self.starts(b"<!--") {
                self.i += 4;
                self.skip_until(b"-->", "comment")?;
            } else if self.starts(b"<![CDATA[") {
                self.i += 9;
                let start = self.i;
                match find(self.s, self.i, b"]]>") {
                    Some(pos) => {
                        elem.text.push_str(
                            std::str::from_utf8(&self.s[start..pos])
                                .map_err(|_| "Invalid UTF-8 in XML.".to_string())?,
                        );
                        self.i = pos + 3;
                    }
                    None => return Err("Unexpected end of file in CDATA.".into()),
                }
            } else if self.starts(b"<!") {
                return Err("Document type declarations are not allowed.".into());
            } else if self.starts(b"<?") {
                self.i += 2;
                self.skip_until(b"?>", "processing instruction")?;
            } else if self.starts(b"<") {
                let child = self.element()?;
                elem.children.push(child);
            } else {
                let start = self.i;
                while self.i < self.s.len() && self.s[self.i] != b'<' {
                    self.i += 1;
                }
                let raw = std::str::from_utf8(&self.s[start..self.i])
                    .map_err(|_| "Invalid UTF-8 in XML.".to_string())?;
                elem.text.push_str(&decode_entities(raw, true)?);
            }
        }
    }
}

fn find(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let mut i = from;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn parse(input: &str, max_bytes: usize) -> Result<Element, String> {
    if input.len() > max_bytes {
        return Err("XML document is too large.".into());
    }
    let mut s = input.as_bytes();
    if s.starts_with(&[0xEF, 0xBB, 0xBF]) {
        s = &s[3..];
    }
    let mut p = Parser { s, i: 0, depth: 0 };
    p.skip_misc()?;
    if p.i >= p.s.len() {
        return Err("Root element is missing.".into());
    }
    if p.starts(b"<!") {
        return Err("Document type declarations are not allowed.".into());
    }
    let root = p.element()?;
    p.skip_misc()?;
    if p.i != p.s.len() {
        return Err("Unexpected content after the root element.".into());
    }
    Ok(root)
}

fn push_char(out: &mut String, cp: u32) -> Result<(), String> {
    if cp == 0 || cp > 0x10FFFF || (0xD800..=0xDFFF).contains(&cp) {
        return Err("Invalid character reference.".into());
    }
    match char::from_u32(cp) {
        Some(c) => {
            out.push(c);
            Ok(())
        }
        None => Err("Invalid character reference.".into()),
    }
}

/// Decodes XML entities. When `strict` is set, unknown entities are an error;
/// otherwise they are kept as written (matching HTML decoding of unknown names).
pub fn decode_entities(s: &str, strict: bool) -> Result<String, String> {
    if !s.contains('&') {
        return Ok(s.to_string());
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'&' {
            let start = i;
            while i < b.len() && b[i] != b'&' {
                i += 1;
            }
            out.push_str(&s[start..i]);
            continue;
        }
        // Find the terminating semicolon within a small window.
        let mut j = i + 1;
        while j < b.len() && j < i + 16 && b[j] != b';' && b[j] != b'&' && b[j] != b'<' {
            j += 1;
        }
        if j >= b.len() || b[j] != b';' {
            if strict {
                return Err("Unterminated entity reference.".into());
            }
            out.push('&');
            i += 1;
            continue;
        }
        let ent = &s[i + 1..j];
        let decoded: Option<String> = if let Some(num) = ent.strip_prefix('#') {
            let cp = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                num.parse::<u32>().ok()
            };
            match cp {
                Some(cp) => {
                    let mut t = String::new();
                    push_char(&mut t, cp)?;
                    Some(t)
                }
                None => return Err("Invalid character reference.".into()),
            }
        } else {
            match ent {
                "amp" => Some("&".into()),
                "lt" => Some("<".into()),
                "gt" => Some(">".into()),
                "quot" => Some("\"".into()),
                "apos" => Some("'".into()),
                _ => None,
            }
        };
        match decoded {
            Some(t) => {
                out.push_str(&t);
                i = j + 1;
            }
            None if strict => return Err(format!("Unknown entity '&{ent};'.")),
            None => {
                out.push_str(&s[i..=j]);
                i = j + 1;
            }
        }
    }
    Ok(out)
}

/// Decodes HTML character references as WebUtility.HtmlDecode does for the
/// names that can reasonably appear in an href attribute.
pub fn html_decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'&' {
            let start = i;
            while i < b.len() && b[i] != b'&' {
                i += 1;
            }
            out.push_str(&s[start..i]);
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && j < i + 12 && b[j] != b';' && b[j] != b'&' && b[j] != b'<' {
            j += 1;
        }
        if j >= b.len() || b[j] != b';' {
            out.push('&');
            i += 1;
            continue;
        }
        let ent = &s[i + 1..j];
        let named: Option<&str> = match ent {
            "amp" => Some("&"),
            "lt" => Some("<"),
            "gt" => Some(">"),
            "quot" => Some("\""),
            "apos" => Some("'"),
            "nbsp" => Some("\u{00A0}"),
            "ndash" => Some("\u{2013}"),
            "mdash" => Some("\u{2014}"),
            "hellip" => Some("\u{2026}"),
            "lsquo" => Some("\u{2018}"),
            "rsquo" => Some("\u{2019}"),
            "ldquo" => Some("\u{201C}"),
            "rdquo" => Some("\u{201D}"),
            "copy" => Some("\u{00A9}"),
            "reg" => Some("\u{00AE}"),
            "trade" => Some("\u{2122}"),
            _ => None,
        };
        if let Some(t) = named {
            out.push_str(t);
            i = j + 1;
            continue;
        }
        if let Some(num) = ent.strip_prefix('#') {
            let cp = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                num.parse::<u32>().ok()
            };
            if let Some(cp) = cp {
                if cp != 0 && cp <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&cp) {
                    if let Some(c) = char::from_u32(cp) {
                        out.push(c);
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        out.push_str(&s[i..=j]);
        i = j + 1;
    }
    out
}

pub fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            '\t' => out.push_str("&#x9;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_elements_attributes_and_entities() {
        let doc = r#"<?xml version="1.0"?><api a="1 &amp; 2" b='x'><e u="https://h/?a=1&amp;b=2&amp;c=3"/><e>t&#233;st &#x41;</e></api>"#;
        let root = parse(doc, 1_000_000).unwrap();
        assert_eq!(root.name, "api");
        assert_eq!(root.attr("a"), Some("1 & 2"));
        let es: Vec<_> = root.children_named("e").collect();
        assert_eq!(es.len(), 2);
        assert_eq!(es[0].attr("u"), Some("https://h/?a=1&b=2&c=3"));
        assert_eq!(es[1].text, "tést A");
    }

    #[test]
    fn rejects_dtd_and_malformed_documents() {
        assert!(parse("<!DOCTYPE evil><api/>", 1000).is_err());
        assert!(parse("<api><!ENTITY x \"y\"></api>", 1000).is_err());
        assert!(parse("<api><a></b></api>", 1000).is_err());
        assert!(parse("<api>", 1000).is_err());
        assert!(parse("<api/>trailing", 1000).is_err());
        assert!(parse("", 1000).is_err());
        assert!(parse("<api>&bogus;</api>", 1000).is_err());
    }

    #[test]
    fn escapes_round_trip() {
        let s = "a & b < c > d \"q\" 'x'\n";
        let escaped = escape_attr(s);
        let doc = format!("<r v=\"{escaped}\"/>");
        let root = parse(&doc, 1000).unwrap();
        assert_eq!(root.attr("v"), Some(s));
    }
}
