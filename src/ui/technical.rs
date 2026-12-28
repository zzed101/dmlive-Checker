//! Distribution, recording lineage and package sizes are independent evidence.
use super::metadata::{Metadata, UNKNOWN};
use crate::{catalog::Contents, wiki, xml};
use std::collections::HashMap;

pub type Index = HashMap<String, Details>;
mod index;
pub use index::{Cache, Job};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    pub format: &'static str,
    codec: &'static str,
    medium: &'static str,
    tracks: Option<Tracks>,
    quality: String,
    zipped: Option<u64>,
    raw: Option<u64>,
    wiki_size: Option<String>,
    pub folder_size: bool,
}

fn quality(tag: &str) -> Option<String> {
    for prefix in ["flac", "wav", "alac"] {
        if let Some(value) = tag.strip_prefix(prefix) {
            let bits = value.get(..2)?;
            if !matches!(bits, "16"|"24"|"32") {return None;}
            let rate = match value.get(2..)? {
                "44"|"441" => "44.1", "88"|"882" => "88.2", "176" => "176.4",
                s @ ("12"|"16"|"22"|"24"|"32"|"48"|"96"|"192") => s,
                _ => return None,
            };
            return Some(format!("{bits}-bit · {rate} kHz"));
        }
    }
    if tag == "mp3v0" {return Some("V0 VBR".into());}
    for prefix in ["mp3","mp2","aac","m4a","ac3","opus"] {
        if let Some(rate) = tag.strip_prefix(prefix) {
            if let Some(second) = rate.split_once("-ac3") {
                return Some(format!("{}/{} kbps",second.0.parse::<u16>().ok()?,second.1.parse::<u16>().ok()?));
            }
            let kbps = rate.parse::<u16>().ok()?;
            return (8..=1536).contains(&kbps).then(||format!("{kbps} kbps"));
        }
    }
    if tag.starts_with("pal") && matches!(tag,"pal"|"paldvd"|"palmkv") {return Some("PAL".into());}
    if tag.starts_with("ntsc") {return Some("NTSC".into());}
    let res = tag.strip_prefix("avi").or_else(||tag.strip_prefix("mp4")).unwrap_or(tag);
    if tag=="mp41080" {return Some("1080 lines".into());}
    if let Some((lines,fps)) = res.split_once(['i','p']) {
        if matches!(lines,"240"|"288"|"360"|"480"|"540"|"576"|"720"|"1080"|"1440"|"2160"|"4320")
            && (fps.is_empty() || fps.parse::<u8>().is_ok()) { return Some(res.into()); }
    }
    None
}

fn size_label(n: Option<u64>) -> String {
    let Some(bytes) = n else {return "—".into()};
    if bytes<1024 {return format!("{bytes} B");}
    let mut value = bytes as f64;
    let mut units = "B";
    for unit in ["KiB","MiB","GiB","TiB"] {
        if value < 1024. {break;}
        value /= 1024.;
        units = unit;
    }
    format!("{value:.2} {units}")
}

// Only inspect the list item for this particular release.
fn download(html: &str, name: &str) -> String {
    let decoded = percent_encoding::percent_decode_str(html).decode_utf8_lossy();
    for link in decoded.split("href=\"").skip(1) {
        let Some((url, rest)) = link.split_once('"') else {continue};
        if xml::html_decode(url).rsplit('/').next() != Some(name) {continue;}
        let item = rest.split("</li>").next().unwrap_or("").split("<a ").next().unwrap_or("");
        return wiki::markup_text(item.split_once('>').map_or("",|(_,s)|s));
    }
    String::new()
}

// Keep the site's units and precision. The numeric value is only for ordering.
fn reported_size(s: &str) -> Option<(u64, String)> {
    for (unit, label, base, power) in [
        ("gib","GiB",1024f64,3),("gb","GB",1000.,3),
        ("mib","MiB",1024.,2),("mb","MB",1000.,2),
        ("kib","KiB",1024.,1),("kb","KB",1000.,1),
    ] {
        for (i,_) in s.match_indices(unit) {
            if s[i+unit.len()..].starts_with(|c:char| c.is_ascii_alphabetic() || c=='/') {continue;}
            let value=s[..i].trim_end().rsplit(|c:char| !c.is_ascii_digit() && !matches!(c,'.'|','))
                .next()?.replace(',',".");
            if let Ok(n)=value.parse::<f64>() {
                if n>0. && n<1_000_000. {
                    return Some(((n*base.powi(power)).round() as u64,format!("{value} {label}")));
                }
            }
        }
    }
    None
}

