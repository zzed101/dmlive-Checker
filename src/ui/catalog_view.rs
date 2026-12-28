//! Cached display data and a virtual Windows list for the Recordings tab.
//! Win32 owns selection and scrolling. Rust owns every display string.
use super::{app::App, ctl, metadata::Metadata, technical::Details};
use crate::{state::Package, util};
use std::{cmp::{Ordering, Reverse}, collections::HashSet, rc::Rc};
use windows_sys::Win32::{Graphics::Gdi::InvalidateRect, UI::{Controls::*, WindowsAndMessaging::*}};

pub struct Record {
    pub name: String,
    raw_title: String,
    page: Option<String>,
    pub title: String,
    pub meta: Metadata,
    extra: [String; 5],
    search: String,
    name_key: String,
    title_key: String,
    sizes: [Option<u64>; 2],
}

impl Record {
    pub fn new(p: &Package, meta: Metadata, details: &Details) -> Self {
        let title = p.display_title();
        let extra = details.fields();
        let mut search = [&p.name, &p.title, &title].map(String::as_str).join("\n");
        for value in meta.fields().into_iter()
            .chain(extra.iter().map(String::as_str))
            .chain(details.master())
            .chain(details.multitrack().then_some("multitrack"))
        {
            search.push('\n');
            search.push_str(value);
        }
        Self {
            name: p.name.clone(), raw_title: p.title.clone(), page: p.page.clone(),
            title, meta, extra, search: search.to_lowercase(),
            name_key: p.name.to_lowercase(), title_key: p.title.to_lowercase(),
            sizes: [details.size(false), details.size(true)],
        }
    }

    pub fn facet(&self, field: usize) -> &str {
        match field {
            0 => self.meta.tour,
            1 => self.meta.format,
            2 => self.meta.source,
            3 => &self.extra[0],
            4 => &self.extra[1],
            5 if self.extra[2] == "—" => "Unknown",
            5 => &self.extra[2],
            _ => super::filters::SIZE_BANDS[match self.sizes[0] {
                Some(0..100_000_000) => 0,
                Some(100_000_000..500_000_000) => 1,
                Some(500_000_000..1_000_000_000) => 2,
                Some(1_000_000_000..5_000_000_000) => 3,
                Some(_) => 4,
                None => 5,
            }],
        }
    }

    pub fn in_scope(&self, p: &Package, mode: i32, term: &str, queued: &HashSet<String>, reliable: bool) -> bool {
        let show = match mode {
            1 => p.found.is_none() && reliable,
            2 => p.unread,
            3 => p.found.is_some(),
            4 => p.has_zip,
            5 => p.is_folder,
            6 => queued.contains(&self.name_key),
            _ => true,
        };
        show && (term.is_empty() || self.search.contains(term))
    }

    pub fn matches_package(&self, p: &Package) -> bool {
        self.name == p.name && self.raw_title == p.title && self.page == p.page
    }
}

pub struct CatRow {
    pub pkg: usize,
    record: Rc<Record>,
    pub status: &'static str,
    status_key: &'static str,
    pub unread: bool,
    pub found: bool,
    pub missing: bool,
}

impl std::ops::Deref for CatRow {
    type Target = Record;
    fn deref(&self) -> &Record { &self.record }
}

impl CatRow {
    pub fn text(&self, field: usize) -> &str {
        match field {
            0 => self.status,
            1 => &self.title,
            2 => &self.name,
            3..=5 => self.meta.fields()[field - 3],
            _ => &self.extra[field - 6],
        }
    }

    fn key(&self, field: usize) -> &str {
        match field {
            0 => self.status_key,
            1 => &self.title_key,
            2 => &self.name_key,
            _ => self.text(field),
        }
    }

    fn compare(&self, other: &Self, field: usize, asc: bool) -> Ordering {
        let order = if matches!(field, 9 | 10) {
            match (self.sizes[field-9], other.sizes[field-9]) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(_), None) => return Ordering::Less,
                (None, Some(_)) => return Ordering::Greater,
                _ => Ordering::Equal,
            }
        } else {
            self.key(field).cmp(other.key(field))
        };
        (if asc {order} else {order.reverse()}).then_with(||self.title_key.cmp(&other.title_key))
    }
}

