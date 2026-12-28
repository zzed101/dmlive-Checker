//! Selective MediaWiki category lookup. Only public page IDs are sent.
//! Retain category sets, since one source page may offer multiple formats.
use super::metadata::{is_video, Metadata, UNKNOWN};
use crate::{links, state::Package, xml};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const TTL: u64 = 30 * 86400;
const BATCH: usize = 25;
// Index is the stable bit position in sources-v1.txt.
const TYPES: [(&str, &str); 11] = [
    ("Matrix recordings", "Matrix"),
    ("Pro-shot videos", "Pro-shot"),
    ("In-ear monitor recordings", "IEM"),
    ("Pre-FM recordings", "Pre-FM"),
    ("Audience recordings", "Audience"),
    ("Soundboard recordings", "Soundboard"),
    ("FM broadcasts", "FM"),
    ("Assistive listening device recordings", "ALD"),
    ("Interviews", "Interview"),
    ("Television broadcasts", "Broadcast"),
    ("Webstream captures", "Webcast"),
];

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub fn page_id(p: &Package) -> Option<u32> {
    p.page.as_ref()?.parse::<u32>().ok().filter(|&n| n != 0)
}

// Offline seed from DM Live source categories and documented special releases.
// Refreshes take precedence. No artist-wide or date-wide substitutions.
fn seed(id: u32) -> Option<&'static str> {
    Some(match id {
        67 => "Promo",
        1969 => "Compilation",
        3442 | 3705 | 7647 | 7967 | 8273 => "Interview",
        3029 | 3265 | 3271 | 3278 | 3299 | 3335 | 3381 | 4039 | 4075 | 4247 |
        4258 | 4860 | 5172 | 5367 | 5520 | 6515 | 6582 | 7646 | 8272 | 8907 |
        9010 | 9101 | 9107 => "Audience",
        3034 | 3217 | 3247 | 3937 | 3942 | 5074 | 6998 | 7663 | 8395 | 8627 => "Pro-shot",
        79 | 2798 | 3938 | 8396 | 8625 => "Soundboard",
        3054 | 3934 | 5619 | 8451 => "FM",
        2840 => "Pre-FM",
        _ => return None,
    })
}

#[derive(Clone, Default)]
pub struct Cache(BTreeMap<u32, (u64, u16)>);

