use super::{base::*, ctl::{self, BtnKind}, *};
use crate::state::Package;
use super::catalog_view::Record;
use std::{collections::HashSet, rc::Rc};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Default)]
pub struct Filters {
    pub toggle: HWND,
    pub combos: [HWND; 7],
    clear: HWND,
    pub open: bool,
    pub selected: [Option<String>; 7],
    options: [Vec<String>; 7],
    pub details: technical::Index,
    pub generation: u64,
    cache: Vec<Rc<Record>>,
}

const ANY: [&str; 7] = ["All tours", "All file formats", "All recording types",
    "All codecs", "All source formats", "All quality levels", "All ZIP sizes"];
pub const SIZE_BANDS: [&str; 6] = [
    "Under 100 MB", "100–<500 MB", "500 MB–<1 GB", "1–<5 GB", "5 GB or more", "Unknown"
];

const IDS: [u32; 7] = [ID_TOUR, ID_FORMAT, ID_SOURCE, ID_CODEC, ID_MEDIUM, ID_QUALITY, ID_ZIP_SIZE];

impl Filters {
    pub unsafe fn create(&mut self, parent: HWND, inst: HINSTANCE, l: &mut Vec<LayoutItem>) {
        self.toggle = ctl::new_button(parent, inst, ID_ADVANCED as usize, "Filters", BtnKind::Normal, false);
        ctl::place(self.toggle, 368, 11, 94, 26, A_RIGHT, l);
        // Keep related filters in the same column at the minimum window width.
        let positions = [(14,47,270), (294,47,142), (446,47,166),
                         (294,80,142), (14,80,270), (446,80,166), (622,80,128)];
        for (i, (x, y, w)) in positions.into_iter().enumerate() {
            let h = ctl::new_combo(parent, inst, IDS[i] as usize, &[ANY[i]]);
            ctl::place(h, x, y, w, 25 + 12 * 19 + 4, A_DEFAULT, l);
            ShowWindow(h, SW_HIDE);
            self.combos[i] = h;
        }
        self.clear = ctl::new_button(parent, inst, ID_CLEAR_FILTERS as usize, "Clear filters", BtnKind::Normal, false);
        ctl::place(self.clear, 622, 46, 128, 26, A_DEFAULT, l);
        ShowWindow(self.clear, SW_HIDE);
        self.update_button();
    }

    pub fn active(&self) -> bool { self.selected.iter().any(Option::is_some) }

    pub fn matches(&self, record: &Record) -> bool {
        self.selected.iter().enumerate()
            .all(|(i, value)| value.as_deref().is_none_or(|v| v == record.facet(i)))
    }

    pub fn record(&self, index: usize) -> &Rc<Record> { &self.cache[index] }

    pub fn invalidate(&mut self) { self.cache.clear(); }

    pub unsafe fn refresh(&mut self, packages: &[Package], sources: &sources::Cache) {
        if self.cache.len() == packages.len() && self.cache.iter().zip(packages)
            .all(|(record,p)| record.matches_package(p)) { return; }
        self.cache = packages.iter().map(|p| {
            let mut m = sources.resolve(p);
            let details = self.details.entry(p.name.clone()).or_insert_with(|| technical::Details::new(&p.name));
            m.format = details.format;
            Rc::new(Record::new(p, m, details))
        }).collect();
    }

    // Only offer values possible with the other filters, without hiding
    // alternatives in the field currently being changed.
    pub unsafe fn facets(&mut self, packages: &[Package], mode: i32, term: &str,
                         queued: &HashSet<String>, reliable: bool) {
        let mut sets: [HashSet<&str>; 7] = Default::default();
        for (p, row) in packages.iter().zip(&self.cache) {
            if !row.in_scope(p, mode, term, queued, reliable) { continue; }
            let mut mismatch = self.selected.iter().enumerate().filter_map(|(i,v)|
                v.as_deref().filter(|s| *s != row.facet(i)).map(|_| i));
            match (mismatch.next(), mismatch.next()) {
                (None, _) => for (i, set) in sets.iter_mut().enumerate() { set.insert(row.facet(i)); },
                (Some(i), None) => { sets[i].insert(row.facet(i)); }
                _ => {}
            }
        }
        for (i, mut set) in sets.into_iter().enumerate() {
            if let Some(current) = &self.selected[i] { set.insert(current); }
            let mut values: Vec<_> = set.into_iter().collect();
            if i == 6 {
                values.sort_unstable_by_key(|s| SIZE_BANDS.iter().position(|v| v==s));
            } else {
                values.sort_unstable();
            }
            values.insert(0, ANY[i]);
            if self.options[i].iter().map(String::as_str).eq(values.iter().copied()) { continue; }
            let current = self.selected[i].as_deref().and_then(|v| values.iter().position(|&s| s==v)).unwrap_or(0);
            ctl::reset_combo(self.combos[i], &values, current);
            self.options[i] = values.into_iter().map(str::to_owned).collect();
        }
    }

    pub unsafe fn choose(&mut self, clear: bool) {
        for (i, &h) in self.combos.iter().enumerate() {
            if clear { ctl::combo_select(h, 0); }
            let n = SendMessageW(h, CB_GETCURSEL, 0, 0);
            self.selected[i] = if n > 0 { self.options[i].get(n as usize).cloned() } else { None };
        }
        self.update_button();
    }

    fn update_button(&self) {
        let n = self.selected.iter().flatten().count();
        let label = if n == 0 { "Filters".to_string() } else { format!("Filters ({n})") };
        let arrow = if self.open { "▲" } else { "▼" };
        let kind = if n > 0 { BtnKind::Primary } else { BtnKind::Normal };
        ctl::button_set(self.toggle, &format!("{label}  {arrow}"), kind, false);
        ctl::set_enabled(self.clear, n > 0);
    }
}

impl App {
    pub unsafe fn toggle_filters(&mut self) {
        let f = &mut self.advanced;
        f.open = !f.open;
        let ptr = GetWindowLongPtrW(self.catalog, GWLP_USERDATA) as *mut proc::PanelData;
        let mut layout = (*ptr).layout.borrow().clone();
        let offset = if f.open { d(68) } else { -d(68) };
        for item in &mut layout {
            if item.hwnd == self.items || item.hwnd == self.placeholder {
                item.y += offset;
                item.h -= offset;
            }
        }
        for h in f.combos.into_iter().chain([f.clear]) {
            ShowWindow(h, if f.open { SW_SHOWNA } else { SW_HIDE });
        }
        proc::set_panel_layout(self.catalog, layout);
        f.update_button();
        if f.open { self.fill(); }
        app::invalidate_tree(self.catalog);
    }
}
