//! Application state, settings, queue model and XML persistence.
//!
//! The XML layout matches what the C# application's XmlSerializer produced,
//! so existing state.xml files keep working in both directions.

use crate::links;
use crate::transfer::TransferShared;
use crate::util;
use crate::xml;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const PRODUCT_NAME: &str = "dmlive Checker";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(target_arch="x86_64")]
pub const PLATFORM:&str = "Windows x64";
#[cfg(target_arch="x86")]
pub const PLATFORM:&str = "Windows x86";
#[cfg(target_arch="aarch64")]
pub const PLATFORM:&str = "Windows ARM64";
pub const VERSION_LINE: &str = concat!("dmlive Checker ", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    pub fn parse(s: &str) -> Option<Appearance> {
        match s.trim() {
            "System" => Some(Appearance::System),
            "Light" => Some(Appearance::Light),
            "Dark" => Some(Appearance::Dark),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Waiting,
    Paused,
    Error,
    Complete,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Waiting => "Waiting",
            Phase::Paused => "Paused",
            Phase::Error => "Error",
            Phase::Complete => "Complete",
        }
    }

    pub fn parse(s: &str) -> Option<Phase> {
        match s.trim() {
            "Waiting" => Some(Phase::Waiting),
            "Paused" => Some(Phase::Paused),
            "Error" => Some(Phase::Error),
            "Complete" => Some(Phase::Complete),
            _ => None,
        }
    }
}

pub type TourFolders = std::collections::BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub theme: Appearance,
    pub folder: String,
    pub interval: i32,
    pub connections: i32,
    pub simultaneous: i32,
    pub startup: bool,
    pub notify_new: bool,
    pub notify_missing: bool,
    pub auto_tour: bool,
    pub concert_folders: bool,
    pub concert_pattern: String,
    pub tour_folders: TourFolders,
    pub extract: bool,
    pub delete_zip: bool,
    pub auto_update: bool,
    pub skipped_version: String,
}

