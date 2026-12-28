//! MediaWiki article conversion. Scripts and embedded players never run.
pub mod pictures;
pub mod offline;
pub mod storage;
use pictures::Picture;

#[derive(Default, Debug)]
pub struct Document {
    pub text: String,
    pub images: Vec<Picture>,
}
use crate::{links, net, state::Package, xml};
use std::path::Path;


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageOrigin {
    Cached,
    Legacy,
    Updated,
    OnlineOnly,
}

pub type LoadedPage = Result<(Document, PageOrigin), String>;

#[derive(Clone, Debug)]
pub struct Page {
    pub title: String,
    pub url: String,
    query: String,
}

impl Page {
    pub fn recording(pkg: &Package) -> Option<Self> {
        let id = pkg.page.as_deref()?.parse::<u32>().ok()?;
        if id == 0 { return None; }
        Some(Self {
            title: pkg.title.clone(),
            url: links::source_url(Some(&id.to_string()))?,
            query: format!("pageid={id}"),
        })
    }

    pub(crate) fn concert_title(title: &str) -> Option<&str> {
        // Split only the final subpage. A support act can have a suffix
        // such as /OMD Source 1, and some artists have their own namespace.
        let (parent, leaf) = title.trim().rsplit_once('/')?;
        let mut words = leaf.split_whitespace().rev();
        let number = words.next()?;
        let label = words.next()?;
        if parent.trim().is_empty() || !label.eq_ignore_ascii_case("source")
            || !number.bytes().all(|c| c.is_ascii_digit()) { return None; }
        // The source subpage keeps its historical spelling when an event
        // moves. Resolve it once here for sync, the browser and the Reader.
        Some(match parent.trim() {
            "1993-09-21 Meadowlands, East Rutherford, NY, USA" =>
                "1993-09-21 Meadowlands, East Rutherford, NJ, USA",
            "2006-06-12 Puskas Ferenc Stadion, Budapest, Hungary" =>
                "2006-06-12 Puskas Ferenc Stadium, Budapest, Hungary",
            title => title,
        })
    }

    pub fn concert(pkg: &Package) -> Option<Self> {
        let title = match Self::concert_title(&pkg.title)? {
            // Both recordings are indexed on the artist overview.
            "Forced To Mode/2016-06-04 Black Beach Festival, Hecklingen, Germany" =>
                "Forced To Mode",
            title => title,
        }.to_owned();
        let encoded = links::escape_data_string(&title);
        Some(Self {
            url: format!("https://dmlive.wiki/w/index.php?title={encoded}"),
            query: format!("page={encoded}"),
            title,
        })
    }

    pub fn artist_overview(&self) -> bool { self.title == "Forced To Mode" }

    pub fn markdown(&self, body: &str) -> String {
        format!("# {}\n\n{}\n\n[DM Live]({})\n", self.title, body, self.url)
    }

    pub fn load(&self, dir: &Path, refresh: bool) -> LoadedPage {
        offline::open(self,dir,refresh)
    }

    fn load_with(&self, dir: &Path, refresh: bool, fetch: impl FnOnce(&str) -> Result<String, String>)
        -> LoadedPage {
        if !refresh {
            if let Some(doc)=storage::page(dir,&self.url,false)?.and_then(|raw|article(&raw).ok()) {
                return Ok((doc,PageOrigin::Cached));
            }
            if let Some(text)=storage::page(dir,&self.url,true)? {
                return Ok((Document{text:clean(&text),images:vec![]},PageOrigin::Legacy));
            }
        }
        let url = format!("https://dmlive.wiki/w/api.php?action=parse&{}&prop=text%7Crevid&redirects=1&disabletoc=1&disableeditsection=1&disablelimitreport=1&format=xml", self.query);
        let xml = fetch(&url)?;
        let (text, revision) = parse_article(&xml)?;
        let saved=storage::save_revision(dir,&self.url,&xml,&text.images,revision).is_ok();
        Ok((text, if saved { PageOrigin::Updated } else { PageOrigin::OnlineOnly }))
    }
}

fn article(raw: &str) -> Result<Document, String> {
    parse_article(raw).map(|(doc,_)|doc)
}