fn word(s:&str, tag:&str) -> bool {
    s.split(|c:char| !c.is_ascii_alphanumeric()).any(|w|w==tag)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tracks {
    Count(u8),
    Multiple,
}

fn reel(step: &str) -> bool {
    word(step,"reel") || word(step,"reels") || word(step,"r2r")
}

fn cassette_master(step: &str) -> bool {
    step.contains("master cassette") || step.contains("cassette master")
}

fn processing(step: &str) -> bool {
    ["transfer","ripping","playback","audition","audacity","resampl","demux","converted",
     "cd wave","nero","mkvtoolnix","izotope","goldwave","downsample","exact audio copy",
     "ffmpeg","editing","remaster","adobe multitrack","mixed in","mixing in"]
        .iter().any(|v|step.contains(v))
}

// A dub may be a mixdown. Only use track evidence from the last
// documented tape generation before playback or conversion.
fn transfer_generation(lineage: &str) -> &str {
    let mut generation = lineage;
    for (offset, separator) in lineage.match_indices(['>','→']) {
        let rest = &lineage[offset + separator.len()..];
        let step = rest.split(['>','→']).next().unwrap_or("");
        if processing(step) || word(step,"wav") || word(step,"flac") { break; }
        if (step.contains("generation") || word(step,"copy") || word(step,"dub")
            || step.contains("mixdown") || step.contains("1st gen") || step.contains("2nd gen"))
            && !step.contains("unknown generation") {
            generation = rest;
        }
    }
    generation
}

fn track_layout(lineage: &str) -> Option<Tracks> {
    for step in lineage.split(['>','→']).take(6) {
        if processing(step) {break;}
        let normalized=step.replace(['-', '‑', '–'], " ");
        let words: Vec<_>=normalized.split(|c:char|!c.is_ascii_alphanumeric())
            .filter(|s|!s.is_empty()).collect();
        if reel(step) || step.contains("cassette") || step.contains("recorder")
            || step.contains("master tape") || step.contains("track tape") {
            for pair in words.windows(2) {
                if pair[1]=="track" {
                    if let Ok(n @ 2..=128)=pair[0].parse::<u8>() {
                        return Some(Tracks::Count(n));
                    }
                }
            }
        }
        if word(&normalized,"multitrack") || normalized.contains("multi track") {
            return Some(Tracks::Multiple);
        }
        if reel(step) || step.contains("cassette") || word(step,"dat") || word(step,"flac")
            || word(step,"wav") || word(step,"md") {break;}
    }
    None
}

fn source(lineage: &str) -> &'static str {
    // Stop before transfers and mastering. A WAV export is not proof of a WAV master.
    let mut digital = false;
    let mut tape = false;
    if lineage.trim_start_matches(|c:char| !c.is_ascii_alphanumeric()).split_whitespace().next()==Some("wav") {
        return "WAV";
    }
    for step in lineage.split(['>','→']).take(6) {
        if processing(step) {
            // "Unknown transfer of master cassettes" names the input.
            if step.contains("transfer of master cassette") {return "Cassette";}
            if step.contains("transfer of master reel") {return "Reel-to-reel";}
            break;
        }
        if tape && !cassette_master(step) && (step.contains("generation") || word(step,"copy")) {
            break;
        }
        if reel(step) {return "Reel-to-reel";}
        if step.contains("tdk-sa c-90") || step.contains("sony hf-es60") {return "Cassette";}
        tape |= step.contains("tape recorder") || step.contains("master tape") || step.contains("tape master");
        digital |= ["sony pcm-","tascam portacapture","marantz pmd-","apogee metarecorder","roland r-","edirol r-","tascam dr-","zoom h","zoom f",
            "olympus ls-","iphone","teac vr-","sd card","sdhc","digital recorder","sony icd-"]
            .iter().any(|tag|step.contains(tag));
        for (token,label) in [
            ("minidv","MiniDV"),("mini dv","MiniDV"),("digital8","Digital8"),("hi8","Hi8"),
            ("s-vhs","S-VHS"),("vhs","VHS"),("betamax","Betamax"),("minidisc","MiniDisc"),
            ("mini disc","MiniDisc"),("sony mz-","MiniDisc"),("tcd-d","DAT"),("wm-d6","Cassette"),
            ("stream capture","Webcast"),("hdtv capture","HDTV"),("webstream","Webcast"),("live stream","Webcast"),("livestream","Webcast"),
            ("dvb-s","DVB-S"),("dvd","DVD"),("internet radio","Webcast"),("flv video files","FLV"),
            ("tape2pc","Cassette"),("hs-f505","Cassette"),
            ("cd-r","CD-R"),("xcd","CD"),("master mp3","MP3"),("mp3 master","MP3"),("wav master","WAV"),
            ("master wav","WAV"),("wave master","WAV")] {
            if step.contains(token) {return label;}
        }
        if word(step,"dat") {return "DAT";}
        if word(step,"md") {return "MiniDisc";}
        if step.contains("cassette") {return "Cassette";}
        if word(step,"cd") {return "CD";}
        if digital && word(step,"aac") {return "AAC";}
        if digital && word(step,"mp3") {return "MP3";}
        if digital && (word(step,"wav") || word(step,"wave")) {return "WAV";}
        if word(step,"flac") {break;}
    }
    if digital {"Digital"} else if tape {"Tape"} else {UNKNOWN}
}