impl Cache {
    pub fn load(file: &str) -> Self {
        let path = Path::new(file).with_file_name("sources-v1.txt");
        let mut cache = Self::default();
        for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
            let mut fields = line.split_whitespace();
            let mut next = || fields.next().and_then(|s| s.parse::<u64>().ok());
            if let (Some(id), Some(stamp), Some(bits)) = (next(), next(), next()) {
                if id > 0 && id <= u32::MAX as u64 && bits < (1 << TYPES.len()) {
                    cache.0.insert(id as u32, (stamp, bits as u16));
                }
            }
        }
        cache
    }

    pub fn resolve(&self, p: &Package) -> Metadata {
        let mut m = Metadata::parse(&p.name);
        if m.tour == UNKNOWN {
            let title = p.title.to_ascii_lowercase();
            m.tour = match page_id(p) {
                // Specific interviews, promotional material and hotel sessions.
                Some(3385|67|7631|7633|7635|7637|7647|3705|7967|7656|7657|3442|9394|6998|8273) => "No tour",
                _ if title.contains("tour of the universe tour rehearsals") => "2009-2010 Tour Of The Universe",
                _ if title.starts_with("1988-06-18 rose bowl") && title.contains("/omd source") =>
                    "1987-1988 Music For The Masses Tour",
                _ if ["demo tape","compilation","studio outtakes","b roll footage"," epk,", "machine demos"]
                    .iter().any(|tag| title.contains(tag)) => "No tour",
                _ => UNKNOWN,
            };
        }
        if !m.check_page { return m; }
        let Some(id) = page_id(p) else { return m; };
        let compatible = |kind: &str| {
            if kind == "Pro-shot" { is_video(m.format) || m.format == UNKNOWN }
            else if kind == "Soundboard" { !is_video(m.format) }
            else if matches!(kind, "Broadcast" | "Webcast") {
                matches!(m.source, "Broadcast" | "Webcast" | UNKNOWN) && seed(id).is_none()
            } else { true }
        };
        let kind = match self.0.get(&id) {
            Some(&(_, bits)) => TYPES.iter().enumerate()
                .find(|(i, (_, kind))| bits & (1 << i) != 0 && compatible(kind))
                .map(|(_, &(_, kind))| kind),
            None => None,
        }.or_else(|| seed(id).filter(|kind| compatible(kind)));
        if let Some(kind) = kind {
            m.source = kind;
            m.from_page = true;
        }
        m
    }

    pub fn pending(&self, packages: &[Package]) -> Vec<u32> {
        let time = now();
        packages.iter().filter_map(|p| {
            let id = page_id(p)?;
            if self.0.get(&id).is_some_and(|&(t, _)| t <= time && time - t < TTL) {
                return None;
            }
            Metadata::parse(&p.name).check_page.then_some(id)
        }).collect::<BTreeSet<_>>().into_iter().take(BATCH * 4).collect()
    }

    pub fn refresh(&mut self, ids: &[u32], file: &Path, mut get: impl FnMut(&str) -> Option<String>) {
        let mut changed = false;
        for batch in ids.chunks(BATCH) {
            let pages = batch.iter().map(u32::to_string).collect::<Vec<_>>().join("%7C");
            let cats = TYPES.iter().map(|(name, _)| links::escape_data_string(&format!("Category:{name}")))
                .collect::<Vec<_>>().join("%7C");
            let url = format!("https://dmlive.wiki/w/api.php?action=query&prop=categories&format=xml&cllimit=500&clcategories={cats}&pageids={pages}");
            let Some(body) = get(&url) else { break; };
            let Some(rows) = parse(&body, batch) else { break; };
            for (id, bits) in rows {
                self.0.insert(id, (now(), bits));
                changed = true;
            }
        }
        if changed {
            let data: String = self.0.iter().map(|(id, (stamp, bits))| format!("{id} {stamp} {bits}\n")).collect();
            // Disposable cache, independent of state.xml and the package index.
            let tmp = file.with_file_name("sources-v1.tmp");
            if std::fs::write(&tmp, data).is_ok() {
                let _ = std::fs::rename(tmp, file.with_file_name("sources-v1.txt"));
            }
        }
    }
}

