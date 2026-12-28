//! Native subitem indices, logical fields and visual order are independent.
//! Hidden fields have no native divider or hit target.
use super::{app::App, base::*, ctl, menu};
use std::io::Write;
use std::path::Path;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CATALOG: [&str; 11] = ["Status", "Recording", "ZIP package", "Tour", "File format", "Recording type",
    "Codec", "Source format", "Quality", "Zipped size", "Unzipped size"];
const JOBS: [&str; 6] = ["ZIP package", "Status", "Progress", "Received / total", "Speed", "ETA"];
const TOGGLE: u32 = 1700;
const FIT: u32 = 1730;
const RESET: u32 = 1731;

pub struct Columns {
    jobs: bool,
    pub fields: Vec<usize>, // subitem -> field
    order: Vec<usize>,     // display order including hidden fields
    widths: Vec<i32>,      // design pixels
    manual: bool,
}

impl Columns {
    fn default_for(jobs: bool) -> Self {
        Self {
            jobs,
            fields: (0..6).collect(),
            order: if jobs { vec![0,1,2,3,4,5] } else { vec![0,1,3,5,7,4,6,8,9,10,2] },
            widths: if jobs { vec![185,108,76,161,96,75] } else { vec![112,170,132,142,88,108,94,162,138,109,119] },
            manual: false,
        }
    }

    fn labels(&self) -> &'static [&'static str] { if self.jobs { &JOBS } else { &CATALOG } }

    fn parse(jobs: bool, data: &str) -> Option<Self> {
        let nums = data.split_whitespace().map(str::parse::<i32>).collect::<Result<Vec<_>,_>>().ok()?;
        let n = match nums.len() {
            14 => 6, // original layouts
            24 if !jobs => 11,
            _ => return None,
        };
        if !(1..(1<<n)).contains(&nums[0]) || !(0..=1).contains(&nums[1]) {
            return None;
        }
        let mut c = Self::default_for(jobs);
        c.fields = (0..n).filter(|i| nums[0] & (1 << *i) != 0).collect();
        c.order = (0..c.labels().len()).collect();
        c.manual = nums[1] == 1;
        for i in 0..n {
            if !nums[2..2+n].contains(&(i as i32)) || !(36..=8192).contains(&nums[2+n+i]) {
                return None;
            }
            c.order[i] = nums[2+i] as usize;
            c.widths[i] = nums[2+n+i];
        }
        Some(c)
    }

    pub fn load(file: &str, jobs: bool) -> Self {
        std::fs::read_to_string(Path::new(file).with_file_name("columns.txt")).ok()
            .and_then(|s| Self::parse(jobs, s.lines().nth(jobs as usize)?))
            .unwrap_or_else(|| Self::default_for(jobs))
    }

    fn encode(&self) -> String {
        let mask: i32 = self.fields.iter().map(|&f| 1 << f).sum();
        let mut line = format!("{} {}", mask, self.manual as i32);
        for n in self.order.iter().map(|&i| i as i32).chain(self.widths.iter().copied()) {
            line.push_str(&format!(" {n}"));
        }
        line
    }

    pub fn definitions(&self) -> Vec<(&'static str, i32)> {
        self.fields.iter().map(|&i| (self.labels()[i], self.widths[i])).collect()
    }

    pub unsafe fn apply(&self, list: HWND) {
        let order: Vec<i32> = self.order.iter().filter_map(|i|
            self.fields.iter().position(|v| v == i).map(|p| p as i32)).collect();
        SendMessageW(list, LVM_SETCOLUMNORDERARRAY, order.len(), order.as_ptr() as LPARAM);
        ctl::set_manual(list, self.manual);
        self.fit(list);
    }

    pub unsafe fn fit(&self, list: HWND) {
        if list.is_null() || ctl::is_manual(list) { return; }
        let mut widths: Vec<i32> = self.fields.iter().map(|&i| {
            let min = if !self.jobs && self.fields.len() > 6 {
                match i { 1 => 244, 2 => 268, 3 => 168, 7 => 162, _ => 0 }
            } else { 0 };
            d(self.widths[i].max(min))
        }).collect();
        let extra = (box_of(list).right - widths.iter().sum::<i32>()).max(0);
        let weights: Vec<i32> = self.fields.iter().map(|&i|
            if self.jobs { [5,0,0,1,0,0][i] } else { [0,5,4,2,0,0,0,0,0,0,0][i] }).collect();
        let total: i32 = weights.iter().sum();
        let mut rest = extra;
        for (i, weight) in weights.iter().enumerate() {
            let portion = extra * weight / total.max(1);
            let portion = if !self.jobs && self.fields[i] == 3 && self.fields.len() > 1 {
                portion.min(d(110))
            } else { portion };
            widths[i] += portion;
            rest -= portion;
        }
        let stretch = weights.iter().position(|&w| w > 0).unwrap_or(widths.len()-1);
        widths[stretch] += rest;
        ctl::list_set_columns(list, &widths);
    }

    unsafe fn capture(&mut self, list: HWND) {
        if list.is_null() { return; }
        let mut slots = vec![0i32; self.fields.len()];
        if SendMessageW(list, LVM_GETCOLUMNORDERARRAY, self.fields.len(), slots.as_mut_ptr() as LPARAM) != 0 {
            let mut active = slots.iter().map(|&i| self.fields[i as usize]);
            for i in &mut self.order {
                if self.fields.contains(i) { *i = active.next().unwrap(); }
            }
        }
        self.manual = ctl::is_manual(list);
        if self.manual {
            for (slot, &field) in self.fields.iter().enumerate() {
                let w = SendMessageW(list, LVM_GETCOLUMNWIDTH, slot, 0);
                self.widths[field] = ((w as f64 / scale()).round() as i32).clamp(36,8192);
            }
        }
    }

    fn change(&mut self, cmd: u32) {
        match cmd {
            RESET => *self = Self::default_for(self.jobs),
            FIT => {
                self.manual = false;
                self.widths = Self::default_for(self.jobs).widths;
            }
            _ if (TOGGLE..TOGGLE+self.labels().len() as u32).contains(&cmd) => {
                let id = (cmd - TOGGLE) as usize;
                if self.fields.contains(&id) {
                    if self.fields.len() > 1 { self.fields.retain(|i| *i != id); }
                } else {
                    self.fields.push(id);
                    self.fields.sort_unstable();
                }
            }
            _ => {}
        }
    }
}

