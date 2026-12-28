//! Package links, URL validation, wiki index parsing and source page parsing.

use crate::state::Package;
use crate::xml;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::collections::{HashMap, HashSet};
use url::Url;

pub const API: &str = "https://dmlive.wiki/w/api.php?action=query&list=exturlusage&euquery=media.dmlive.wiki/downloads/&euprotocol=https&eunamespace=0&euprop=title%7Curl%7Cids&eulimit=500&format=xml";
pub const AGENT: &str = concat!("dmlive-Checker/", env!("CARGO_PKG_VERSION"), " (Windows desktop; personal collection index)");
pub const MAX_INDEX_DOCUMENT: usize = 8_000_000;

const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexFailure {
    pub message: String,
    pub details: String,
}

impl IndexFailure {
    pub fn plain(message: impl Into<String>) -> Self {
        let message = message.into();
        let details = message.clone();
        IndexFailure { message, details }
    }
}

pub fn escape_data_string(s: &str) -> String {
    utf8_percent_encode(s, UNRESERVED).to_string()
}

/// True when the string is a safe, ordinary Windows file name component.
pub fn file_name_ok(n: &str) -> bool {
    if n.is_empty() || n.encode_utf16().count() > 255 || n.chars().all(|c| c.is_whitespace()) {
        return false;
    }
    if n.chars().any(|c| {
        (c as u32) < 32 || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    }) {
        return false;
    }
    if n.ends_with('.') || n.trim_end() != n {
        return false;
    }
    if n.chars().any(|c| ('\u{202a}'..='\u{202e}').contains(&c)) {
        return false;
    }
    !is_reserved(n)
}

fn is_reserved(n: &str) -> bool {
    let chars: Vec<char> = n.chars().collect();
    let starts_ci = |token: &str| -> bool {
        let t: Vec<char> = token.chars().collect();
        chars.len() >= t.len()
            && chars[..t.len()]
                .iter()
                .zip(t.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    let mut length = 0usize;
    for token in ["con", "prn", "aux", "nul", "conin$", "conout$"] {
        if starts_ci(token) {
            length = token.chars().count();
            break;
        }
    }
    if length == 0 {
        for token in ["com", "lpt"] {
            if starts_ci(token) {
                if let Some(c) = chars.get(token.len()) {
                    if matches!(c, '1'..='9' | '¹' | '²' | '³') {
                        length = token.len() + 1;
                        break;
                    }
                }
            }
        }
    }
    if length == 0 {
        return false;
    }
    let mut i = length;
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    i == chars.len() || chars[i] == '.'
}

pub fn valid_url(u: &Url) -> bool {
    u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.host_str().map_or(false, |h| !h.is_empty())
}

pub fn on_wiki(u: &Url) -> bool {
    if !valid_url(u) {
        return false;
    }
    match u.host_str() {
        Some(h) => {
            let h = h.to_ascii_lowercase();
            h == "dmlive.wiki" || h.ends_with(".dmlive.wiki")
        }
        None => false,
    }
}

pub fn stem_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => name.to_string(),
    }
}

pub fn appears_zip(name: &str) -> bool {
    name.len() >= 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".zip")
}

/// Builds a package from a direct link, mirroring Links.FromUrl.
pub fn from_url(url: &str, title: Option<&str>, id: Option<&str>, discovered: bool) -> Option<Package> {
    let u = Url::parse(url).ok()?;
    if !valid_url(&u) || (discovered && !on_wiki(&u)) {
        return None;
    }
    let raw = url.split(|c| c == '?' || c == '#').next().unwrap_or(url);
    let raw_lower = raw.to_ascii_lowercase();
    if raw_lower.contains("%2f") || raw_lower.contains("%5c") || raw.contains('\\') {
        return None;
    }
    let segment = u.path_segments()?.last()?;
    let name = percent_decode_str(segment).decode_utf8_lossy().into_owned();
    if !appears_zip(&name) || !file_name_ok(&name) || !file_name_ok(&stem_of(&name)) {
        return None;
    }
    let page = id
        .and_then(|s| s.trim().parse::<i32>().ok())
        .filter(|n| *n > 0)
        .map(|n| n.to_string());
    Some(Package {
        title: title.unwrap_or(&name).to_string(),
        name,
        url: u.as_str().to_string(),
        page,
        ..Package::default()
    })
}

/// Wiki titles include partial dates such as 2009-04-xx.
pub fn dated_title(title: &str) -> bool {
    let b = title.as_bytes();
    b.len() > 11 && wiki_date(&b[..10]) && b[10] == b' '
}