fn parse_article(raw: &str) -> Result<(Document,i64), String> {
    let root = xml::parse(raw, links::MAX_INDEX_DOCUMENT)?;
    if let Some(e) = root.child("error") {
        return Err(e.attr("info").unwrap_or("Page unavailable.").to_owned());
    }
    let revision = root.child("parse").and_then(|p|p.attr("revid"))
        .and_then(|id|id.parse::<i64>().ok()).unwrap_or(0);
    let html = &root.child("parse").and_then(|p| p.child("text"))
        .ok_or("DM Live returned no article.")?.text;
    let readable = without_media_sections(html);
    let images = pictures::extract(&readable);
    let text = to_text(&readable);
    if text.is_empty() && images.is_empty() { return Err("No readable text on this page.".into()); }
    if text.len() > 2_000_000 { return Err("This page is too large for the reader.".into()); }
    Ok((Document { text, images }, revision))
}

// Find the end of a tag, ignoring > inside quoted attribute values.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = 0;
    for (i,b) in s.bytes().enumerate() {
        if quote != 0 {
            if quote == b { quote = 0; }
        } else if b == b'\'' || b == b'"' { quote = b; }
        else if b == b'>' { return Some(i); }
    }
    None
}

fn media_heading(name: &str) -> bool {
    matches!(name, "watch" | "watch online" | "watch video" |
        "listen" | "listen online" | "stream" | "streaming" | "audio player" |
        "download" | "downloads" | "download links" | "download recording" |
        "video player" | "external links" | "contents") ||
        name.starts_with("download ") || name.starts_with("listen to ") ||
        name.starts_with("watch the ") || name.starts_with("watch on ") ||
        name.starts_with("stream and download") || name == "watch and listen"
}

// Eliminate entire player/download sections, including nested quality selectors
// and player artwork, before collecting either illustrations or text.
fn without_media_sections(html: &str) -> String {
    let mut result = String::new();
    let mut rest = html;
    let mut kept = 0;
    let mut skipped_level = None;
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        if rest.starts_with("<!--") {
            rest = rest.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let Some(end) = tag_end(rest) else { break; };
        let offset = html.len()-rest.len();
        let name = rest[1..end].split_whitespace().next().unwrap_or("");
        rest = &rest[end+1..];
        let [b'h', level @ b'1'..=b'6'] = name.as_bytes() else { continue; };
        if let Some(parent) = skipped_level {
            if *level > parent { continue; }
            kept = offset;
            skipped_level = None;
        }
        let Some((title,after)) = rest.split_once(&format!("</{name}>")) else { continue; };
        rest = after;
        let plain = markup_text(title);
        if media_heading(&plain.trim().trim_end_matches(':').to_lowercase()) {
            result.push_str(&html[kept..offset]);
            skipped_level = Some(*level);
        }
    }
    if skipped_level.is_none() { result.push_str(&html[kept..]); }
    result
}

fn newline(out: &mut String, paragraph: bool) {
    while out.ends_with(' ') { out.pop(); }
    if out.is_empty() { return; }
    if !out.ends_with('\n') { out.push('\n'); }
    if paragraph && !out.ends_with("\n\n") { out.push('\n'); }
}

fn to_text(html: &str) -> String { clean(&markup_text(html)) }