impl App {
    pub fn visible_recordings(&self, mode: i32, term: &str, queued: &HashSet<String>) -> Vec<CatRow> {
        let mut rows = Vec::with_capacity(self.state.packages.len());
        for (i,p) in self.state.packages.iter().enumerate() {
            let record = self.advanced.record(i);
            let found = p.found.is_some();
            let missing = !found && self.reliable();
            let pending = !queued.is_empty() && queued.contains(&record.name_key);
            if !record.in_scope(p, mode, term, queued, self.reliable())
                || !self.advanced.matches(record) { continue; }
            let labels = if p.is_folder && p.has_zip {["Folder + ZIP","New · Both"]}
              else if found {
                if p.is_folder {["Folder","New · Folder"]} else {["ZIP","New · ZIP"]}
            } else if pending {["In queue","New · In queue"]}
              else if missing {["Missing","New · Missing"]}
              else {["Unknown","New · Unknown"]};
            rows.push(CatRow {
                pkg: i, record: Rc::clone(record), status: labels[p.unread as usize],
                status_key: labels[0],
                unread: p.unread, found, missing: missing && !pending,
            });
        }
        let priority = |row: &CatRow| (!row.unread, Reverse(self.state.packages[row.pkg].discovered));
        rows.sort_by(|a,b| {
            let priority_order = if self.explicit_sort {Ordering::Equal} else {priority(a).cmp(&priority(b))};
            priority_order.then_with(||a.compare(b, self.order as usize, self.ascending))
        });
        rows
    }

    pub unsafe fn publish_recordings(&mut self, rows: Vec<CatRow>, preserve_top: bool) {
        let list = self.items;
        let old = std::mem::replace(&mut self.cat_rows, rows);
        let selected = ctl::list_selected(list);
        let names: HashSet<&str> = selected.iter().filter_map(|&i| old.get(i))
            .map(|r| r.name_key.as_str()).collect();
        let focus = SendMessageW(list, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize);
        let focused = old.get(focus as usize).map(|r| &r.name_key);
        self.rebuilding = true;
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        // Clear stale indices before the list changes size. A hidden selection
        // must never become a different download after a filter or sort.
        if !selected.is_empty() || focused.is_some() {
            ctl::list_select_rows(list, &[]);
        }
        SendMessageW(list, LVM_SETITEMCOUNT, self.cat_rows.len(), LVSICF_NOSCROLL as isize);
        if !names.is_empty() || focused.is_some() {
            for (i,row) in self.cat_rows.iter().enumerate() {
                let mut state = LVITEMW::default();
                if names.contains(row.name_key.as_str()) {state.state |= LVIS_SELECTED;}
                if focused == Some(&row.name_key) {state.state |= LVIS_FOCUSED;}
                if state.state != 0 {
                    state.stateMask = state.state;
                    SendMessageW(list, LVM_SETITEMSTATE, i, &state as *const _ as isize);
                }
            }
        }
        if !preserve_top && !self.cat_rows.is_empty() {ctl::list_ensure_visible(list,0);}
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        self.rebuilding = false;
        InvalidateRect(list, std::ptr::null(), 0);
    }

    pub fn recording_tip(&self, i: usize) -> Option<String> {
        let row = self.cat_rows.get(i)?;
        let p = self.state.packages.get(row.pkg)?;
        let meta = row.meta;
        let extra = &row.extra;
        let details = self.advanced.details.get(&row.name)?;
        let mut tip = format!("{}\n{}\n{}  ·  {}  ·  {}", p.title, p.name, meta.tour, meta.source, meta.format);
        if meta.from_page {
            tip.push_str("\nRecording type from DM Live source categories");
        }
        if let Some(found) = &p.found {
            tip.push('\n');
            tip.push_str(found);
        }

        tip.push_str(&format!("\nCodec: {}   Source format: {}   Quality: {}\nZipped: {}   Unzipped: {}",
            extra[0], extra[1], extra[2], extra[3], extra[4]));
        if let Some(master)=details.master() { tip.push_str(&format!("\nSource file in lineage: {master}")); }
        if details.size(false).is_some() { tip.push_str("\nZipped size from the wiki"); }
        if let Some(bytes)=details.size(true) {
            let origin=if details.folder_size {"Folder contents"} else {"ZIP contents"};
            tip.push_str(&format!("\n{origin}: {} bytes",util::format_int_grouped(bytes as i64)));
        }
        Some(tip)
    }
}