impl Default for Options {
    fn default() -> Self {
        let folder = util::user_profile()
            .join("Downloads")
            .join("DM Live")
            .to_string_lossy()
            .into_owned();
        Options {
            theme: Appearance::System,
            folder,
            interval: 60,
            connections: 2,
            simultaneous: 1,
            startup: true,
            notify_new: true,
            notify_missing: true,
            auto_tour: false,
            concert_folders: false,
            concert_pattern: String::new(),
            tour_folders: TourFolders::new(),
            extract: false,
            delete_zip: false,
            auto_update: true,
            skipped_version: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Package {
    pub name: String,
    pub title: String,
    pub url: String,
    pub page: Option<String>,
    pub discovered: i64,
    pub unread: bool,
    /// Persistent disk state: 0 unknown, 1 present, 2 missing.
    pub last_local: i32,
    /// Transient result of the latest disk scan.
    pub found: Option<String>,
    pub is_folder: bool,
    pub has_zip: bool,
}

impl Package {
    pub fn display_title(&self) -> String {
        links::display_title(&self.title)
    }

    pub fn stem(&self) -> String {
        links::stem_of(&self.name)
    }

    pub fn source(&self) -> Option<String> {
        links::source_url(self.page.as_deref())
    }
}

#[derive(Clone)]
pub struct Job {
    pub id: String,
    pub url: String,
    pub name: String,
    pub root: String,
    /// Retain the original collection boundary for routed jobs, including resumes.
    pub collection: Option<String>,
    /// Only a new concert leaf may be created. A tour assignment must already exist.
    pub concert: bool,
    pub message: Option<String>,
    pub extract: bool,
    pub delete_zip: bool,
    /// An explicit per-job choice takes precedence over the shared checkbox.
    pub extract_override: bool,
    /// A manual extraction must never turn into a network request or ZIP deletion.
    pub local_only: bool,
    pub status: Phase,
    pub size: i64,
    pub partial: i64,

    // Runtime-only fields (not persisted).
    pub active: Option<Arc<TransferShared>>,
    pub speed: f64,
    pub last_bytes: i64,
    pub last_time: u64,
    /// Full diagnostics of the last failed attempt, shown in job details.
    pub diag: Option<String>,
}

impl Job {
    pub fn new(url: String, name: String, root: String, extract: bool) -> Job {
        Job {
            id: util::guid_hex(),
            url,
            name,
            root,
            collection: None,
            concert: false,
            message: None,
            extract,
            delete_zip: false,
            extract_override: false,
            local_only: false,
            status: Phase::Waiting,
            size: 0,
            partial: 0,
            active: None,
            speed: 0.0,
            last_bytes: 0,
            last_time: 0,
            diag: None,
        }
    }

    pub fn sync_extraction(&mut self, enabled: bool, delete: bool) {
        if self.finished() || self.extract_override || self.local_only {
            return;
        }
        // Never retroactively enable deletion for a previously queued ZIP.
        let remove = enabled && delete && self.delete_zip;
        if let Some(active) = &self.active {
            if !active.set_extraction(enabled, remove) { return; }
        }
        self.extract = enabled;
        self.delete_zip = remove;
    }

    pub fn can_extract_saved(&self) -> bool {
        self.finished() && !self.running() && self.target().is_file() && !self.folder().exists()
    }

    pub fn queue_saved(&mut self) {
        self.local_only = true;
        self.extract = true;
        self.delete_zip = false;
        self.status = Phase::Waiting;
        self.message = None;
    }

    pub fn work(&self) -> PathBuf {
        PathBuf::from(&self.root).join(format!(".dmlive-{}.work", self.id))
    }

    pub fn target(&self) -> PathBuf {
        PathBuf::from(&self.root).join(&self.name)
    }

    pub fn folder(&self) -> PathBuf {
        PathBuf::from(&self.root).join(links::stem_of(&self.name))
    }

    pub fn stem(&self) -> String {
        links::stem_of(&self.name)
    }

    pub fn running(&self) -> bool {
        self.active.is_some()
    }

    pub fn finished(&self) -> bool {
        self.status == Phase::Complete
    }

    pub fn label(&self) -> String {
        if let Some(active) = &self.active {
            if active.stopped() {
                return "Pausing".into();
            }
            return active.stage();
        }
        match self.status {
            Phase::Waiting => "Queued".into(),
            Phase::Paused => "Paused".into(),
            Phase::Error => "Error".into(),
            Phase::Complete => "Complete".into(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let guid_ok = self.id.len() == 32 && self.id.bytes().all(|b| b.is_ascii_hexdigit());
        let p = links::from_url(&self.url, None, None, false);
        match p {
            Some(p) if guid_ok && p.name == self.name && util::is_path_rooted(&self.root) => Ok(()),
            _ => Err("Invalid queue entry.".into()),
        }
    }

    /// Delay directory creation until a transfer starts. Two sources can
    /// start at once, so validate the resulting directory in either case.
    pub fn prepare_destination(&self) -> Result<(), String> {
        if self.concert {
            let base = self.collection.as_deref().ok_or("Missing recording folder.")?;
            let path = Path::new(&self.root);
            let relative = path.strip_prefix(base).map_err(|_| "Concert outside the recording folder.")?;
            let name = relative.file_name().and_then(|n| n.to_str()).ok_or("Invalid concert folder.")?;
            if !name.as_bytes().windows(10).any(links::wiki_date) || !links::file_name_ok(name) || !Path::new(base).is_absolute() {
                return Err("Invalid concert folder.".into());
            }
            let parent = relative.parent().ok_or("Missing concert parent folder.")?;
            if !parent.as_os_str().is_empty() { tour_destination(base, parent)?; }
            if let Err(e) = fs::create_dir(path) {
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(format!("Cannot create the concert folder {}. {e}", path.display()));
                }
            }
        }
        self.check_destination()
    }

    pub fn check_destination(&self) -> Result<(), String> {
        if let Some(base) = &self.collection {
            let path = Path::new(&self.root);
            let relative = path.strip_prefix(base).map_err(|_| "The tour folder is outside this collection.")?;
            tour_destination(base,relative)?;
        }
        Ok(())
    }

    pub fn clear_work(&self) -> Result<(), String> {
        crate::transfer::clear_work(self)
    }
}

/// Only ordinary directories under the recording folder belong to a route.
/// Recheck at use time so a missing folder or a new junction stops the job.
pub fn tour_destination(base: &str, relative: &Path) -> Result<PathBuf,String> {
    use std::path::Component;
    if relative.as_os_str().is_empty() || !Path::new(base).is_absolute() {
        return Err("Choose a subfolder of the recording folder.".into());
    }
    let mut path = PathBuf::from(base);
    for part in relative.components() {
        let Component::Normal(name) = part else {return Err("Choose a folder inside the recording folder.".into())};
        let lower = name.to_string_lossy().to_lowercase();
        if lower.contains(':') || lower.ends_with(['.',' ']) || (lower.starts_with(".dmlive-") && lower.ends_with(".work")) {
            return Err("This folder cannot be used as a destination.".into());
        }
        path.push(name);
        let attr = util::file_attrs(&path).map_err(|_|format!("Folder unavailable — {}",path.display()))?;
        if util::is_reparse(attr) || attr & crate::catalog::FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err("Choose an ordinary folder. Links and junctions are skipped during scans.".into());
        }
    }
    Ok(path)
}

#[derive(Clone)]
pub struct State {
    pub settings: Options,
    pub configured: bool,
    pub checked: i64,
    pub packages: Vec<Package>,
    pub jobs: Vec<Job>,
}

impl Default for State {
    fn default() -> Self {
        State {
            settings: Options::default(),
            configured: false,
            checked: 0,
            packages: Vec::new(),
            jobs: Vec::new(),
        }
    }
}

fn xml_bool(v: bool) -> &'static str {
    if v {
        "true"
    } else {
        "false"
    }
}

fn parse_bool(s: &str) -> Result<bool, String> {
    match s.trim() {
        t if t.eq_ignore_ascii_case("true") => Ok(true),
        t if t.eq_ignore_ascii_case("false") => Ok(false),
        _ => Err(format!("Invalid boolean value '{s}' in state file.")),
    }
}

fn parse_i64(s: &str) -> Result<i64, String> {
    s.trim().parse::<i64>().map_err(|_| format!("Invalid number '{s}' in state file."))
}

fn parse_i32(s: &str, default: i32) -> Result<i32, String> {
    if s.trim().is_empty() {
        return Ok(default);
    }
    s.trim().parse::<i32>().map_err(|_| format!("Invalid number '{s}' in state file."))
}

/// Serializes state in the same shape as the .NET XmlSerializer output.
pub fn to_xml(state: &State) -> String {
    let mut s = String::with_capacity(4096 + state.packages.len() * 280 + state.jobs.len() * 410);
    s.push_str("<?xml version=\"1.0\"?>\r\n");
    s.push_str("<State xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\r\n");
    s.push_str("  <Settings>\r\n");
    let o = &state.settings;
    s.push_str(&format!("    <Theme>{}</Theme>\r\n", o.theme.as_str()));
    s.push_str(&format!("    <Folder>{}</Folder>\r\n", xml::escape_text(&o.folder)));
    s.push_str(&format!("    <Interval>{}</Interval>\r\n", o.interval));
    s.push_str(&format!("    <Connections>{}</Connections>\r\n", o.connections));
    s.push_str(&format!("    <Simultaneous>{}</Simultaneous>\r\n", o.simultaneous));
    s.push_str(&format!("    <Startup>{}</Startup>\r\n", xml_bool(o.startup)));
    s.push_str(&format!("    <NotifyNew>{}</NotifyNew>\r\n", xml_bool(o.notify_new)));
    s.push_str(&format!("    <NotifyMissing>{}</NotifyMissing>\r\n", xml_bool(o.notify_missing)));
    s.push_str(&format!("    <Extract>{}</Extract>\r\n", xml_bool(o.extract)));
    if o.extract && o.delete_zip { s.push_str("    <DeleteZip>true</DeleteZip>\r\n"); }
    if !o.auto_update { s.push_str("    <AutoUpdate>false</AutoUpdate>\r\n"); }
    if !o.skipped_version.is_empty() {
        s.push_str(&format!("    <SkippedVersion>{}</SkippedVersion>\r\n", xml::escape_text(&o.skipped_version)));
    }
    if o.auto_tour { s.push_str("    <AutoTour>true</AutoTour>\r\n"); }
    if !o.concert_pattern.is_empty() {
        s.push_str(&format!("    <ConcertPattern>{}</ConcertPattern>\r\n", xml::escape_text(&o.concert_pattern)));
    }
    if o.concert_folders { s.push_str("    <UseConcertFolders>true</UseConcertFolders>\r\n"); }
    for (tour, relative) in &o.tour_folders {
        s.push_str(&format!("    <TourFolder Tour=\"{}\">{}</TourFolder>\r\n",
            xml::escape_attr(tour),xml::escape_text(relative)));
    }
    s.push_str("  </Settings>\r\n");
    s.push_str(&format!("  <Configured>{}</Configured>\r\n", xml_bool(state.configured)));
    s.push_str(&format!("  <Checked>{}</Checked>\r\n", state.checked));
    if state.packages.is_empty() {
        s.push_str("  <Packages />\r\n");
    } else {
        s.push_str("  <Packages>\r\n");
        for p in &state.packages {
            s.push_str(&format!("    <Package Name=\"{}\" Title=\"{}\" Url=\"{}\"", xml::escape_attr(&p.name), xml::escape_attr(&p.title), xml::escape_attr(&p.url)));
            if let Some(page) = &p.page {
                s.push_str(&format!(" Page=\"{}\"", xml::escape_attr(page)));
            }
            s.push_str(&format!(
                " Discovered=\"{}\" Unread=\"{}\" LastLocal=\"{}\" />\r\n",
                p.discovered,
                xml_bool(p.unread),
                p.last_local
            ));
        }
        s.push_str("  </Packages>\r\n");
    }
    if state.jobs.is_empty() {
        s.push_str("  <Jobs />\r\n");
    } else {
        s.push_str("  <Jobs>\r\n");
        for j in &state.jobs {
            s.push_str("    <Job>\r\n");
            s.push_str(&format!("      <Id>{}</Id>\r\n", xml::escape_text(&j.id)));
            s.push_str(&format!("      <Url>{}</Url>\r\n", xml::escape_text(&j.url)));
            s.push_str(&format!("      <Name>{}</Name>\r\n", xml::escape_text(&j.name)));
            s.push_str(&format!("      <Root>{}</Root>\r\n", xml::escape_text(&j.root)));
            if j.extract && j.delete_zip { s.push_str("      <DeleteZip>true</DeleteZip>\r\n"); }
            if j.extract_override { s.push_str("      <ExtractOverride>true</ExtractOverride>\r\n"); }
            if j.local_only { s.push_str("      <LocalOnly>true</LocalOnly>\r\n"); }
            if j.concert { s.push_str("      <ConcertFolder>true</ConcertFolder>\r\n"); }
            if let Some(root) = &j.collection {
                s.push_str(&format!("      <Collection>{}</Collection>\r\n",xml::escape_text(root)));
            }
            if let Some(msg) = &j.message {
                s.push_str(&format!("      <Message>{}</Message>\r\n", xml::escape_text(msg)));
            }
            s.push_str(&format!("      <Extract>{}</Extract>\r\n", xml_bool(j.extract)));
            s.push_str(&format!("      <Status>{}</Status>\r\n", j.status.as_str()));
            s.push_str(&format!("      <Size>{}</Size>\r\n", j.size));
            s.push_str(&format!("      <Partial>{}</Partial>\r\n", j.partial));
            s.push_str("    </Job>\r\n");
        }
        s.push_str("  </Jobs>\r\n");
    }
    s.push_str("</State>");
    s
}

fn options_from_xml(e: &xml::Element) -> Result<Options, String> {
    let mut o = Options::default();
    for c in &e.children {
        match c.name.as_str() {
            "Theme" => {
                o.theme = Appearance::parse(&c.text)
                    .ok_or_else(|| format!("Unknown theme '{}' in state file.", c.text.trim()))?;
            }
            "Folder" => o.folder = c.text.clone(),
            "Interval" => o.interval = parse_i32(&c.text, o.interval)?,
            "Connections" => o.connections = parse_i32(&c.text, o.connections)?.clamp(1, 5),
            "Simultaneous" => o.simultaneous = parse_i32(&c.text, o.simultaneous)?.clamp(1, 5),
            "Startup" => o.startup = parse_bool(&c.text)?,
            "NotifyNew" => o.notify_new = parse_bool(&c.text)?,
            "NotifyMissing" => o.notify_missing = parse_bool(&c.text)?,
            "ConcertPattern" => o.concert_pattern = c.text.clone(),
            "UseConcertFolders" => o.concert_folders = parse_bool(&c.text)?,
            "AutoTour" => o.auto_tour = parse_bool(&c.text)?,
            "TourFolder" => if let Some(tour) = c.attr("Tour") {
                o.tour_folders.insert(tour.to_owned(), c.text.clone());
            },
            "DeleteZip" => o.delete_zip = parse_bool(&c.text)?,
            "AutoUpdate" => o.auto_update = parse_bool(&c.text)?,
            "SkippedVersion" => o.skipped_version = c.text.clone(),
            "Extract" => o.extract = parse_bool(&c.text)?,
            _ => {}
        }
    }
    Ok(o)
}

fn package_from_xml(e: &xml::Element) -> Result<Package, String> {
    let name = e.attr("Name").unwrap_or("").to_string();
    let title = e.attr("Title").map(|s| s.to_string()).unwrap_or_else(|| name.clone());
    let discovered = match e.attr("Discovered") {
        Some(v) => parse_i64(v)?,
        None => 0,
    };
    let unread = match e.attr("Unread") {
        Some(v) => parse_bool(v)?,
        None => false,
    };
    let last_local = match e.attr("LastLocal") {
        Some(v) => parse_i32(v, 0)?,
        None => 0,
    };
    Ok(Package {
        name,
        title,
        url: e.attr("Url").unwrap_or("").to_string(),
        page: e.attr("Page").map(|s| s.to_string()),
        discovered,
        unread,
        last_local,
        found: None,
        is_folder: false, has_zip: false,
    })
}

fn job_from_xml(e: &xml::Element) -> Result<Job, String> {
    let mut j = Job::new(String::new(), String::new(), String::new(), false);
    for c in &e.children {
        match c.name.as_str() {
            "Id" => j.id = c.text.clone(),
            "Url" => j.url = c.text.clone(),
            "Name" => j.name = c.text.clone(),
            "Root" => j.root = c.text.clone(),
            "ConcertFolder" => j.concert = parse_bool(&c.text)?,
            "Collection" => j.collection = Some(c.text.clone()),
            "Message" => j.message = Some(c.text.clone()),
            "DeleteZip" => j.delete_zip = parse_bool(&c.text)?,
            "ExtractOverride" => j.extract_override = parse_bool(&c.text)?,
            "LocalOnly" => j.local_only = parse_bool(&c.text)?,
            "Extract" => j.extract = parse_bool(&c.text)?,
            "Status" => {
                j.status = Phase::parse(&c.text)
                    .ok_or_else(|| format!("Unknown job status '{}' in state file.", c.text.trim()))?;
            }
            "Size" => j.size = parse_i64(&c.text)?,
            "Partial" => j.partial = parse_i64(&c.text)?,
            _ => {}
        }
    }
    if j.local_only {
        j.extract = true;
        j.delete_zip = false;
    }
    // Jobs that were running when the process ended are queued again.
    if j.status == Phase::Waiting {
        j.active = None;
    }
    Ok(j)
}

pub fn from_xml(text: &str) -> Result<State, String> {
    let root = xml::parse(text, 64 * 1024 * 1024)?;
    if root.name != "State" {
        return Err("Unexpected root element in state file.".into());
    }
    let mut st = State::default();
    for c in &root.children {
        match c.name.as_str() {
            "Settings" => st.settings = options_from_xml(c)?,
            "Configured" => st.configured = parse_bool(&c.text)?,
            "Checked" => st.checked = parse_i64(&c.text)?,
            "Packages" => {
                for p in c.children_named("Package") {
                    st.packages.push(package_from_xml(p)?);
                }
            }
            "Jobs" => {
                for j in c.children_named("Job") {
                    st.jobs.push(job_from_xml(j)?);
                }
            }
            _ => {}
        }
    }
    Ok(st)
}

pub struct Store;

impl Store {
    /// Open the primary state, or restore a verified backup before the
    /// next save can rotate it. An I/O error is not proof of corruption.
    pub fn open(dir: &Path) -> Result<(State, bool), String> {
        let path = dir.join("state.xml");
        let backup = dir.join("state.xml.bak");
        let read = |file: &Path| match fs::read(file) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Could not read {}. {e}", file.display())),
        };
        let invalid = match read(&path)? {
            Some(data) => match Self::decode(data) {
                Ok(state) => return Ok((state, false)),
                Err(e) => Some(e),
            },
            None => None,
        };
        let Some(data) = read(&backup)? else {
            return match invalid {
                Some(e) => Err(format!("Could not read {}. {e}", path.display())),
                None => Ok((State::default(), false)),
            };
        };
        let state = Self::decode(data.clone())
            .map_err(|e| format!("Could not read {}. {e}", backup.display()))?;
        if invalid.is_some() {
            let damaged = dir.join(format!("state.xml.{}.invalid", util::guid_hex()));
            fs::rename(&path, damaged)
                .map_err(|e| format!("Could not set aside the damaged state file. {e}"))?;
        }
        util::atomic_write(&path, false, |file| file.write_all(&data))
            .map_err(|e| format!("Could not restore the backup. {e}"))?;
        Ok((state, true))
    }

    pub fn save(path: &Path, state: &State) -> std::io::Result<()> {
        let data = to_xml(state);
        // Keep the last distinct backup when an exit or repeat save has
        // nothing to commit. Check the actual file, including external edits.
        if fs::metadata(path).is_ok_and(|m| m.len()==data.len() as u64)
            && fs::read(path).is_ok_and(|bytes| bytes==data.as_bytes()) {
            return Ok(());
        }
        util::atomic_write(path, true, |f| f.write_all(data.as_bytes()))
    }

    pub fn load(path: &Path) -> Result<State, String> {
        Self::decode(fs::read(path).map_err(|e| e.to_string())?)
    }

    fn decode(bytes: Vec<u8>) -> Result<State, String> {
        from_xml(&decode_text(bytes)?)
    }
}

fn decode_text(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    String::from_utf8(bytes).map_err(|_| "The state file is not valid UTF-8.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_state() -> State {
        let mut s = State::default();
        s.configured = true;
        s.checked = 638_000_000_000_000_000;
        s.settings.theme = Appearance::Dark;
        s.settings.folder = "D:\\Concerts & <Stuff>".into();
        s.settings.interval = 30;
        s.settings.connections = 3;
        s.settings.simultaneous = 2;
        s.settings.startup = false;
        s.settings.notify_new = false;
        s.settings.extract = true;
        s.packages.push(Package {
            name: "dm-show.flac1644.zip".into(),
            title: "1980-10-30 Bridge House, London & \"quoted\"/Source 1".into(),
            url: "https://media.dmlive.wiki/downloads/dm-show.flac1644.zip".into(),
            page: Some("2789".into()),
            discovered: 638_000_000_000_000_001,
            unread: true,
            last_local: 2,
            found: None,
            is_folder: false, has_zip: false,
        });
        s.packages.push(Package {
            name: "plain.zip".into(),
            title: "plain".into(),
            url: "https://media.dmlive.wiki/downloads/plain.zip".into(),
            page: None,
            discovered: 0,
            unread: false,
            last_local: 0,
            found: None,
            is_folder: false, has_zip: false,
        });
        let mut j = Job::new(
            "https://media.dmlive.wiki/downloads/a%20b.zip".into(),
            "a b.zip".into(),
            "D:\\Concerts".into(),
            true,
        );
        j.status = Phase::Paused;
        j.size = 123_456;
        j.partial = 4567;
        j.message = Some("note".into());
        s.jobs.push(j);
        s.jobs.push(Job::new(
            "https://media.dmlive.wiki/downloads/c.zip".into(),
            "c.zip".into(),
            "D:\\Concerts".into(),
            false,
        ));
        s
    }

    #[test]
    fn xml_round_trip_matches_reference_format() {
        let s = sample_state();
        let text = to_xml(&s);
        assert!(text.starts_with("<?xml version=\"1.0\"?>\r\n<State xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">"));
        assert!(text.contains("<Theme>Dark</Theme>"));
        assert!(text.contains("<Folder>D:\\Concerts &amp; &lt;Stuff&gt;</Folder>"));
        assert!(text.contains("Title=\"1980-10-30 Bridge House, London &amp; &quot;quoted&quot;/Source 1\""));
        assert!(text.contains("Url=\"https://media.dmlive.wiki/downloads/plain.zip\" Discovered=\"0\" Unread=\"false\" LastLocal=\"0\" />"));
        assert!(text.contains("<Status>Paused</Status>"));
        assert!(text.contains("<Message>note</Message>"));
        let back = from_xml(&text).unwrap();
        assert_eq!(back.settings, s.settings);
        assert!(back.configured);
        assert_eq!(back.checked, s.checked);
        assert_eq!(back.packages.len(), 2);
        assert_eq!(back.packages[0].display_title(), "1980-10-30  ·  S1  ·  Bridge House, London & \"quoted\"");
        assert_eq!(back.packages[0].source().as_deref(), Some("https://dmlive.wiki/w/index.php?curid=2789"));
        assert_eq!(back.jobs.len(), 2);
        assert_eq!(back.jobs[0].status, Phase::Paused);
        assert_eq!(back.jobs[0].message.as_deref(), Some("note"));
        assert_eq!(back.jobs[0].size, 123_456);
        assert_eq!(back.jobs[1].status, Phase::Waiting);
        assert!(back.jobs[1].message.is_none());
    }

    #[test]
    fn loads_reference_serializer_output() {
        let text = "<?xml version=\"1.0\"?>\r\n<State xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\r\n  <Settings>\r\n    <Theme>Light</Theme>\r\n    <Folder>D:\\Concerts &amp; &lt;Stuff&gt;</Folder>\r\n    <Interval>30</Interval>\r\n    <Connections>3</Connections>\r\n    <Simultaneous>2</Simultaneous>\r\n    <Startup>false</Startup>\r\n    <NotifyNew>false</NotifyNew>\r\n    <NotifyMissing>true</NotifyMissing>\r\n    <Extract>true</Extract>\r\n  </Settings>\r\n  <Configured>true</Configured>\r\n  <Checked>638000000000000000</Checked>\r\n  <Packages>\r\n    <Package Name=\"dm-show.flac1644.zip\" Title=\"T\" Url=\"https://media.dmlive.wiki/downloads/dm-show.flac1644.zip\" Page=\"2789\" Discovered=\"638000000000000001\" Unread=\"true\" LastLocal=\"2\" />\r\n  </Packages>\r\n  <Jobs>\r\n    <Job>\r\n      <Id>a6f6de320ab64e76948923010082aa0c</Id>\r\n      <Url>https://media.dmlive.wiki/downloads/a%20b.zip</Url>\r\n      <Name>a b.zip</Name>\r\n      <Root>D:\\Concerts</Root>\r\n      <Extract>true</Extract>\r\n      <Status>Error</Status>\r\n      <Size>123456</Size>\r\n      <Partial>4567</Partial>\r\n    </Job>\r\n  </Jobs>\r\n</State>";
        let st = from_xml(text).unwrap();
        assert_eq!(st.settings.theme, Appearance::Light);
        assert_eq!(st.settings.folder, "D:\\Concerts & <Stuff>");
        assert_eq!(st.packages[0].page.as_deref(), Some("2789"));
        assert_eq!(st.jobs[0].id, "a6f6de320ab64e76948923010082aa0c");
        assert_eq!(st.jobs[0].status, Phase::Error);
        assert!(st.jobs[0].message.is_none());
    }

    #[test]
    fn rejects_bad_state_files() {
        assert!(from_xml("<!DOCTYPE x><State/>").is_err());
        assert!(from_xml("<Other/>").is_err());
        assert!(from_xml("<State><Settings><Theme>Blue</Theme></Settings></State>").is_err());
        assert!(from_xml("<State><Configured>maybe</Configured></State>").is_err());
        assert!(from_xml("<State><Jobs><Job><Status>Bogus</Status></Job></Jobs></State>").is_err());
    }

    #[test]
    fn recovery_verifies_both_files_before_moving_anything() {
        let dir = std::env::temp_dir().join(util::guid_hex());
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.xml");
        let backup = dir.join("state.xml.bak");
        assert!(!Store::open(&dir).unwrap().1);
        fs::write(&path, "broken").unwrap();
        fs::write(&backup, "also broken").unwrap();
        assert!(Store::open(&dir).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"broken");
        assert_eq!(fs::read(&backup).unwrap(), b"also broken");

        let good = to_xml(&sample_state());
        fs::write(&backup, &good).unwrap();
        let (state, recovered) = Store::open(&dir).unwrap();
        assert!(recovered);
        assert_eq!(fs::read(&path).unwrap(), good.as_bytes());
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|entry| {
            entry.path().extension().is_some_and(|ext| ext == "invalid")
                && fs::read(entry.path()).unwrap() == b"broken"
        }));
        Store::save(&path, &state).unwrap();
        assert!(!Store::open(&dir).unwrap().1);
        fs::remove_file(&path).unwrap();
        assert!(Store::open(&dir).unwrap().1);
        assert_eq!(fs::read(&path).unwrap(), good.as_bytes());
        assert_eq!(fs::read(&backup).unwrap(), good.as_bytes());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn atomic_save_keeps_backup() {
        let dir = std::env::temp_dir().join(format!("dmlive-state-{}", util::guid_hex()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.xml");
        let mut s = sample_state();
        Store::save(&path, &s).unwrap();
        s.checked = 42;
        Store::save(&path, &s).unwrap();
        Store::save(&path, &s).unwrap(); // Closing after a save must not rotate the backup.
        assert_eq!(Store::load(&path).unwrap().checked, 42);
        assert_eq!(Store::load(&dir.join("state.xml.bak")).unwrap().checked, 638_000_000_000_000_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tour_settings_and_queue_keep_their_own_roots() {
        let mut state = sample_state();
        state.settings.auto_tour = true;
        state.settings.concert_folders = true;
        state.settings.concert_pattern = "[%date%] %CITY% & %venue%".into();
        state.jobs[0].concert = true;
        state.settings.tour_folders.insert("Pre & post".into(),r"Shows\01 - A & B".into());
        state.jobs[0].collection = Some(r"D:\Original".into());
        let again = from_xml(&to_xml(&state)).unwrap();
        assert_eq!(again.settings,state.settings);
        assert!(again.jobs[0].concert);
        assert_eq!(again.jobs[0].collection,state.jobs[0].collection);
        assert_eq!(again.jobs[0].root,state.jobs[0].root);
        assert!(again.jobs[0].check_destination().is_err());
    }

    #[test]
    fn job_validation_and_names() {
        let mut j = Job::new(
            "https://media.dmlive.wiki/downloads/a%20b.zip".into(),
            "a b.zip".into(),
            "D:\\Concerts".into(),
            false,
        );
        assert!(j.validate().is_ok());
        assert_eq!(j.folder(), PathBuf::from("D:\\Concerts\\a b"));
        assert_eq!(j.target(), PathBuf::from("D:\\Concerts\\a b.zip"));
        j.name = "other.zip".into();
        assert!(j.validate().is_err());
        j.name = "a b.zip".into();
        j.root = "relative".into();
        assert!(j.validate().is_err());
        j.root = "D:\\Concerts".into();
        j.id = "not-a-guid".into();
        assert!(j.validate().is_err());
    }
}