pub fn wiki_date(b: &[u8]) -> bool {
    b.len() == 10 && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-' && is_date_part(b[5], b[6])
        && b[7] == b'-' && is_date_part(b[8], b[9])
}

/// Transforms "YYYY-MM-DD Venue/Source N" titles into the short display form.
pub fn display_title(title: &str) -> String {
    if !dated_title(title) {
        return title.to_string();
    }
    // Find the last "/Source <digits>" whose preceding venue part is non-empty.
    let bytes = title.as_bytes();
    let mut search_end = bytes.len();
    while let Some(pos) = rfind(&bytes[..search_end], b"/Source ") {
        if pos > 11 {
            let digits_start = pos + 8;
            let mut digits_end = digits_start;
            while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
                digits_end += 1;
            }
            if digits_end > digits_start {
                let rest = &title[digits_end..];
                return format!(
                    "{}  ·  S{}  ·  {}{}",
                    &title[..10],
                    &title[digits_start..digits_end],
                    &title[11..pos],
                    rest
                );
            }
        }
        search_end = pos;
    }
    title.to_string()
}

fn is_date_part(a: u8, b: u8) -> bool {
    let ok = |c: u8| c.is_ascii_digit() || c == b'x' || c == b'X';
    ok(a) && ok(b)
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    let mut i = hay.len() - needle.len() + 1;
    while i > 0 {
        i -= 1;
        if &hay[i..i + needle.len()] == needle {
            return Some(i);
        }
    }
    None
}

pub fn source_url(page: Option<&str>) -> Option<String> {
    page.map(|p| format!("https://dmlive.wiki/w/index.php?curid={p}"))
}

/// Pages through the MediaWiki external-link index. `get` fetches one URL and
/// returns the response body, or an error with diagnostic details.
pub fn index<F>(
    mut get: F,
    mut progress: impl FnMut(i32),
    previous: usize,
) -> Result<Vec<Package>, IndexFailure>
where
    F: FnMut(&str) -> Result<String, IndexFailure>,
{
    let mut found: Vec<Package> = Vec::new();
    let mut found_index: HashMap<String, usize> = HashMap::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut url = Some(API.to_string());
    while let Some(current) = url.take() {
        if visited.contains(&current) || visited.len() >= 100 {
            return Err(IndexFailure::plain("Index pagination loop."));
        }
        visited.insert(current.clone());
        progress(visited.len() as i32);
        let body = get(&current)?;
        let xml = xml::parse(&body, MAX_INDEX_DOCUMENT).map_err(|e| IndexFailure {
            message: e.clone(),
            details: format!("Request URL: {current}\nResponse: {e}"),
        })?;
        if let Some(error) = xml.child("error") {
            let info = error.attr("info").unwrap_or("Wiki API error.");
            return Err(IndexFailure::plain(info.to_string()));
        }
        let list = xml
            .child("query")
            .and_then(|q| q.child("exturlusage"));
        let list = match list {
            Some(l) if xml.child("query-continue").is_none() => l,
            _ => return Err(IndexFailure::plain("Unexpected response from the wiki.")),
        };
        for e in list.children_named("eu") {
            let url_attr = e.attr("url").unwrap_or("");
            if let Some(item) = from_url(url_attr, e.attr("title"), e.attr("pageid"), true) {
                let key = item.name.to_lowercase();
                if !found_index.contains_key(&key) {
                    found_index.insert(key, found.len());
                    found.push(item);
                }
            }
        }
        if let Some(next) = xml.child("continue") {
            let eucontinue = next.attr("eucontinue").ok_or_else(|| {
                IndexFailure::plain("Incomplete wiki continuation marker.")
            })?;
            let cont = next.attr("continue").unwrap_or("-||");
            url = Some(format!(
                "{API}&eucontinue={}&continue={}",
                escape_data_string(eucontinue),
                escape_data_string(cont)
            ));
        }
    }
    if found.is_empty() || (found.len() as f64) < previous as f64 * 0.7 {
        return Err(IndexFailure::plain(format!(
            "Incomplete index ({} ZIPs). Previous list retained.",
            found.len()
        )));
    }
    Ok(found)
}

/// Extracts the first href of every anchor tag in an HTML page.
fn anchor_hrefs(html: &str) -> Vec<String> {
    let b = html.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 < b.len() {
        if b[i] == b'<' && (b[i + 1] == b'a' || b[i + 1] == b'A') && b[i + 2].is_ascii_whitespace() {
            // Tag ends at the first '>' (the reference regular expression does the same).
            let tag_start = i + 2;
            let mut tag_end = tag_start;
            while tag_end < b.len() && b[tag_end] != b'>' {
                tag_end += 1;
            }
            if let Some(href) = href_in_tag(&b[tag_start..tag_end]) {
                out.push(href);
            }
            i = tag_end.saturating_add(1);
        } else {
            i += 1;
        }
    }
    out
}