impl App {
    pub fn save_columns(&mut self) {
        unsafe {
            self.record_cols.capture(self.items);
            self.download_cols.capture(self.jobs);
        }
        let data = format!("{}\n{}\n", self.record_cols.encode(), self.download_cols.encode());
        let path = Path::new(&self.file).with_file_name("columns.txt");
        if std::fs::read_to_string(&path).ok().as_ref() != Some(&data) {
            if let Err(e) = crate::util::atomic_write(&path, false, |f| f.write_all(data.as_bytes())) {
                self.save_error = Some(format!("Could not save column layout. {e}"));
            }
        }
    }

    pub unsafe fn column_menu(&mut self, list: HWND, pt: POINT) {
        let jobs = list == self.jobs;
        let c = if jobs { &mut self.download_cols } else { &mut self.record_cols };
        c.capture(list);
        let mut entries = Vec::new();
        for &i in &c.order {
            let checked = c.fields.contains(&i);
            let mut item = menu::item(TOGGLE+i as u32, c.labels()[i], !checked || c.fields.len() > 1);
            item.checked = checked;
            entries.push(item);
        }
        entries.push(menu::sep());
        entries.push(menu::item(FIT, "Fit columns to window", true));
        entries.push(menu::item(RESET, "Restore default columns", true));
        let Some(cmd) = menu::show(self.hwnd, pt.x, pt.y, &entries) else { return };
        c.change(cmd);
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        ctl::replace_columns(list, &c.definitions());
        c.apply(list);
        // The Recordings list requests text by slot on demand.
        if jobs {
            for (n, row) in self.job_rows.iter().enumerate() {
                for (slot, &i) in c.fields.iter().enumerate() {
                    ctl::list_set_sub(list, n as i32, slot as i32, &row.cols[i]);
                }
            }
        }
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        ctl::redraw_columns(list);
        self.save_columns();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_layout_and_new_fields() {
        let mut c = Columns::parse(false, "59 1 1 0 3 5 4 2 110 200 300 150 90 108").unwrap();
        assert_eq!(c.fields, [0,1,3,4,5]);
        for id in 6..11 { c.change(TOGGLE+id); }
        let restored = Columns::parse(false, &c.encode()).unwrap();
        assert_eq!(restored.fields, c.fields);
        assert_eq!(restored.order, c.order);
        assert_eq!(restored.widths[2], 300);
        assert!(Columns::parse(true, &c.encode()).is_none());
    }
    #[test]
    fn hidden_reordered_columns_round_trip() {
        let mut c = Columns::default_for(false);
        c.order.swap(0,10);
        c.change(TOGGLE+2);
        c.manual = true;
        c.widths[2] = 452;
        let mut saved = Columns::parse(false, &c.encode()).unwrap();
        assert_eq!(saved.fields, [0,1,3,4,5]);
        saved.change(TOGGLE+2);
        assert_eq!(saved.order[0], 2);
        assert_eq!(saved.widths[2], 452);
        for id in 0..6 { saved.change(TOGGLE+id); }
        assert_eq!(saved.fields.len(), 1);
        saved.change(RESET);
        assert_eq!(saved.fields.len(), 6);
        assert!(Columns::parse(true, "bad").is_none());
    }
}
