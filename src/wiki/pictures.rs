//! Article illustrations only. Resolve MediaWiki thumbnails relative to the wiki.
use crate::{links, xml};
use url::Url;

#[derive(Clone, Debug)]
pub struct Picture {
    pub url: String,
    pub preview: String,
    pub caption: String,
}

pub(super) fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = tag.split_once(char::is_whitespace)?.1;
    while !rest.trim().is_empty() {
        let s = rest.trim_start();
        let i = s.find([' ', '\n','\t','='])?;
        let name = &s[..i];
        rest = s[i..].trim_start();
        let Some(value) = rest.strip_prefix('=') else { continue; };
        let value = value.trim_start();
        let (v, tail) = if value.starts_with(['"', '\'']) {
            value[1..].split_once(value.chars().next()?)?
        } else {
            value.split_once(char::is_whitespace).unwrap_or((value,""))
        };
        if name.eq_ignore_ascii_case(key) { return Some(v); }
        rest = tail;
    }
    None
}

fn url(src: &str) -> Option<String> {
    let mut u = Url::parse("https://dmlive.wiki/").ok()?.join(&xml::html_decode(src)).ok()?;
    u.set_fragment(None);
    let path = u.path().to_ascii_lowercase();
    if !links::on_wiki(&u) || u.port().is_some() || path.contains("/downloads/") ||
        ![".jpg",".jpeg",".png",".gif",".bmp",".jpe"].iter().any(|ext| path.ends_with(ext)) {
        return None;
    }
    Some(u.into())
}

fn picture(raw: &str) -> Option<Picture> {
    for size in ["width","height"] {
        if attr(raw,size).and_then(|s| s.parse::<u32>().ok()).is_some_and(|n| n < 48) { return None; }
    }
    let preview = url(attr(raw,"data-src").or_else(|| attr(raw,"src"))?)?;
    let lower = preview.to_lowercase();
    if ["/icon", "-icon.", "_icon.", "magnify-clip", "poweredby", "wiki-logo", "play-button", "youtube-logo"]
        .iter().any(|s| lower.contains(s)) { return None; }
    let best = attr(raw,"srcset").and_then(|set| set.rsplit(", ")
        .filter_map(|s| url(s.split_whitespace().next()?)).next()).unwrap_or_else(|| preview.clone());
    let alt = xml::html_decode(attr(raw,"alt").unwrap_or(""));
    let caption = if alt.to_ascii_lowercase().starts_with("file:") { String::new() } else { alt };
    // A standard MediaWiki thumbnail path also identifies the original file.
    let original = best.split_once("/images/thumb/").and_then(|(base, path)| {
        let (file, thumb) = path.rsplit_once('/')?;
        if !thumb.contains("px-") { return None; }
        url(&format!("{base}/images/{file}"))
    });
    Some(match original {
        Some(url) => Picture { url, preview: best, caption },
        None => Picture { url: best, preview, caption },
    })
}

pub fn extract(mut html: &str) -> Vec<Picture> {
    let mut pictures = Vec::<Picture>::new();
    let mut seen = std::collections::HashSet::new();
    let mut current = None;
    let mut caption = String::new();
    let mut collecting = false;
    let mut hidden = None::<String>;
    while let Some(pos) = html.find('<') {
        if collecting && hidden.is_none() { caption.push_str(&html[..pos]); }
        html = &html[pos..];
        if html.starts_with("<!--") {
            html = html.split_once("-->").map_or("", |(_, t)| t);
            continue;
        }
        let Some(end) = super::tag_end(html) else { break; };
        let raw = html[1..end].trim();
        html = &html[end+1..];
        let name = raw.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        let tag = name.as_str();
        if let Some(h) = &hidden {
            if tag.strip_prefix('/') == Some(h) { hidden = None; }
            continue;
        }
        if matches!(tag, "script"|"style"|"video"|"audio"|"iframe"|"noscript"|"nav"|"svg") {
            if !raw.ends_with('/') { hidden = Some(name); }
        } else if tag == "img" {
            current = None;
            if let Some(p) = picture(raw) {
                if seen.insert(p.url.clone()) {
                    current = Some(pictures.len());
                    pictures.push(p);
                }
            }
        } else if tag == "figcaption" || (tag == "div" &&
            (raw.contains("thumbcaption") || raw.contains("gallerytext"))) {
            collecting = true;
            caption.clear();
        } else if collecting && (tag == "/figcaption" || tag == "/div") {
            collecting = false;
            if let Some(index) = current.take() {
                let cap = xml::html_decode(&caption).split_whitespace().collect::<Vec<_>>().join(" ");
                if !cap.is_empty() { pictures[index].caption = cap; }
            }
        } else if tag == "/figure" || tag == "/li" { current = None; }
    }
    pictures
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_article_images_and_credits() {
        let pics = extract(r#"<img src="/flags/de.png" width="18"><figure><img src="/w/images/a.jpg" srcset="/w/images/b.jpg 2x"><figcaption>Photo by <b>A &amp; B</b></figcaption></figure>
          <ul class="gallery"><li><img src="//dmlive.wiki/images/test.png"><div class="gallerytext">Ticket</div></li></ul>
          <img src="https://another.site/x.jpg"><img src="http://dmlive.wiki/x.jpg"><video><img src="/poster.jpg"></video>"#);
        assert_eq!(pics.len(), 2);
        assert!(pics[0].url.ends_with("/b.jpg"));
        assert_eq!(pics[0].caption, "Photo by A & B");
        assert_eq!(pics[1].caption, "Ticket");
    }
}
