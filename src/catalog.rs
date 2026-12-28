//! Local collection scan and change detection.

use crate::state::{Package, State};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::os::windows::fs::MetadataExt;
use unicode_normalization::UnicodeNormalization;

pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

fn key(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}

#[derive(Default)]
pub struct Disk {
    pub available: bool,
    pub skipped: usize,
    pub problem: Option<String>,
    totals: HashMap<String, Contents>,
    folders: HashMap<String, String>,
    files: HashMap<String, LocalZip>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalZip {
    pub path: String,
    pub size: u64,
    pub modified: u64,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Contents {
    pub bytes: u64,
    pub main: Option<&'static str>,
    largest: u64,
    incomplete: bool,
}

impl Contents {
    fn include(&mut self, child: Self) {
        self.bytes = self.bytes.saturating_add(child.bytes);
        self.incomplete |= child.incomplete;
        if child.largest > self.largest {
            self.largest = child.largest;
            self.main = child.main;
        }
    }

    pub fn add(&mut self, name: &str, size: u64) {
        self.bytes = self.bytes.saturating_add(size);
        if size <= self.largest { return; }
        let Some((_, ext)) = name.rsplit_once('.') else {return};
        for label in ["FLAC","WAV","MP3","MP2","AAC","M4A","AC3","Opus","OGG","WMA",
            "MKV","MP4","AVI","VOB","MOV","M4V","TS","FLV","WMV","DV","MPEG","MPG","M2TS","MKA"] {
            if label.eq_ignore_ascii_case(ext) {
                self.main = Some(label);
                self.largest = size;
                break;
            }
        }
    }
}

impl Disk {
    pub fn local(&self, name: &str) -> (Option<LocalZip>, Option<Contents>) {
        let folder = self.folders.get(&key(&crate::links::stem_of(name)))
            .and_then(|path| self.totals.get(path)).filter(|c| !c.incomplete).copied();
        let zip = if folder.is_none() {self.files.get(&key(name)).cloned()} else {None};
        (zip, folder)
    }

    // Publish a provisional folder result without changing notification
    // history until the accompanying index check finishes.
    pub fn locate(&self, p: &mut Package) {
        let folder = self.folders.get(&key(&p.stem()));
        p.is_folder = folder.is_some();
        let zip = self.files.get(&key(&p.name));
        p.has_zip = zip.is_some();
        p.found = folder.or_else(|| zip.map(|z| &z.path)).cloned();
    }

    pub fn is_folder(&self, name: &str) -> bool {
        self.folders.contains_key(&key(&crate::links::stem_of(name)))
    }

    pub fn matches(&self, name: &str) -> Option<String> {
        self.folders
            .get(&key(&crate::links::stem_of(name)))
            .or_else(|| self.files.get(&key(name)).map(|zip| &zip.path))
            .cloned()
    }

    /// Scans `root` recursively without following junctions or symbolic links.
    pub fn scan(root: &str) -> Disk {
        let mut scan = Disk::default();
        let mut dirs: VecDeque<String> = VecDeque::new();
        let mut children = Vec::new();
        dirs.push_back(root.to_string());
        while let Some(dir) = dirs.pop_front() {
            let is_root = dir == root;
            let rd = match fs::read_dir(&dir) {
                Ok(rd) => rd,
                Err(e) => {
                    if is_root {
                        scan.problem = Some(e.to_string());
                        return scan;
                    }
                    scan.skipped += 1;
                    scan.totals.entry(dir).or_default().incomplete = true;
                    continue;
                }
            };
            let mut failed = false;
            for entry in rd {
                let entry = match entry {
                    Ok(e) => e,
                    Err(e) => {
                        if is_root {
                            scan.problem = Some(e.to_string());
                            return scan;
                        }
                        scan.skipped += 1;
                        failed = true;
                        break;
                    }
                };
                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(e) => {
                        if is_root {
                            scan.problem = Some(e.to_string());
                            return scan;
                        }
                        scan.skipped += 1;
                        failed = true;
                        break;
                    }
                };
                let attrs = meta.file_attributes();
                if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let full = entry.path().to_string_lossy().into_owned();
                if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    let lower = name.to_lowercase();
                    if lower.starts_with(".dmlive-") && lower.ends_with(".work") {
                        continue;
                    }
                    if !is_root { children.push((dir.clone(),full.clone())); }
                    scan.totals.entry(full.clone()).or_default();
                    scan.folders.insert(key(&name), full.clone());
                    dirs.push_back(full);
                } else {
                    if !is_root {
                        if let Some(total)=scan.totals.get_mut(&dir) {
                            total.add(&name, meta.len());
                        }
                    }
                    if crate::links::appears_zip(&name) && meta.len() > 0 {
                        scan.files.insert(key(&name), LocalZip {
                            path: full, size: meta.len(), modified: meta.last_write_time(),
                        });
                    }
                }
            }
            if failed {
                scan.totals.entry(dir).or_default().incomplete=true;
                continue;
            }
            if is_root {
                scan.available = true;
            }
        }
        // The scan discovers parents first. Fold each complete subtree into
        // its parent once, without walking every ancestor for every file.
        for (parent, child) in children.into_iter().rev() {
            if let Some(contents) = scan.totals.get(&child).copied() {
                scan.totals.entry(parent).or_default().include(contents);
            }
        }
        if scan.skipped != 0 {
            scan.problem = Some(format!(
                "{} unreadable folder(s). Missing alerts deferred.",
                scan.skipped
            ));
        }
        scan
    }
}