impl Details {
    pub fn new(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let tags = lower.strip_suffix(".zip").unwrap_or(&lower);
        let tag = Metadata::parse(name).format;
        let (format,codec) = match tag {
            "FLAC"|"MP3"|"MP2" => (tag,tag),
            "H.264"|"H.265"|"Ut Video"|"AAC"|"Opus"|"ALAC"|"AC-3"|"DV" => (UNKNOWN,tag),
            "Video" => (UNKNOWN,UNKNOWN),
            "DVD" => ("DVD-Video",UNKNOWN),
            _ => (tag,UNKNOWN),
        };
        let medium = if tags.contains("minidv") {"MiniDV"} else {UNKNOWN};
        Self {format,codec,medium,tracks:None,quality: tags.rsplit('.').take(3).find_map(quality).unwrap_or_else(||"—".into()),
            zipped:None,raw:None,wiki_size:None,folder_size:false}
    }

    fn article(&mut self, html: &str, name: &str) {
        let item = download(html, name);
        let section = html.split_once("id=\"lineage\"").map_or("",|(_,s)|
            s.split_once("</h").and_then(|(_,head)|head.split_once('>'))
                .map_or("",|(_,body)|body.split("<h2").next().unwrap_or("")));
        let plain = wiki::markup_text(section);
        let lineage = plain.as_str();
        let carrier = transfer_generation(lineage);
        self.tracks = track_layout(carrier);
        if self.medium == UNKNOWN {
            self.medium = if Metadata::parse(name).source == "Matrix" && !lineage.is_empty() {
                "Multiple sources"
            } else {
                let original = source(lineage);
                if carrier.len() < lineage.len() && track_layout(lineage).is_some() {
                    source(carrier)
                } else {original}
            };
        }
        (self.zipped, self.wiki_size) = reported_size(&item).unzip();
        if self.quality == "—" {
            if let Some(rate) = item.split_whitespace().find(|w|w.ends_with("kbps"))
                .and_then(|w|w.strip_suffix("kbps")).and_then(|w|w.parse::<u16>().ok()) {
                self.quality=format!("{rate} kbps");
            }
        }
        if self.format == UNKNOWN {
            for label in ["MKV","MP4","AVI","MOV","M4V","WMV","M4A","OGG","TS","FLAC","MP3","WAV"] {
                if matches!(label,"FLAC"|"MP3"|"WAV") && (self.codec!=UNKNOWN || super::metadata::is_video(Metadata::parse(name).format)) {continue;}
                if word(&item,&label.to_ascii_lowercase()) {self.format=label;break;}
            }
            if self.codec=="AAC" && lineage.contains("m4a container") {self.format="M4A";}
            if self.codec=="AC-3" && (lineage.contains("ac3 files") || lineage.contains(".ac3")) {self.format="AC3";}
            if matches!(self.codec,"H.264"|"H.265"|"Ut Video"|"DV") && lineage.contains("mkv container")
                && !lineage.contains("mp4 container") && !lineage.contains("avi container") {self.format="MKV";}
        }
        let specs = lineage.lines().find(|line|line.contains("video specifications")).unwrap_or("");
        let video = if html.matches("/downloads/").count()==1 {specs} else {""};
        if self.quality=="—" && matches!(self.format,"FLAC"|"WAV") {
            if let Some((bits,rate)) = item.split_whitespace().zip(item.split_whitespace().skip(1))
                .find(|(b,r)|matches!(*b,"16-bit"|"24-bit"|"32-bit") && r.ends_with("khz")) {
                if let Some(khz)=rate.strip_suffix("khz").filter(|s|s.parse::<f32>().is_ok()) {
                    self.quality=format!("{bits} · {khz} kHz");
                }
            }
        }
        if matches!(self.quality.as_str(),"—"|"PAL"|"NTSC") {
            for part in video.split_whitespace() {
                let Some((w,h))=part.trim_matches(|c:char|!c.is_ascii_digit()).split_once(['x','×']) else {continue};
                if let (Ok(100..=8192), Ok(100..=8192))=(w.parse::<u16>(),h.parse::<u16>()) {
                    let suffix=if self.quality=="—" {String::new()} else {format!(" {}",self.quality)};
                    self.quality=format!("{w}×{h}{suffix}");
                    break;
                }
            }
        }
        if self.codec == UNKNOWN {
            for (tag,codec) in [("avc","H.264"),("h264","H.264"),("h.264","H.264"),("h265","H.265"),
                ("h.265","H.265"),("hevc","H.265"),("mpeg-2","MPEG-2"),("vp9","VP9"),("av1","AV1")] {
                if item.contains(tag) || (super::metadata::is_video(self.format) && video.contains(tag)) {self.codec=codec;break;}
            }
            if self.format=="M4A" {
                if word(&item,"aac") {self.codec="AAC";}
                else if word(&item,"alac") {self.codec="ALAC";}
            }
        }
    }