pub(crate) fn markup_text(mut html: &str) -> String {
    let mut out = String::new();
    let mut lists = Vec::new();
    let mut hidden: Option<(String, usize)> = None;
    let mut cell = false;
    while !html.is_empty() {
        if !html.starts_with('<') {
            let end = html.find('<').unwrap_or(html.len());
            if hidden.is_none() {
                for ch in xml::html_decode(&html[..end]).chars() {
                    if ch.is_whitespace() {
                        if !out.is_empty() && !out.ends_with([' ', '\n']) { out.push(' '); }
                    } else if !ch.is_control() { out.push(ch); }
                }
            }
            html = &html[end..];
            continue;
        }
        if html.starts_with("<!--") {
            html = html.split_once("-->").map_or("", |(_, tail)| tail);
            continue;
        }
        let Some(end) = tag_end(html) else { break; };
        let raw = html[1..end].trim();
        html = &html[end+1..];
        let close = raw.starts_with('/');
        let tag = raw.trim_start_matches('/').split_whitespace().next().unwrap_or("")
            .trim_end_matches('/').to_ascii_lowercase();
        let tag = tag.as_str();
        if let Some((name, depth)) = &mut hidden {
            if tag == name {
                if close {
                    *depth -= 1;
                    if *depth == 0 { hidden = None; }
                } else if !raw.ends_with('/') { *depth += 1; }
            }
            continue;
        }
        if !close && !raw.ends_with('/') && (matches!(tag, "script"|"style"|"audio"|"video"|"iframe"|
            "noscript"|"svg"|"button"|"nav"|"figure"|"form"|"select") ||
            (tag == "a" && pictures::attr(raw,"href").is_some_and(|href| {
                let url = href.to_ascii_lowercase();
                let path = url.split(['?', '#']).next().unwrap_or("");
                path.contains("/downloads/") || path.ends_with(".zip") || path.ends_with(".torrent")
            })) ||
            (matches!(tag,"div"|"span"|"table"|"sup"|"ul") &&
            ["mw-editsection","navbox","class=\"toc\"","noprint","display:none","display: none",
             "mw-collapsible-toggle","class=\"thumb ","class=\"gallery","class=\"reference\""]
                .iter().any(|needle| raw.contains(needle)))) {
            hidden = Some((tag.to_owned(),1));
            continue;
        }
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                newline(&mut out, !close);
                if !close { out.push_str("## "); }
            }
            "ol" | "ul" => {
                newline(&mut out, close && lists.len() == 1);
                if close { lists.pop(); }
                else { lists.push(if tag == "ol" { Some(0usize) } else { None }); }
            }
            "li" if !close => {
                newline(&mut out, false);
                if let Some(Some(n)) = lists.last_mut() {
                    *n += 1;
                    out.push_str(&format!("{n}. "));
                } else { out.push_str("- "); }
            }
            "p" | "blockquote" | "pre" | "table" | "hr" => newline(&mut out, true),
            "tr" => { newline(&mut out, false); cell = false; }
            "td" | "th" if !close => {
                if cell { out.push_str("  ·  "); }
                cell = true;
            }
            "div" | "br" | "dl" | "dt" | "dd" | "li" => newline(&mut out, false),
            _ => {}
        }
    }
    out
}

fn media_prompt(line: &str) -> bool {
    let lower = line.trim_start_matches(['-', ' ', '•']).to_lowercase();
    let prompt = lower.trim_start_matches("you can ").trim_start_matches("please ");
    prompt.starts_with("stream and download") || prompt.starts_with("download here")
        || prompt.starts_with("download zip") || prompt.starts_with("download this recording")
        || prompt.starts_with("click here to download") || lower.contains("media.dmlive.wiki/downloads/")
        || (["watch ", "listen ", "stream ", "play ", "the audio ", "the video ", "view "]
            .iter().any(|prefix| prompt.starts_with(prefix)) &&
            ["below", "above", "youtube", "embed", "click here", "in your browser"]
            .iter().any(|part| prompt.contains(part)))
        || lower.starts_with("your browser does not support")
        || lower.starts_with("this browser does not support")
        || lower.starts_with("https://youtu.be/") || lower.starts_with("https://www.youtube.com/")
}