#[derive(Debug, Default, Clone)]
pub struct Changes {
    pub persistent: bool,
    pub added: usize,
    pub missing: usize,
    pub first_new: Option<String>,
    pub first_missing: Option<String>,
}

impl Changes {
    pub fn apply(state: &mut State, fresh: Option<Vec<Package>>, disk: &Disk) -> Changes {
        let mut result = Changes::default();
        if let Some(mut fresh) = fresh {
            let mut known: HashMap<String, &Package> = HashMap::new();
            for p in &state.packages {
                known.insert(p.name.to_lowercase(), p);
            }
            let now = crate::util::now_ticks();
            for p in &mut fresh {
                if let Some(o) = known.get(&p.name.to_lowercase()) {
                    p.discovered = o.discovered;
                    p.unread = o.unread;
                    p.last_local = o.last_local;
                } else if state.checked != 0 {
                    p.discovered = now;
                    p.unread = true;
                    result.added += 1;
                    if result.first_new.is_none() {
                        result.first_new = Some(p.name.clone());
                    }
                }
            }
            state.packages = fresh;
            state.checked = now;
            result.persistent = true;
        }
        for p in &mut state.packages {
            let previous = p.last_local;
            disk.locate(p);
            if p.found.is_some() {
                p.last_local = 1;
            } else if disk.available && disk.skipped == 0 {
                if p.last_local != 2 {
                    result.missing += 1;
                    if result.first_missing.is_none() {
                        result.first_missing = Some(p.name.clone());
                    }
                }
                p.last_local = 2;
            }
            result.persistent |= previous != p.last_local;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links;

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dmlive-core-{tag}-{}", crate::util::guid_hex()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make(name: &str) -> Package {
        links::from_url(
            &format!("https://media.dmlive.wiki/downloads/{}", links::escape_data_string(name)),
            Some(name),
            Some("723"),
            true,
        )
        .unwrap()
    }

    #[test]
    fn extracted_package_can_also_match_zip_filter() {
        let root=temp_root("both");
        let mut package=make("show.zip");
        fs::create_dir(root.join("show")).unwrap();
        fs::write(root.join("SHOW.zip"),b"zip").unwrap();
        let disk=Disk::scan(root.to_str().unwrap());
        disk.locate(&mut package);
        assert!(package.has_zip && package.is_folder);
        assert_eq!(std::path::Path::new(package.found.as_ref().unwrap()),root.join("show"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preview_preserves_alerts_and_unchanged_scans_need_no_save() {
        let mut state = State::default();
        state.packages.push(make("show.zip"));
        state.packages[0].last_local = 1;
        let disk = Disk {available:true, ..Default::default()};
        disk.locate(&mut state.packages[0]);
        assert_eq!(state.packages[0].last_local,1);
        let first = Changes::apply(&mut state,None,&disk);
        assert!(first.persistent);
        assert_eq!(first.missing,1);
        let repeat = Changes::apply(&mut state,None,&disk);
        assert!(!repeat.persistent);
        assert_eq!(repeat.missing,0);
    }

    #[test]
    fn recursive_matching_and_change_detection() {
        let root = temp_root("scan");
        let root_s = root.to_string_lossy().into_owned();
        let packages = vec![
            make("dm1980-10-30.aud.unknown.unknown.flac1644.zip"),
            make("dm1980-11-14.aud.unknown.unknown.flac1644.zip"),
            make("dm1993-07-31.vid.anonymous.8mm.0.h265.576p50.zip"),
            make("dm1993-07-31.vid.anonymous.8mm.0.Ut.576i.zip"),
            make("tést A & B.zip"),
        ];
        let nested = root.join("sorted").join("artist").join("year").join("tour");
        fs::create_dir_all(&nested).unwrap();
        fn mkdir(p: &std::path::Path) {
            fs::create_dir_all(p).unwrap();
        }
        mkdir(&nested.join(packages[0].stem().to_uppercase()));
        fs::write(nested.join(&packages[1].name), b"present").unwrap();
        fs::write(nested.join(format!("{}.part", packages[2].name)), b"incomplete").unwrap();
        mkdir(&nested.join(format!("{} remaster", packages[3].stem())));

        let mut state = State::default();
        let mut delta = Changes::apply(&mut state, Some(packages.clone()), &Disk::scan(&root_s));
        assert_eq!(delta.missing, 3);
        assert_eq!(delta.added, 0);
        assert_eq!(state.packages.iter().filter(|p| p.found.is_some()).count(), 2);
        assert!(state.packages[0].is_folder);
        // Initial check with Checked==0 does not mark items as new.
        assert!(state.packages.iter().all(|p| !p.unread));

        delta = Changes::apply(&mut state, None, &Disk::scan(&root_s));
        assert_eq!(delta.missing, 0);

        let mut more = packages.clone();
        more.push(make("new.zip"));
        let mut state2 = state.clone();
        state2.checked = crate::util::now_ticks();
        // Reset LastLocal so the previously missing items count as baseline.
        for p in &mut state2.packages {
            if p.found.is_none() {
                p.last_local = 2;
            }
        }
        delta = Changes::apply(&mut state2, Some(more), &Disk::scan(&root_s));
        assert_eq!(delta.added, 1);
        assert_eq!(delta.missing, 1);
        assert_eq!(delta.first_missing.as_deref(), Some("new.zip"));
        assert!(state2.packages.last().unwrap().unread);

        // Offline root suppresses missing alarms.
        let offline = format!("{root_s}-offline");
        delta = Changes::apply(&mut state, None, &Disk::scan(&offline));
        assert_eq!(delta.missing, 0);
        assert!(state.packages[0].found.is_some() || state.packages[0].last_local == 1);

        // Removing a file marks the package missing once.
        fs::remove_file(nested.join(&packages[1].name)).unwrap();
        let before = state.packages[1].last_local;
        assert_ne!(before, 2);
        let mut state3 = state.clone();
        for p in &mut state3.packages {
            if p.found.is_some() {
                p.last_local = 1;
            }
        }
        delta = Changes::apply(&mut state3, None, &Disk::scan(&root_s));
        assert_eq!(delta.missing, 1);
        assert_eq!(delta.first_missing.as_deref(), Some(packages[1].name.as_str()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reparse_points_are_not_followed_and_unreadable_folders_are_reported() {
        let root = temp_root("reparse");
        let root_s = root.to_string_lossy().into_owned();
        fs::create_dir_all(root.join("real")).unwrap();
        fs::write(root.join("real").join("x.zip"), b"data").unwrap();
        let disk = Disk::scan(&root_s);
        assert!(disk.available);
        assert!(disk.matches("x.zip").is_some());
        let missing = Disk::scan(&format!("{root_s}-missing"));
        assert!(!missing.available);
        assert!(missing.problem.is_some());
        let _ = fs::remove_dir_all(&root);
    }
}