fn href_in_tag(tag: &[u8]) -> Option<String> {
    let needle = b"href";
    let mut from = 0usize;
    while from + 4 <= tag.len() {
        let mut pos = None;
        for k in from..=tag.len() - 4 {
            if tag[k..k + 4].eq_ignore_ascii_case(needle) {
                pos = Some(k);
                break;
            }
        }
        let k = pos?;
        let boundary = k == 0 || !(tag[k - 1].is_ascii_alphanumeric() || tag[k - 1] == b'_');
        if boundary {
            let mut j = k + 4;
            while j < tag.len() && tag[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < tag.len() && tag[j] == b'=' {
                j += 1;
                while j < tag.len() && tag[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < tag.len() && (tag[j] == b'"' || tag[j] == b'\'') {
                    let quote = tag[j];
                    let start = j + 1;
                    if let Some(rel) = tag[start..].iter().position(|&c| c == quote) {
                        if rel > 0 {
                            let raw = std::str::from_utf8(&tag[start..start + rel]).ok()?;
                            return Some(xml::html_decode(raw));
                        }
                    }
                }
            }
        }
        from = k + 4;
    }
    None
}

/// Reads ZIP links from a DM Live recording page.
pub fn from_page(page: &Url, html: &str) -> Vec<Package> {
    let mut result: Vec<Package> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for raw in anchor_hrefs(html) {
        let joined = match page.join(&raw) {
            Ok(u) => u,
            Err(_) => continue,
        };
        if let Some(p) = from_url(joined.as_str(), None, None, true) {
            let key = p.name.to_lowercase();
            if let Some(&i) = index.get(&key) {
                result[i] = p;
            } else {
                index.insert(key, result.len());
                result.push(p);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(name: &str) -> Option<Package> {
        let enc = escape_data_string(name);
        from_url(&format!("https://media.dmlive.wiki/downloads/{enc}"), Some(name), Some("723"), true)
    }

    #[test]
    fn names_urls_and_unsafe_values() {
        assert!(make("a/b.zip").is_none());
        assert!(make("CON.zip").is_none());
        assert!(make("..zip").is_none());
        assert!(make("x:y.zip").is_none());
        assert!(make("CON .txt.zip").is_none());
        assert!(make("com1.zip").is_none());
        assert!(make("console.zip").is_some());
        assert!(make("COM10.zip").is_some());
        assert!(make("\u{202e}.zip").is_none());

        let p = from_url("https://media.dmlive.wiki/downloads/t%C3%A9st%20A%20%26%20B.zip?x=3&id=4", None, None, true).unwrap();
        assert_eq!(p.name, "tést A & B.zip");
        assert_eq!(p.url, "https://media.dmlive.wiki/downloads/t%C3%A9st%20A%20%26%20B.zip?x=3&id=4");
        assert_eq!(p.title, "tést A & B.zip");
        assert!(from_url("https://media.dmlive.wiki/downloads/a%2Fb.zip", None, None, true).is_none());
        assert!(from_url("https://evil.example/a.zip", None, None, true).is_none());
        assert!(from_url("http://media.dmlive.wiki/downloads/a.zip", None, None, false).is_none());
        assert!(from_url("https://dmlive.wiki.evil.invalid/downloads/test.zip", None, None, true).is_none());
        assert!(from_url("https://user@media.dmlive.wiki/downloads/a.zip", None, None, true).is_none());
        let p = make("manual.zip").unwrap();
        assert_eq!(p.page.as_deref(), Some("723"));
        assert_eq!(p.source(), Some("https://dmlive.wiki/w/index.php?curid=723".to_string()));
    }

    #[test]
    fn titles_are_shortened() {
        assert_eq!(
            display_title("1980-10-30 Bridge House, London, England, UK/Source 1"),
            "1980-10-30  ·  S1  ·  Bridge House, London, England, UK"
        );
        assert_eq!(
            display_title("1993-07-31 Crystal Palace Sports Ground, London, England, UK/Source 4 (alt)"),
            "1993-07-31  ·  S4  ·  Crystal Palace Sports Ground, London, England, UK (alt)"
        );
        assert_eq!(display_title("Something else"), "Something else");
        assert_eq!(
            display_title("1980-XX-3x Venue/Source 12/Source 2"),
            "1980-XX-3x  ·  S2  ·  Venue/Source 12"
        );
    }

    #[test]
    fn index_paginates_dedupes_and_filters() {
        const FIRST: &str = r#"<api batchcomplete=""><continue eucontinue="6173" continue="-||"/><query><exturlusage>
<eu pageid="2789" ns="0" title="1980-10-30 Bridge House, London, England, UK/Source 1" url="https://media.dmlive.wiki/downloads/dm1980-10-30.aud.unknown.unknown.flac1644.zip"/>
<eu pageid="2790" ns="0" title="1980-11-14 Technical College, Southend-On-Sea, Essex, England, UK/Source 1" url="https://media.dmlive.wiki/downloads/dm1980-11-14.aud.unknown.unknown.flac1644.zip"/>
</exturlusage></query></api>"#;
        const LAST: &str = r#"<api batchcomplete=""><query><exturlusage>
<eu pageid="2789" ns="0" title="Duplicate" url="https://media.dmlive.wiki/downloads/dm1980-10-30.aud.unknown.unknown.flac1644.zip"/>
<eu pageid="8907" ns="0" title="1993-07-31 Crystal Palace Sports Ground, London, England, UK/Source 4" url="https://media.dmlive.wiki/downloads/dm1993-07-31.vid.anonymous.8mm.0.h265.576p50.zip"/>
<eu pageid="8907" ns="0" title="1993-07-31 Crystal Palace Sports Ground, London, England, UK/Source 4" url="https://media.dmlive.wiki/downloads/dm1993-07-31.vid.anonymous.8mm.0.Ut.576i.zip"/>
<eu title="test" url="https://media.dmlive.wiki/downloads/t%C3%A9st%20A%20%26%20B.zip?x=3&amp;id=4"/>
<eu title="audio" url="https://media.dmlive.wiki/stream/test.mp3"/>
<eu title="bad" url="https://dmlive.wiki.evil.invalid/downloads/test.zip"/>
</exturlusage></query></api>"#;
        let mut page = 0;
        let packages = index(
            |url| {
                if url.ends_with("eucontinue=6173&continue=-%7C%7C") {
                    Ok(LAST.to_string())
                } else {
                    Ok(FIRST.to_string())
                }
            },
            |n| page = n,
            0,
        )
        .unwrap();
        assert_eq!(page, 2);
        assert_eq!(packages.len(), 5);
        assert!(packages.iter().any(|p| p.name == "tést A & B.zip"));
        assert_eq!(packages[0].title, "1980-10-30 Bridge House, London, England, UK/Source 1");

        let looping = index(|_| Ok(FIRST.to_string()), |_| {}, 0);
        assert_eq!(looping.unwrap_err().message, "Index pagination loop.");
        let partial = index(|_| Ok(LAST.to_string()), |_| {}, 1100);
        assert_eq!(partial.unwrap_err().message, "Incomplete index (4 ZIPs). Previous list retained.");
        let busy = index(|_| Ok("<api><error info='Busy'/></api>".into()), |_| {}, 0);
        assert_eq!(busy.unwrap_err().message, "Busy");
        let dtd = index(|_| Ok("<!DOCTYPE evil><api/>".into()), |_| {}, 0);
        assert!(dtd.is_err());
        let qc = index(|_| Ok("<api><query><exturlusage/></query><query-continue/></api>".into()), |_| {}, 0);
        assert_eq!(qc.unwrap_err().message, "Unexpected response from the wiki.");
        let inc = index(|_| Ok("<api><query><exturlusage><eu url='https://media.dmlive.wiki/downloads/a.zip'/></exturlusage></query><continue/></api>".into()), |_| {}, 0);
        assert_eq!(inc.unwrap_err().message, "Incomplete wiki continuation marker.");
    }

    #[test]
    fn source_pages_list_alternate_zips() {
        let page = Url::parse("https://dmlive.wiki/wiki/Example").unwrap();
        let list = from_page(
            &page,
            "<a class=\"external\" href=\"https://media.dmlive.wiki/downloads/A%20B.zip\">ZIP</a><a href='//media.dmlive.wiki/downloads/D.zip'>alt</a><a href=\"/wiki/Other\">x</a>",
        );
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|p| p.name == "A B.zip"));
        assert!(list.iter().any(|p| p.name == "D.zip"));
        let list = from_page(&page, "<a href=\"https://media.dmlive.wiki/downloads/a.zip?x=1&amp;y=2\" data-href=\"https://media.dmlive.wiki/downloads/ignored.zip\">x</a>");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "a.zip");
        assert_eq!(list[0].url, "https://media.dmlive.wiki/downloads/a.zip?x=1&y=2");
        // The reference regular expression uses href, so an earlier data-href wins.
        let list = from_page(&page, "<a data-href=\"https://media.dmlive.wiki/downloads/ignored.zip\" href=\"https://media.dmlive.wiki/downloads/a.zip\">x</a>");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "ignored.zip");
    }
}