fn parse(body: &str, requested: &[u32]) -> Option<Vec<(u32,u16)>> {
    let root = xml::parse(body, links::MAX_INDEX_DOCUMENT).ok()?;
    if root.name != "api" || root.child("error").is_some() || root.child("continue").is_some()
        || root.child("warnings").is_some() || root.child("query-continue").is_some() {
        return None;
    }
    let mut rows = Vec::new();
    for page in root.child("query")?.child("pages")?.children_named("page") {
        if page.attr("ns") != Some("0") || page.attr("missing").is_some() { continue; }
        let id = page.attr("pageid")?.parse().ok()?;
        if !requested.contains(&id) { continue; }
        let mut bits = 0;
        if let Some(cats) = page.child("categories") {
            for cat in cats.children_named("cl") {
                if let Some(name) = cat.attr("title")?.strip_prefix("Category:") {
                    if let Some(i) = TYPES.iter().position(|&(s, _)| s == name) { bits |= 1 << i; }
                }
            }
        }
        rows.push((id,bits));
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn package(id: u32, name: &str) -> Package {
        Package { name: name.into(), page: Some(id.to_string()), ..Package::default() }
    }

    #[test]
    fn tour_scope() {
        let cache=Cache::default();
        let mut p=package(99999,"untagged.zip");
        assert_eq!(cache.resolve(&p).tour,UNKNOWN);
        p.title="Summer 1980 demo tape".into();
        assert_eq!(cache.resolve(&p).tour,"No tour");
        assert_eq!(cache.resolve(&package(4920,"dm1998-12-02-sndchk.DSM6s.JLW.0.flac1644.zip")).tour,"1998 The Singles Tour");
    }

    #[test]
    fn offline_source_pages() {
        let c = Cache::default();
        for (id, name, expected) in [
            (8627, "dm2023-06-02.PrimaveraSoundFestival.AmazonPrime.0.1080p.zip", "Pro-shot"),
            (8625, "dm2023-06-02.PrimaveraSoundFestival.AmazonPrime.0.m4a512.zip", "Soundboard"),
            (9107, "dm2024-04-08.stl.DPA4061.0.flac2496.zip", "Audience"),
            (7647, "BONGFAN1.zip", "Interview"),
            (1969, "SWW-CD18.zip", "Compilation"),
        ] {
            let m = c.resolve(&package(id, name));
            assert_eq!(m.source, expected);
            assert!(m.from_page);
        }
        assert_eq!(c.resolve(&package(9107, "dm.matrix.stl.flac1644.zip")).source, "Matrix");
        assert_eq!(c.resolve(&package(777, "dm.stl.unknown.zip")).source, UNKNOWN);
    }

    #[test]
    fn category_sets_are_scoped_and_media_aware() {
        let fixture = r#"<api batchcomplete=""><query><pages>
          <page pageid="10" ns="0"><categories><cl ns="14" title="Category:Pro-shot videos"/>
          <cl ns="14" title="Category:Soundboard recordings"/></categories></page>
          <page pageid="11" ns="0"><categories><cl title="Category:Audience recordings"/>
          <cl title="Category:In-ear monitor recordings"/><cl title="Category:Matrix recordings"/></categories></page>
          <page pageid="12" ns="0"><categories><cl title="Category:Recordings by stl"/></categories></page>
          <page pageid="13" ns="0"><categories><cl title="Category:Pro-shot videos"/></categories></page>
        </pages></query></api>"#;
        let mut c = Cache::default();
        for (id, bits) in parse(fixture, &[10,11,12]).unwrap() {
            c.0.insert(id, (now(), bits));
        }
        assert_eq!(c.resolve(&package(10, "example.unknown.1080p.zip")).source, "Pro-shot");
        assert_eq!(c.resolve(&package(10, "example.unknown.flac1644.zip")).source, "Soundboard");
        assert_eq!(c.resolve(&package(11, "example.unknown.zip")).source, "Matrix");
        assert_eq!(c.resolve(&package(12, "example.unknown.zip")).source, UNKNOWN);
        assert_eq!(c.resolve(&package(13, "example.unknown.zip")).source, UNKNOWN);
        assert!(parse("<api><continue/><query><pages/></query></api>", &[10]).is_none());
    }

    #[test]
    fn batch_cache_roundtrip_and_failure() {
        let folder = std::env::temp_dir().join(format!("dmlive-category-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("state.xml");
        let p = package(42, "dm.unknown.flac1644.zip");
        let mut c = Cache::default();
        let ids = c.pending(&[p.clone(), p.clone(), package(92, "dm.sbd.fm.flac1644.zip")]);
        assert_eq!(ids, [42]);
        c.refresh(&ids, &file, |url| {
            assert!(url.contains("pageids=42") && url.contains("clcategories=Category%3A"));
            Some(r#"<api><query><pages><page pageid="42" ns="0"><categories>
                <cl title="Category:Audience recordings"/></categories></page></pages></query></api>"#.into())
        });
        let mut read = Cache::load(file.to_str().unwrap());
        assert_eq!(read.resolve(&p).source, "Audience");
        assert!(read.pending(std::slice::from_ref(&p)).is_empty());
        read.0.get_mut(&42).unwrap().0 = 0;
        assert_eq!(read.pending(std::slice::from_ref(&p)), [42]);
        read.refresh(&[42], &file, |_| None);
        assert_eq!(read.resolve(&p).source, "Audience");
        std::fs::remove_file(folder.join("sources-v1.txt")).unwrap();
        let _ = std::fs::remove_dir(folder);
    }
}
