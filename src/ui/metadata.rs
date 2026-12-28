//! Offline metadata. Match the artist AND the exact date, including promo
//! appearances listed by DM Live. Never assume a whole year belongs to a tour.
use std::collections::HashMap;
use std::sync::LazyLock;

pub const UNKNOWN: &str = "Unknown";
type TourMap = HashMap<(&'static str, &'static str), &'static str>;
static TOURS: LazyLock<TourMap> = LazyLock::new(|| {
    let mut index = HashMap::new();
    for line in include_str!("tours.tsv").lines() {
        let mut fields = line.split('\t');
        let artist = fields.next().unwrap();
        let tour = fields.next().unwrap();
        for date in fields.next().unwrap().split_whitespace() {
            index.insert((artist, date), tour);
        }
    }
    index
});

#[derive(Clone, Copy, Debug)]
pub struct Metadata {
    pub tour: &'static str,
    pub format: &'static str,
    pub source: &'static str,
    pub check_page: bool,
    pub from_page: bool,
}

impl Metadata {
    pub fn fields(self) -> [&'static str; 3] {
        [self.tour, self.format, self.source]
    }

    pub fn parse(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let stem = lower.strip_suffix(".zip").unwrap_or(&lower);
        let mut parts = stem.split('.');
        let prefix = parts.next().unwrap_or("");
        let tag = parts.next().unwrap_or("");
        let prefix = prefix.strip_suffix("-sndchk").unwrap_or(prefix);
        let artist = prefix.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
        let date = &prefix[artist.len()..];
        let artist = if artist == "dgss" { "dg-ss" } else { artist };
        let tour = TOURS.get(&(artist, date)).copied().unwrap_or(UNKNOWN);
        let format = stem.rsplit('.').take(3).find_map(file_format).unwrap_or_else(|| {
            match stem.rsplit('.').next().unwrap_or("") {
                "pal" | "ntsc" | "1080p" | "720p" | "540p" | "576i" | "576p" | "576p50"
                | "480i" | "360p" | "240p" | "2160p" => "Video",
                _ => UNKNOWN,
            }
        });
        // Source and taper sometimes trade places. A type is stronger
        // evidence than gear or a provider. "vid" only describes the medium.
        let second = parts.next().unwrap_or("");
        let explicit = type_tag(tag).or_else(|| type_tag(second));
        let tags = || stem.split('.').skip(1).take(4);
        let source = if let Some(kind) = explicit {
            kind
        } else if is_field_gear(tag) || is_field_gear(second) {
            "Audience"
        } else if tags().any(is_provider) {
            if is_video(format) { "Pro-shot" } else { "Broadcast" }
        } else if tag == "webstream" {
            "Webcast"
        } else if matches!(tag, "broadcast" | "dvb-s") {
            "Broadcast"
        } else if stem.contains("demo tape") || stem.contains("demos") {
            "Studio / demo"
        } else if tag == "interview" {
            "Interview"
        } else {
            UNKNOWN
        };
        let check_page = explicit.is_none() && (source != "Audience" || !is_field_gear(tag)
            || is_video(format) || matches!(tag, "sony" | "panasonic"));
        Self { tour, format, source, check_page, from_page: false }
    }
}

fn type_tag(tag: &str) -> Option<&'static str> {
    Some(match tag {
        t if t.contains("matrix") || t.ends_with("-mtx") || matches!(t, "aud-sbd" | "fm+aud") => "Matrix",
        "proshot" | "pro-shot" | "proshot+flacaudio" | "proshot-mosaic" => "Pro-shot",
        "sbd" => "Soundboard",
        t if t.starts_with("sbd-") => "Soundboard",
        t if t == "aud" || t.starts_with("aud-") => "Audience",
        t if t == "iem" || t.starts_with("iem-") => "IEM",
        t if t.starts_with("pre-fm") || t.starts_with("prefm") => "Pre-FM",
        "fm" | "fm-feedback" | "bbc1-fm" => "FM",
        "ald" => "ALD",
        _ => return None,
    })
}

pub fn is_video(format: &str) -> bool {
    matches!(format, "Video" | "MP4" | "MKV" | "DVD" | "DV" | "AVI" | "MOV" | "FLV" |
        "WMV" | "TS" | "M4V" | "Ut Video" | "H.264" | "H.265")
}

fn is_provider(tag: &str) -> bool {
    let normalized = tag.replace([' ', '-', '_'], "");
    matches!(normalized.as_str(), "amazonprime" | "amazonprimevideo" | "amazonmusic" |
        "amazon" | "primevideo" | "amazonmusiclive" | "hdtv" | "bbc" | "bbc2hd" |
        "nbc" | "rtl" | "nickelodeontv" | "electronicbeats" | "magentamusik360")
}