// Drop headings whose entire content is a player, download widget or gallery.
// Keep real concert commentary, even when it mentions a recording or video.
fn clean(out: &str) -> String {
    let mut skip = false;
    let mut result = String::new();
    let mut heading = None;
    for line in out.trim().lines() {
        if line.starts_with("## ") {
            let name = line[3..].trim().trim_end_matches(':').to_lowercase();
            skip = media_heading(&name);
            heading = None;
            if !skip { heading = Some(line); }
            continue;
        }
        if skip { continue; }
        if matches!(line, "-" | "•" | "Download" | "Download ZIP" | "Listen" | "Watch") { continue; }
        // A player invitation can share a paragraph with a transcript.
        let filtered;
        let line = if line.contains(". ") {
            filtered = line.split_inclusive(". ").filter(|s| !media_prompt(s.trim())).collect::<String>();
            filtered.trim()
        } else if media_prompt(line) { continue; } else { line };
        if !line.is_empty() {
            if let Some(h) = heading.take() {
                result.push_str(h);
                result.push('\n');
            }
        }
        if !line.is_empty() || (!result.is_empty() && !result.ends_with("\n\n")) {
            result.push_str(line);
            result.push('\n');
        }
    }
    result.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parent_is_only_a_source_suffix() {
        let mut p = Package { page: Some("9107".into()), ..Package::default() };
        for title in ["BONGFAN1","Demos & Studio Outtakes/Download","Name/Source 3 extra","Name/Source"] {
            p.title = title.into();
            assert!(Page::concert(&p).is_none());
        }
        p.title = "Artist/2024-01-01 A & B, Köln/Source 5".into();
        assert_eq!(Page::recording(&p).unwrap().query, "pageid=9107");
        let page = Page::concert(&p).unwrap();
        assert_eq!(page.title, "Artist/2024-01-01 A & B, Köln");
        assert!(page.url.ends_with("Artist%2F2024-01-01%20A%20%26%20B%2C%20K%C3%B6ln"));
        p.title = "1988-06-18 Rose Bowl/OMD Source 1".into();
        assert_eq!(Page::concert(&p).unwrap().title, "1988-06-18 Rose Bowl");
    }
    #[test]
    fn refresh_failure_preserves_previous_article() {
        let pkg = Package { page: Some("55".into()), title: "Test & Venue/Source 2".into(), ..Package::default() };
        let page = Page::recording(&pkg).unwrap();
        let dir = std::env::temp_dir().join(format!("wiki-{}", std::process::id()));
        let (body, _) = page.load_with(&dir, true, |url| {
            assert!(url.contains("&pageid=55&prop=text"));
            Ok("<api><parse><text>&lt;p&gt;Test notes&lt;/p&gt;</text></parse></api>".into())
        }).unwrap();
        assert_eq!(body.text, "Test notes");
        assert!(page.load_with(&dir, true, |_| Err("offline".into())).is_err());
        assert_eq!(page.load_with(&dir, false, |_| panic!("cache miss")).unwrap().0.text, body.text);
        let concert = Page::concert(&pkg).unwrap();
        assert!(concert.load_with(&dir, false, |url| {
            assert!(url.contains("&page=Test%20%26%20Venue&"));
            Err("offline".into())
        }).is_err());
        let md = page.markdown(&body.text);
        assert!(md.contains("/Source 2") && md.contains("?curid=55"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn omits_player_sections_and_links_but_keeps_transcript_and_gallery() {
        let html = r#"<h2>Notes</h2><p>The concert video was shot on tape.</p>
            <p>Listen to the concert below. Transcript of the introduction follows.</p><audio>Player</audio>
            <h2><span id="Watch">Watch</span></h2><iframe></iframe>
            <h3>HD version</h3><img src="/images/poster.jpg"><p>YouTube</p>
            <h2>Download</h2><a href="/downloads/a.zip">Get files</a>
            <h2>Lineage</h2><p>DAT to FLAC</p><p><a href="/downloads/b.zip">Other file</a></p>
            <h2>Photos</h2><figure><img src="/images/event.jpg"><figcaption>Stage</figcaption></figure>"#;
        let raw = format!("<api><parse><text>{}</text></parse></api>",xml::escape_text(html));
        let doc = article(&raw).unwrap();
        assert_eq!(doc.images.len(), 1);
        assert_eq!(doc.images[0].caption, "Stage");
        for absent in ["Listen","Watch","version","YouTube","Download","Get files","Other file","Photos"] {
            assert!(!doc.text.contains(absent), "{}", doc.text);
        }
        assert!(doc.text.contains("concert video") && doc.text.contains("Transcript") && doc.text.contains("DAT to FLAC"));
    }

    #[test]
    fn readable_article() {
        let html = r#"<div class="mw-parser-output"><style>noise</style><h2><span>Notes</span></h2>
            <p>A &amp; B <a href="x">room</a>.</p><h2>Listen</h2><audio>player</audio>
            <h2>Track list</h2><ol><li>Intro</li><li>End</li></ol>
            <h2>Lineage</h2><ul><li>Mic -&gt; recorder</li></ul></div>"#;
        let xml = format!("<api><parse><text xml:space=\"preserve\">{}</text></parse></api>",xml::escape_text(html));
        let text = article(&xml).unwrap().text;
        assert!(text.contains("A & B room."));
        assert!(text.contains("1. Intro\n2. End"));
        assert!(text.contains("## Lineage\n- Mic -> recorder"));
        assert!(!text.contains("noise") && !text.contains("player") && !text.contains("Listen"));
        assert!(article("<api><error info=\"Missing\"/></api>").is_err());
    }
}