    fn local(&mut self, folder: Option<Contents>, archive: Option<Contents>) {
        self.folder_size = folder.is_some();
        let files = folder.or(archive);
        self.raw = files.map(|c|c.bytes);
        if let Some(ext)=files.and_then(|c|c.main) {self.format=ext;}
        match self.format {
            "FLAC"|"MP3"|"MP2"|"AAC"|"Opus" => self.codec=self.format,
            "AC3" => self.codec="AC-3",
            _ => {}
        }
    }

    pub fn size(&self, raw: bool) -> Option<u64> {if raw {self.raw} else {self.zipped}}
    pub fn multitrack(&self) -> bool {
        matches!(self.tracks,Some(Tracks::Multiple | Tracks::Count(3..)))
    }

    fn source_label(&self) -> String {
        let medium = if self.master().is_some() {"Digital"} else {self.medium};
        match self.tracks {
            Some(Tracks::Count(n)) if medium==UNKNOWN => format!("{n}-track"),
            Some(Tracks::Count(n)) => format!("{medium} · {n}-track"),
            Some(Tracks::Multiple) if medium==UNKNOWN => "Multitrack".into(),
            Some(Tracks::Multiple) => format!("{medium} · multitrack"),
            None => medium.into(),
        }
    }

    pub fn master(&self) -> Option<&'static str> {
        (self.medium=="WAV").then_some("WAV")
    }

    pub fn fields(&self) -> [String;5] {
        [self.codec.into(), self.source_label(), self.quality.clone(),
         self.wiki_size.clone().unwrap_or_else(||"—".into()), size_label(self.raw)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_container_codec_and_quality() {
        let d=Details::new("x.h265.576p50.zip");
        assert_eq!((d.format,d.codec,d.quality.as_str()),(UNKNOWN,"H.265","576p50"));
        let a=Details::new("x.m4a128.zip");
        assert_eq!((a.format,a.codec,a.quality.as_str()),("M4A",UNKNOWN,"128 kbps"));
        assert_eq!(Details::new("x.flac2488.zip").quality,"24-bit · 88.2 kHz");
        assert_eq!(Details::new("x.mp3v0.zip").quality,"V0 VBR");
        assert_eq!(Details::new("x.ntscminidv.zip").medium,"MiniDV");
    }

    #[test]
    fn follow_the_matching_download_and_its_lineage() {
        let mut audio=Details::new("demo.zip");
        audio.article(r#"<li><a href="/demo.zip">zip</a> - flac 16-bit 44.1khz - 176mb</li>"#, "demo.zip");
        assert_eq!(audio.quality,"16-bit · 44.1 kHz");
        let mut d=Details::new("x.h265.576p50.zip");
        d.article(r#"old dvd of unknown lineage
            <h2 id="lineage">lineage</h2>vhs -> muxed in mkv container
            <h2>download</h2><li><a href="/x.ut.zip">zip</a> - 34.2gb</li>
            <li><a href="/x.h265.576p50.zip">zip</a> - 4.06gb</li>"#, "x.h265.576p50.zip");
        assert_eq!((d.format,d.medium,d.codec),("MKV","VHS","H.265"));
        assert_eq!(d.fields()[3],"4.06 GB");
        assert_eq!(d.raw,None);
        assert!(download("<a href=\"/a&#39;b.zip\">zip</a> 77mb","a'b.zip").contains("77mb"));
    }

    #[test]
    fn published_sizes_and_folder_priority() {
        assert_eq!(reported_size("24-bit 96khz - 922mb").unwrap().1,"922 MB");
        assert_eq!(reported_size("128kbps"),None);
        assert_eq!(reported_size("3.00 gb").unwrap().1,"3.00 GB");
        assert_eq!(reported_size("v2 1.5\u{a0}gib").unwrap().0,1610612736);
        let mut d=Details::new("x.zip");
        d.article(r#"<li><a href="/x.zip">zip</a> - 3.10 gb</li>"#, "x.zip");
        let mut contents=Contents::default();
        contents.add("a.wav",2048);
        d.local(Some(contents),Some(Contents::default()));
        assert_eq!(d.fields()[3],"3.10 GB");
        assert_eq!(d.fields()[4],"2.00 KiB");
        assert_eq!(d.raw,Some(2048));
    }

    #[test]
    fn tape_evidence_and_copies() {
        assert_eq!(source("tdk-sa c-90 master tape (aiwa walkman)"),"Cassette");
        assert_eq!(source("master tape (unknown type) -> first generation cassette"),"Tape");
        assert_eq!(source("aiwa tape recorder -> unknown cassette master -> cassette copy"),"Cassette");
        assert_eq!(source("tape recorder -> unknown transfer of master cassettes -> cd-r"),"Cassette");
        assert_eq!(source("tape recorder -> unknown generation -> tdk d90 cassette"),"Tape");
        assert_eq!(source("portable tape recorder -> unknown transfer -> cassette"),"Tape");
        assert_eq!(source("tape recorder -> dat -> cassette"),"DAT");
        assert_eq!(source("tape recorder -> akai r2r -> cassette copy"),"Reel-to-reel");
        assert_eq!(source("france inter master pre-fm reel -> wav"),"Reel-to-reel");
    }

    #[test]
    fn track_layout_is_independent_of_medium() {
        for (lineage,label,multi) in [
            ("ampex 406 2 inch 24-track reel tape recorded at 15 ips -> wav","Reel-to-reel · 24-track",true),
            ("unknown 2-track reel-to-reel deck -> maxell ud reel tape","Reel-to-reel · 2-track",false),
            ("master cassette (multitrack) -> cassette copy","Cassette",false),
            ("master cassette (multitrack) -> first generation cassette -> second generation sony hf 90 normal position cassette -> nakamichi dragon cassette deck","Cassette",false),
            ("master cassette (multitrack) -> playback -> wav","Cassette · multitrack",true),
            ("24-track reel tape -> 2-track reel copy -> playback","Reel-to-reel · 2-track",false),
            ("multitrack recording -> unknown transfer","Multitrack",true),
            ("akai reel to reel -> wav -> adobe multitrack","Reel-to-reel",false),
            ("dat -> transfer -> 24-track reel tape","DAT",false),
            ("wav -> adobe multitrack -> flac","Digital",false),
        ] {
            let mut d=Details::new("x.sbd.flac1644.zip");
            d.article(&format!("<h3 id=\"lineage\">lineage</h3><li>{lineage}</li>"),"x.sbd.flac1644.zip");
            assert_eq!(d.source_label(),label,"{lineage}");
            assert_eq!(d.multitrack(),multi);
        }
    }

    #[test]
    fn modern_masters() {
        let mut d=Details::new("dm2024-04-08.aud.flac1644.zip");
        d.medium=source("km185 -> tascam portacapture x6 (24/96) -> wav -> editing");
        assert_eq!(d.fields()[1],"Digital");
        assert_eq!(d.master(),Some("WAV"));
        d.medium=source("dpa4061 -> iphone 5s (24/96) -> izotope rx9 -> wav");
        assert_eq!(d.fields()[1],"Digital");
        assert_eq!(d.master(),None);
        assert_eq!(source("iphone voice memos -> 224kbps aac-lc -> transfer"),"AAC");
        let mut matrix=Details::new("x.matrix.stl.flac1644.zip");
        matrix.article(r#"<h2 id="lineage">lineage</h2>audience recording mixed with iem"#,"x.matrix.stl.flac1644.zip");
        assert_eq!(matrix.fields()[1],"Multiple sources");
    }

    #[test]
    fn avoid_inferring_master_from_final_encode() {
        assert_eq!(source("unknown -> unknown transfer -> cd-r -> wav -> flac"),UNKNOWN);
        assert_eq!(source("master cassette -> dat -> wav"),"Cassette");
        assert_eq!(source("sony pcm-m10 -> usb -> cd wave editor -> flac"),"Digital");
        assert_eq!(source("edirol r-09hr -> mp3 256kbps"),"MP3");
        assert_eq!(source("roland r-07 -> wav -> flac"),"WAV");
        assert_eq!(source("unknown taper -> mp3 256kbps"),UNKNOWN);
    }
}