// Recognised portable microphone and recorder tags in the source position.
// Do not treat every unrecognised source as an audience tape.
fn is_field_gear(tag: &str) -> bool {
    const PREFIXES: &[&str] = &["ecm-", "ecm1", "at8", "at9", "at-", "okm", "sp-", "dpa4",
        "dpa-4", "ca-", "dsm", "wm-d", "mm-mcsm", "neumann", "schoeps", "tascamdr-",
        "mbho", "iphone", "r-09", "pc-62", "dcr-trv"];
    matches!(tag, "csb" | "ca14" | "ca11" | "km185" | "ca" | "em216" | "cafs" | "dr-05v2" |
        "h4n" | "rolandr-07" | "ls-11" | "ls-14" | "shuremv88" | "mz-1" | "tcd-d7" |
        "rq-j6" | "boss+panasonic" | "panasonic" | "pc62" | "sony" | "nt-1" | "hs-f505" |
        "ccd-tr7" | "im2" | "oadebro" | "bmc-1" | "me-104" | "cm-p11" | "cs-sc" | "sp853" |
        "corelsoundmics" | "3-5350a" | "rp-vc200" | "stc-11" | "pzm" | "realistic33-2012" |
        "hlsc-1" | "ast-20" | "sonymic" | "smk4061" | "homemademics" | "cardioidmics" | "shotgunmics" | "spomnis" | "motorolasmartphone")
        || PREFIXES.iter().any(|prefix| tag.starts_with(prefix))
}

fn file_format(tag: &str) -> Option<&'static str> {
    for (prefix, label) in [
        ("flac", "FLAC"), ("mp3", "MP3"), ("mp2", "MP2"), ("mp4", "MP4"),
        ("m4a", "M4A"), ("aac", "AAC"), ("ac3", "AC-3"), ("opus", "Opus"),
        ("avi", "AVI"), ("flv", "FLV"), ("wav", "WAV"), ("alac", "ALAC"),
    ] {
        if let Some(tail) = tag.strip_prefix(prefix) {
            if tail.is_empty() || tail == "v0" || tail.starts_with(|c: char| c.is_ascii_digit()) {
                return Some(label);
            }
        }
    }
    Some(match tag {
        "mkv" | "palmkv" | "ntscmkv" => "MKV",
        "paldvd" | "ntscdvd" | "dvd" => "DVD",
        "ntscdv" | "ntscminidv" | "dv" => "DV",
        "mov" => "MOV", "ts" => "TS", "m4v" => "M4V",
        "h264" => "H.264", "h265" => "H.265", "ut" => "Ut Video", "wmv" => "WMV",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_date_and_artist() {
        assert_eq!(Metadata::parse("DM1982-05-07.aud.flac1644.zip").tour, "1982 See You Tour");
        assert!(Metadata::parse("dm1982-10-12.aud.zip").tour.contains("Broken Frame"));
        assert_eq!(Metadata::parse("omd1988-06-18.aud.zip").tour, UNKNOWN);
        assert_eq!(Metadata::parse("dm1990-03-20.fm.zip").tour, UNKNOWN);
        assert_eq!(Metadata::parse("dm1997-04-2x.aud.zip").tour, UNKNOWN);
        assert_eq!(Metadata::parse("dg-ss2015-10-19.sbd.0.aac128.zip").source, "Soundboard");
    }
    #[test]
    fn source_position_and_provider() {
        for token in ["stl.DPA4061", "DPA4061.stl", "taper.AUD", "taper.ECM-717"] {
            assert_eq!(Metadata::parse(&format!("dm2024-04-08.{token}.0.flac2496.zip")).source, "Audience");
        }
        assert_eq!(Metadata::parse("dm2024-04-05.matrix.stl.0.flac1644.zip").source, "Matrix");
        assert_eq!(Metadata::parse("dm2024-04-05.stl.0.flac1644.zip").source, UNKNOWN);
        assert_eq!(Metadata::parse("dm1984-02-03.vid.pro-shot.unknown.paldvd.zip").source, "Pro-shot");
        for provider in ["Amazon Music", "AmazonPrime", "Amazon-Music", "NBC"] {
            assert_eq!(Metadata::parse(&format!("show.Festival.{provider}.0.1080p.zip")).source, "Pro-shot");
            assert_ne!(Metadata::parse(&format!("show.Festival.{provider}.0.m4a512.zip")).source, "Pro-shot");
        }
        assert_eq!(Metadata::parse("show.aud.AmazonPrime.1080p.zip").source, "Audience");
    }

    #[test]
    fn sources_and_codecs() {
        let m = Metadata::parse("dm2024-04-08.DPA4061.0.FLAC2496.ZIP");
        assert!(m.tour.contains("Memento Mori"));
        assert_eq!(m.format, "FLAC");
        assert_eq!(m.source, "Audience");
        assert_eq!(Metadata::parse("dm2005-12-11.proshot.KROQ.webstream.WMV.240p.zip").format, "WMV");
        assert_eq!(Metadata::parse("dm2005-12-11.iem-matrix.mp3320.zip").source, "Matrix");
        assert_eq!(Metadata::parse("untagged.zip").fields(), [UNKNOWN; 3]);
    }
}
