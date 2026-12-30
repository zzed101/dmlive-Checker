//! Main window state, UI construction, catalog display and menu actions.

use super::base::*;
use super::ctl::{self, BtnKind, Fg, LabelBg, ListKind};
use super::proc::PanelKind;
use super::*;
use windows_sys::Win32::UI::Controls::*;
use crate::catalog::Disk;
use crate::links;
use crate::state::{Appearance, Job, Package, State, PRODUCT_NAME, VERSION_LINE};
use crate::util;
use std::collections::HashSet;
use std::path::Path;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::catalog_view::CatRow;

pub struct JobRow {
    pub tone: Fg,
    pub cols: [String; 6],
    pub tip: String,
}

pub struct App {
    pub hwnd: HWND,
    pub inst: HINSTANCE,
    pub bar: HWND,
    pub logo: HWND,
    pub catalog: HWND,
    pub downloads: HWND,
    pub line1: HWND,
    pub bottom_line: HWND,
    pub status: HWND,
    pub rec_tab: HWND,
    pub dl_tab: HWND,
    pub check_btn: HWND,
    pub add_btn: HWND,
    pub settings_btn: HWND,
    pub record_cols: columns::Columns,
    pub download_cols: columns::Columns,
    pub advanced: filters::Filters,
    pub sources: sources::Cache,
    pub source_pending: bool,
    pub metadata_cache: Option<Box<technical::Cache>>,
    pub store_error: Option<String>,
    pub reader_progress: Option<crate::wiki::offline::Progress>,
    pub reader_rescan: bool,
    pub filter: HWND,
    pub search: HWND,
    pub local_summary: HWND,
    pub items: HWND,
    pub placeholder: HWND,
    pub dl_btn: HWND,
    pub page_btn: HWND,
    pub show_btn: HWND,
    pub seen_btn: HWND,
    pub rescan_btn: HWND,
    pub parallel_spin: HWND,
    pub parallel_edit: HWND,
    pub lanes_spin: HWND,
    pub lanes_edit: HWND,
    pub auto: HWND,
    pub jobs: HWND,
    pub empty_queue: HWND,
    pub progress: HWND,
    pub job_note: HWND,
    pub pause_btn: HWND,
    pub resume_btn: HWND,
    pub remove_btn: HWND,
    pub open_job_btn: HWND,
    pub clear_btn: HWND,
    pub main_layout: Vec<LayoutItem>,
    pub min_w: i32,
    pub min_h: i32,
    pub state: State,
    pub file: String,
    pub disk: Disk,
    pub index_error: Option<String>,
    pub save_error: Option<String>,
    pub scanning: bool,
    pub pending_local: bool,
    pub pending_check: bool,
    pub quitting: bool,
    pub rebuilding: bool,
    pub showing_jobs: bool,
    catalog_dirty: bool,
    pub editing: bool,
    pub tray_start: bool,
    pub transfer_alert: bool,
    pub order: i32,
    pub ascending: bool,
    pub explicit_sort: bool,
    pub cat_rows: Vec<CatRow>,
    pub job_rows: Vec<JobRow>,
    pub tray: tray::Tray,
    pub haccel: HACCEL,
    pub live_on: bool,
    pub schedule_on: bool,
    pub quit_started: Option<std::time::Instant>,
    pub job_speed_state: Vec<(i64, u64, f64)>,
    pub job_ids: Vec<String>,
    pub closing: bool,
}

pub fn now_counter() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

impl App {
    pub fn new(state: State, file: String, tray_start: bool) -> App {
        App {
            hwnd: std::ptr::null_mut(),
            inst: std::ptr::null_mut(),
            bar: std::ptr::null_mut(),
            logo: std::ptr::null_mut(),
            catalog: std::ptr::null_mut(),
            downloads: std::ptr::null_mut(),
            line1: std::ptr::null_mut(),
            bottom_line: std::ptr::null_mut(),
            status: std::ptr::null_mut(),
            rec_tab: std::ptr::null_mut(),
            dl_tab: std::ptr::null_mut(),
            check_btn: std::ptr::null_mut(),
            add_btn: std::ptr::null_mut(),
            settings_btn: std::ptr::null_mut(),
            filter: std::ptr::null_mut(),
            search: std::ptr::null_mut(),
            local_summary: std::ptr::null_mut(),
            items: std::ptr::null_mut(),
            placeholder: std::ptr::null_mut(),
            dl_btn: std::ptr::null_mut(),
            page_btn: std::ptr::null_mut(),
            show_btn: std::ptr::null_mut(),
            seen_btn: std::ptr::null_mut(),
            rescan_btn: std::ptr::null_mut(),
            parallel_spin: std::ptr::null_mut(),
            parallel_edit: std::ptr::null_mut(),
            lanes_spin: std::ptr::null_mut(),
            lanes_edit: std::ptr::null_mut(),
            auto: std::ptr::null_mut(),
            jobs: std::ptr::null_mut(),
            empty_queue: std::ptr::null_mut(),
            progress: std::ptr::null_mut(),
            job_note: std::ptr::null_mut(),
            pause_btn: std::ptr::null_mut(),
            resume_btn: std::ptr::null_mut(),
            remove_btn: std::ptr::null_mut(),
            open_job_btn: std::ptr::null_mut(),
            clear_btn: std::ptr::null_mut(),
            main_layout: Vec::new(),
            min_w: 0,
            min_h: 0,
            record_cols: columns::Columns::load(&file, false),
            download_cols: columns::Columns::load(&file, true),
            advanced: filters::Filters::default(),
            sources: sources::Cache::load(&file),
            source_pending: false,
            metadata_cache: Some(Box::default()),
            store_error: None,
            reader_progress: None,
            reader_rescan: false,
            state,
            file,
            disk: Disk::default(),
            index_error: None,
            save_error: None,
            scanning: false,
            pending_local: false,
            pending_check: false,
            quitting: false,
            rebuilding: false,
            showing_jobs: false,
            catalog_dirty: true,
            editing: false,
            tray_start,
            transfer_alert: false,
            order: 1,
            ascending: false,
            explicit_sort: false,
            cat_rows: Vec::new(),
            job_rows: Vec::new(),
            tray: tray::Tray::default(),
            haccel: std::ptr::null_mut(),
            live_on: false,
            schedule_on: false,
            quit_started: None,
            job_speed_state: Vec::new(),
            job_ids: Vec::new(),
            closing: false,
        }
    }

    pub fn create_window(&mut self) -> Result<(), String> {
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            self.inst = inst;
            proc::register_classes(inst);
            let class = util::wide("DmLiveMain");
            let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
            let mut rc = RECT { left: 0, top: 0, right: d(1250), bottom: d(570) };
            AdjustWindowRectEx(&mut rc, style, 0, 0);
            let mut wa = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut core::ffi::c_void, 0);
            if wa.right <= wa.left || wa.bottom <= wa.top {
                wa = RECT { left: 0, top: 0, right: 1024, bottom: 768 };
            }
            // Leave room for all six fields without forcing a maximized window.
            let w = (rc.right - rc.left).min((wa.right - wa.left - d(48)).max(d(786)));
            let h = (rc.bottom - rc.top).min((wa.bottom - wa.top - d(48)).max(d(416)));
            let x = wa.left + ((wa.right - wa.left) - w) / 2;
            let y = wa.top + ((wa.bottom - wa.top) - h) / 2;
            let mut minrc = RECT { left: 0, top: 0, right: d(774), bottom: d(368) };
            AdjustWindowRectEx(&mut minrc, style, 0, 0);
            self.min_w = minrc.right - minrc.left;
            self.min_h = minrc.bottom - minrc.top;
            let title = util::wide(&format!("{PRODUCT_NAME} {}", crate::state::VERSION));
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                x,
                y,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err("Could not create the main window.".into());
            }
            self.hwnd = hwnd;
            apply_title_theme(hwnd);
            tray::tips_init();
            self.build_ui();
            self.recolor(self.state.settings.theme);
            Ok(())
        }
    }

    fn make_panel(&self, parent: HWND, kind: PanelKind, base_w: i32, base_h: i32) -> HWND {
        unsafe { proc::create_panel(parent, self.inst, kind, d(base_w), d(base_h)) }
    }

    unsafe fn build_ui(&mut self) {
        let inst = self.inst;
        let main = self.hwnd;
        // Top bar: panel, logo, tabs and command buttons.
        self.bar = self.make_panel(main, PanelKind::Surface, 854, 48);
        let mut bl: Vec<LayoutItem> = Vec::new();
        self.logo = proc::create_logo(self.bar, inst);
        ctl::place(self.logo, 8, 3, 42, 42, A_DEFAULT, &mut bl);
        self.rec_tab = ctl::new_button(self.bar, inst, ID_TAB_REC as usize, "Recordings", BtnKind::Tab, true);
        ctl::place(self.rec_tab, 56, 1, 164, 47, A_DEFAULT, &mut bl);
        self.dl_tab = ctl::new_button(self.bar, inst, ID_TAB_DL as usize, "Downloads", BtnKind::Tab, false);
        ctl::place(self.dl_tab, 220, 1, 164, 47, A_DEFAULT, &mut bl);
        self.check_btn = ctl::new_button(self.bar, inst, ID_BTN_CHECK as usize, "Check now", BtnKind::Normal, false);
        ctl::place(self.check_btn, 502, 10, 106, 28, A_RIGHT, &mut bl);
        self.add_btn = ctl::new_button(self.bar, inst, ID_BTN_ADD as usize, "Add link…", BtnKind::Normal, false);
        ctl::place(self.add_btn, 618, 10, 106, 28, A_RIGHT, &mut bl);
        self.settings_btn = ctl::new_button(self.bar, inst, ID_BTN_SETTINGS as usize, "Settings", BtnKind::Normal, false);
        ctl::place(self.settings_btn, 734, 10, 106, 28, A_RIGHT, &mut bl);
        proc::set_panel_layout(self.bar, bl);

        // Top-level children.
        let mut ml: Vec<LayoutItem> = Vec::new();
        ctl::place(self.bar, 0, 0, 854, 48, A_ACROSS, &mut ml);
        self.line1 = self.make_panel(main, PanelKind::Line, 854, 1);
        ctl::place(self.line1, 0, 48, 854, 1, A_ACROSS, &mut ml);
        self.catalog = self.make_panel(main, PanelKind::Surface, 854, 417);
        ctl::place(self.catalog, 0, 49, 854, 417, A_FULL, &mut ml);
        self.downloads = self.make_panel(main, PanelKind::Surface, 854, 417);
        ctl::place(self.downloads, 0, 49, 854, 417, A_FULL, &mut ml);
        self.bottom_line = self.make_panel(main, PanelKind::Line, 854, 1);
        ctl::place(self.bottom_line, 0, 466, 854, 1, A_BOTTOM | AR, &mut ml);
        self.status = ctl::new_label(
            main,
            inst,
            ID_STATUS as usize,
            "",
            false,
            Fg::Muted,
            LabelBg::Surface,
            Align::Left,
            true,
            ID_STATUS,
        );
        ctl::place(self.status, 12, 470, 830, 22, A_BOTTOM | AR, &mut ml);
        self.main_layout = ml;

        ShowWindow(self.downloads, SW_HIDE);
        self.build_catalog();
        self.build_monitor();

        // Tooltips.
        tray::tip_add(self.logo, VERSION_LINE);
        tray::tip_add(self.advanced.toggle, "Filter by tour, source, format, codec, quality or ZIP size");
        tray::tip_add(self.search, "Search recordings, tours, sources and ZIP names (Ctrl+F)");
        tray::tip_add(self.check_btn, "Refresh the wiki index and scan your collection (F5)");
        tray::tip_add(self.status, "Click for scan details and shortcuts");

        let rc = box_of(main);
        layout_children(&self.main_layout, d(854), d(496), rc.right, rc.bottom);
        self.style_tabs(false);
    }

    unsafe fn build_catalog(&mut self) {
        let inst = self.inst;
        let p = self.catalog;
        let mut l: Vec<LayoutItem> = Vec::new();
        self.filter = ctl::new_combo(
            p,
            inst,
            ID_FILTER as usize,
            &["All packages", "Missing", "New releases", "On disk", "ZIP", "Folder", "In queue"],
        );
        ctl::place(self.filter, 14, 12, 134, 25 + 7 * 19 + 4, A_DEFAULT, &mut l);
        self.search = ctl::new_edit(p, inst, ID_SEARCH as usize, 0, Some("Search by date, venue, source or ZIP name"), false);
        ctl::place(self.search, 158, 12, 200, 24, A_ACROSS, &mut l);
        self.advanced.create(p, inst, &mut l);
        self.local_summary = ctl::new_label(
            p,
            inst,
            0,
            "",
            false,
            Fg::Muted,
            LabelBg::Surface,
            Align::Right,
            false,
            0,
        );
        ctl::place(self.local_summary, 470, 11, 371, 24, A_RIGHT, &mut l);
        self.items = ctl::new_fastlist(
            p,
            inst,
            ID_ITEMS as usize,
            ListKind::Catalog,
            &self.record_cols.definitions(),
        );
        self.record_cols.apply(self.items);
        ctl::place(self.items, 0, 47, 854, 317, A_FULL, &mut l);
        // Placeholder paints over the list area when no rows are shown.
        self.placeholder = ctl::new_label(p, inst, 0, "", false, Fg::Muted, LabelBg::Paper, Align::Center, false, 0);
        ctl::place(self.placeholder, 0, 76, 854, 285, A_FULL, &mut l);
        self.dl_btn = ctl::new_button(p, inst, ID_BTN_DOWNLOAD as usize, "Download", BtnKind::Primary, false);
        ctl::place(self.dl_btn, 14, 376, 120, 28, A_BOTTOM, &mut l);
        self.page_btn = ctl::new_button(p, inst, ID_BTN_OPENPAGE as usize, "Open page", BtnKind::Normal, false);
        ctl::place(self.page_btn, 144, 376, 120, 28, A_BOTTOM, &mut l);
        self.show_btn = ctl::new_button(p, inst, ID_BTN_SHOW as usize, "Show folder", BtnKind::Normal, false);
        ctl::place(self.show_btn, 274, 376, 120, 28, A_BOTTOM, &mut l);
        let find = ctl::new_button(p, inst, ID_FIND_ZIPS as usize, "Find and extract ZIPs…", BtnKind::Normal, false);
        ctl::place(find, 404, 376, 168, 28, A_BOTTOM, &mut l);
        self.seen_btn = ctl::new_button(p, inst, ID_BTN_SEEN as usize, "Mark all seen", BtnKind::Normal, false);
        ctl::place(self.seen_btn, 582, 376, 124, 28, A_BOTTOMRIGHT, &mut l);
        self.rescan_btn = ctl::new_button(p, inst, ID_BTN_RESCAN as usize, "Rescan folder", BtnKind::Normal, false);
        ctl::place(self.rescan_btn, 716, 376, 124, 28, A_BOTTOMRIGHT, &mut l);
        proc::set_panel_layout(p, l);
        ctl::set_enabled(self.dl_btn, false);
        ctl::set_enabled(self.page_btn, false);
        ctl::set_enabled(self.show_btn, false);
        ctl::set_enabled(self.seen_btn, false);
    }

    unsafe fn build_monitor(&mut self) {
        let inst = self.inst;
        let p = self.downloads;
        let mut l: Vec<LayoutItem> = Vec::new();
        let s = self.state.settings.clone();
        let l1 = ctl::new_label(p, inst, 0, "Parallel files", false, Fg::Muted, LabelBg::Surface, Align::Left, false, 0);
        ctl::place(l1, 12, 11, 82, 24, A_DEFAULT, &mut l);
        let (pe, ps) = ctl::new_spin(p, inst, ID_PARALLEL_EDIT as usize, ID_PARALLEL_SPIN as usize, 1, 5, s.simultaneous);
        self.parallel_edit = pe;
        self.parallel_spin = ps;
        ctl::place_spin(pe, ps, 98, 12, 50, &mut l);
        let l2 = ctl::new_label(p, inst, 0, "Connections per file", false, Fg::Muted, LabelBg::Surface, Align::Left, false, 0);
        ctl::place(l2, 169, 11, 134, 24, A_DEFAULT, &mut l);
        let (le, ls) = ctl::new_spin(p, inst, ID_LANES_EDIT as usize, ID_LANES_SPIN as usize, 1, 5, s.connections);
        self.lanes_edit = le;
        self.lanes_spin = ls;
        ctl::place_spin(le, ls, 305, 12, 50, &mut l);
        self.auto = ctl::new_check(p, inst, ID_CHECK_AUTO as usize, "Auto-extract ZIPs", s.extract);
        ctl::place(self.auto, 379, 11, 161, 24, A_DEFAULT, &mut l);
        let b1 = ctl::new_button(p, inst, ID_BTN_PAUSEALL as usize, "Pause all", BtnKind::Normal, false);
        ctl::place(b1, 630, 9, 100, 28, A_RIGHT, &mut l);
        let b2 = ctl::new_button(p, inst, ID_BTN_RESUMEALL as usize, "Resume all", BtnKind::Normal, false);
        ctl::place(b2, 740, 9, 100, 28, A_RIGHT, &mut l);
        let hint = ctl::new_label(p, inst, ID_LIMIT_HINT as usize, "", false, Fg::Muted, LabelBg::Surface, Align::Left, false, 0);
        ctl::place(hint, 12, 39, 828, 22, A_ACROSS, &mut l);
        self.jobs = ctl::new_fastlist(
            p,
            inst,
            ID_JOBS as usize,
            ListKind::Jobs,
            &self.download_cols.definitions(),
        );
        self.download_cols.apply(self.jobs);
        ctl::place(self.jobs, 0, 66, 854, 262, A_FULL, &mut l);
        self.empty_queue = ctl::new_label(
            p,
            inst,
            0,
            "Select a recording and choose Download, or use Add link.",
            false,
            Fg::Muted,
            LabelBg::Paper,
            Align::Center,
            false,
            0,
        );
        ctl::place(self.empty_queue, 0, 95, 854, 230, A_FULL, &mut l);
        // Native progress bar, hidden until a selected job has a known size.
        let pclass = util::wide("msctls_progress32");
        let prog = CreateWindowExW(
            0,
            pclass.as_ptr(),
            std::ptr::null(),
            WS_CHILD | PBS_SMOOTH,
            0,
            0,
            10,
            10,
            p,
            ID_PROGRESS as usize as HMENU,
            inst,
            std::ptr::null(),
        );
        SendMessageW(prog, PBM_SETRANGE32, 0, 1000);
        SendMessageW(prog, PBM_SETPOS, 0, 0);
        ctl::skin_progress(prog);
        self.progress = prog;
        ctl::place(prog, 0, 328, 854, 6, A_BOTTOM | AR, &mut l);
        self.job_note = ctl::new_label(p, inst, ID_JOB_NOTE as usize, "", false, Fg::Muted, LabelBg::Surface, Align::Left, true, ID_JOB_NOTE);
        ctl::place(self.job_note, 12, 337, 828, 27, A_BOTTOM | AR, &mut l);
        self.pause_btn = ctl::new_button(p, inst, ID_BTN_PAUSE as usize, "Pause", BtnKind::Normal, false);
        ctl::place(self.pause_btn, 14, 376, 112, 28, A_BOTTOM, &mut l);
        self.resume_btn = ctl::new_button(p, inst, ID_BTN_RESUME as usize, "Resume", BtnKind::Normal, false);
        ctl::place(self.resume_btn, 136, 376, 112, 28, A_BOTTOM, &mut l);
        self.remove_btn = ctl::new_button(p, inst, ID_BTN_REMOVE as usize, "Remove", BtnKind::Normal, false);
        ctl::place(self.remove_btn, 258, 376, 112, 28, A_BOTTOM, &mut l);
        self.open_job_btn = ctl::new_button(p, inst, ID_BTN_OPENJOB as usize, "Show folder", BtnKind::Normal, false);
        ctl::place(self.open_job_btn, 380, 376, 112, 28, A_BOTTOM, &mut l);
        self.clear_btn = ctl::new_button(p, inst, ID_BTN_CLEAR as usize, "Clear finished", BtnKind::Normal, false);
        ctl::place(self.clear_btn, 706, 376, 134, 28, A_BOTTOMRIGHT, &mut l);
        proc::set_panel_layout(p, l);
        for b in [self.pause_btn, self.resume_btn, self.remove_btn, self.open_job_btn, self.clear_btn] {
            ctl::set_enabled(b, false);
        }
        ShowWindow(self.progress, SW_HIDE);
        tray::tip_add(b2, "Resume paused downloads and retry failed jobs.");
        tray::tip_add(self.auto, "Applies to unfinished downloads. Right-click a waiting or paused ZIP to override it.");
        tray::tip_add(self.lanes_edit, "Takes effect when a download starts or resumes.");
        tray::tip_add(self.parallel_edit, "Lower limits apply as current downloads finish.");
    }

    pub fn layout_main(&mut self) {
        unsafe {
            let rc = box_of(self.hwnd);
            layout_children(&self.main_layout, d(854), d(496), rc.right, rc.bottom);
        }
    }

    pub fn columns(&mut self) {
        unsafe { self.record_cols.fit(self.items); }
    }

    pub fn job_columns(&mut self) {
        unsafe { self.download_cols.fit(self.jobs); }
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }

    pub fn reliable(&self) -> bool {
        self.disk.available && self.disk.skipped == 0
    }

    pub fn in_queue(&self) -> HashSet<String> {
        self.state
            .jobs
            .iter()
            .filter(|j| !j.finished())
            .map(|j| j.name.to_lowercase())
            .collect()
    }

    pub fn search_text(&self) -> String {
        unsafe {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(self.search, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            util::from_wide(&buf[..n])
        }
    }

    pub fn filter_index(&self) -> i32 {
        unsafe { SendMessageW(self.filter, CB_GETCURSEL, 0, 0) as i32 }
    }

    pub fn clear_search(&mut self) {
        unsafe {
            let e = util::wide("");
            SetWindowTextW(self.search, e.as_ptr());
        }
    }

    pub fn fill(&mut self) {
        if self.rebuilding || self.quitting {
            return;
        }
        unsafe {
            let on_disk = self.state.packages.iter().filter(|p| p.found.is_some()).count();
            let total = self.state.packages.len();
            let unread = self.state.packages.iter().filter(|p| p.unread).count();
            let queued = self.in_queue();
            let missing = if self.reliable() {
                format!("{} missing", util::format_int_grouped((total - on_disk) as i64))
            } else if self.disk.problem.is_some() {
                "Scan incomplete".to_string()
            } else {
                "Scan pending".to_string()
            };
            ctl::button_label(self.rec_tab, &format!("Recordings  {}", util::format_int_grouped(total as i64)));
            ctl::button_label(self.dl_tab, &format!("Downloads  {}", queued.len()));
            tray::set_tip(&format!("{}  ·  {}  ·  {} queued", PRODUCT_NAME, missing, queued.len()));
            self.catalog_dirty = self.showing_jobs;
            if self.catalog_dirty {
                return;
            }
            self.advanced.refresh(&self.state.packages, &self.sources);
            let mode = self.filter_index();
            let filtered = self.advanced.active();
            let term = self.search_text().trim().to_lowercase();
            if self.advanced.open {
                self.advanced.facets(&self.state.packages, mode, &term, &queued, self.reliable());
            }
            let rows = self.visible_recordings(mode, &term, &queued);
            let shown = rows.len();
            let summary = format!(
                "{}{} on disk    ·    {}    ·    {} new",
                if filtered || !term.is_empty() || mode != 0 {
                    format!("{} shown    ·    ", util::format_int_grouped(shown as i64))
                } else {
                    String::new()
                },
                util::format_int_grouped(on_disk as i64),
                missing,
                util::format_int_grouped(unread as i64)
            );
            ctl::label_set_text(self.local_summary, &summary);
            self.publish_recordings(rows, term.is_empty() && mode == 0 && !filtered);
            ctl::label_show(self.placeholder, shown == 0);
            let ptext = if total == 0 {
                if self.index_error.is_none() {
                    "Waiting for the first index check.".to_string()
                } else {
                    "No cached index. Check your connection and click Check now.".to_string()
                }
            } else if filtered {
                "No matches. Try a different search or clear the filters.".to_string()
            } else if !term.is_empty() {
                "No matching recordings.".to_string()
            } else if mode == 1 {
                if self.reliable() {
                    "All indexed packages are on disk.".to_string()
                } else {
                    "A complete folder scan is needed to show missing packages.".to_string()
                }
            } else if mode == 2 {
                "No new recordings.".to_string()
            } else if mode == 3 {
                "No matching folders or ZIPs found.".to_string()
            } else if mode == 4 {
                "No local ZIP files found.".to_string()
            } else if mode == 5 {
                "No extracted folders found.".to_string()
            } else {
                "No indexed packages in the queue.".to_string()
            };
            ctl::label_set_text(self.placeholder, &ptext);
            ctl::set_enabled(self.seen_btn, unread > 0);
            self.columns();
            self.selected();
        }
    }

    pub fn selected_cat_indices(&self) -> Vec<usize> {
        unsafe { ctl::list_selected(self.items) }
    }

    pub fn selected_cat_packages(&self) -> Vec<usize> {
        self.selected_cat_indices()
            .into_iter()
            .filter_map(|i| self.cat_rows.get(i).map(|r| r.pkg))
            .collect()
    }

    pub fn selected(&mut self) {
        let queued = self.in_queue();
        let sel = self.selected_cat_packages();
        let n = sel
            .iter()
            .filter(|&&i| self.state.packages[i].found.is_none() && !queued.contains(&self.state.packages[i].name.to_lowercase()))
            .count();
        let label = if n > 1 { format!("Download ({n})") } else { "Download".to_string() };
        ctl::button_label(self.dl_btn, &label);
        ctl::set_enabled(self.dl_btn, n > 0 && self.disk.available);
        let page = sel.len() == 1 && self.state.packages[sel[0]].page.is_some();
        ctl::set_enabled(self.page_btn, page);
        let show = sel.len() == 1 && self.state.packages[sel[0]].found.is_some();
        ctl::set_enabled(self.show_btn, show);
    }

    pub fn style_tabs(&mut self, queue: bool) {
        ctl::button_active(self.rec_tab, !queue);
        ctl::button_active(self.dl_tab, queue);
    }

    pub fn tab_to(&mut self, queue: bool) {
        unsafe {
            if queue == self.showing_jobs {
                if queue { self.update_jobs(); }
                return;
            }
            self.showing_jobs = queue;
            let (outgoing, incoming) = if queue {
                self.update_jobs();
                (self.catalog, self.downloads)
            } else {
                if self.catalog_dirty { self.fill(); }
                (self.downloads, self.catalog)
            };
            if IsChild(outgoing, GetFocus()) != 0 {
                SetFocus(if queue { self.dl_tab } else { self.rec_tab });
            }
            self.style_tabs(queue);
            // Both pages occupy the same rectangle. Avoid erasing the parent
            // between the hide and show, then publish the finished page.
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW;
            SetWindowPos(outgoing, std::ptr::null_mut(), 0, 0, 0, 0, flags | SWP_HIDEWINDOW);
            SetWindowPos(incoming, std::ptr::null_mut(), 0, 0, 0, 0, flags | SWP_SHOWWINDOW);
            invalidate_tree(incoming);
        }
    }

    pub fn save(&mut self) {
        let path = std::path::Path::new(&self.file);
        match crate::state::Store::save(path, &self.state) {
            Ok(()) => {
                self.save_error = None;
            }
            Err(e) => {
                let msg = e.to_string();
                if self.save_error.is_none() && self.visible() {
                    dialogs::error_box(self.hwnd, &format!("Could not save your settings or queue.\n\n{msg}"));
                }
                self.save_error = Some(msg);
            }
        }
    }

    pub fn restore(&mut self) {
        if self.quitting {
            return;
        }
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(self.hwnd);
        }
        if self.showing_jobs { self.update_jobs(); }
    }

    pub fn copy_lines(&self, values: Vec<String>) {
        let s = values.join("\r\n");
        if !s.is_empty() {
            util::copy_to_clipboard(self.hwnd, &s);
        }
    }

    pub fn open_folder(&self, path: &str) {
        unsafe {
            if !Path::new(path).is_dir() {
                dialogs::error_box(self.hwnd, &format!("Folder not available: {path}"));
                return;
            }
            let op = util::wide("open");
            let w = util::wide(path);
            let r = ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
            if r as isize <= 32 {
                dialogs::error_box(self.hwnd, &format!("Could not open folder: {path}"));
            }
        }
    }

    pub fn open_url(&self, url: &str) {
        unsafe {
            let op = util::wide("open");
            let w = util::wide(url);
            let r = ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
            if r as isize <= 32 {
                dialogs::error_box(self.hwnd, &format!("Could not open link: {url}"));
            }
        }
    }

    pub fn source(&mut self) {
        if let Some(&i) = self.selected_cat_packages().first() {
            if let Some(u) = links::source_url(self.state.packages[i].page.as_deref()) {
                self.open_url(&u);
            }
        }
    }

    pub fn show_selected(&mut self) {
        let sel = self.selected_cat_packages();
        for i in sel {
            if let Some(found) = self.state.packages[i].found.clone() {
                let dir = if Path::new(&found).is_dir() {
                    found
                } else {
                    Path::new(&found).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or(found)
                };
                self.open_folder(&dir);
                return;
            }
        }
    }

    pub fn mark_seen(&mut self, all: bool) {
        if all {
            for p in &mut self.state.packages {
                p.unread = false;
            }
        } else {
            for i in self.selected_cat_packages() {
                self.state.packages[i].unread = false;
            }
        }
        self.save();
        self.fill();
    }

    pub fn queue_selection(&mut self) {
        unsafe {
            if IsWindowEnabled(self.dl_btn) == 0 {
                return;
            }
        }
        if !self.reliable()
            && !dialogs::confirm(
                self.hwnd,
                "Some folders couldn’t be checked. Queue these ZIPs even if you already have copies?",
            )
        {
            return;
        }
        let queued = self.in_queue();
        let sel = self.selected_cat_packages();
        let pkgs: Vec<Package> = sel
            .into_iter()
            .filter_map(|i| self.state.packages.get(i))
            .filter(|p| p.found.is_none() && !queued.contains(&p.name.to_lowercase()))
            .cloned()
            .collect();
        self.enqueue(pkgs);
    }

    pub fn add_link(&mut self) {
        if self.editing || !self.state.configured || self.quitting {
            return;
        }
        self.editing = true;
        let result = dialogs::add_dialog(self.hwnd);
        self.editing = false;
        if let Some(pkgs) = result {
            self.enqueue(pkgs);
        }
    }

    pub fn enqueue(&mut self, packages: Vec<Package>) {
        if packages.len() > 5 {
            let count = packages.len();
            // The wiki rounds each package independently. Never present an
            // incomplete sum as the space required for the entire selection.
            let total = packages.iter().try_fold(0i64, |sum, p| {
                let bytes = self.advanced.details.get(&p.name)?.size(false)?;
                sum.checked_add(i64::try_from(bytes).ok()?)
            });
            let note = match total {
                Some(bytes) => format!("The ZIP files total about {} according to DM Live.", util::size_text(bytes)),
                None => "The total download size is unknown.".to_owned(),
            };
            let extra = if self.state.settings.extract { " Extracting them takes additional space." } else { "" };
            if !dialogs::confirm(self.hwnd, &format!("Queue {count} ZIP files?\n\n{note}{extra}")) {
                return;
            }
        }
        let mut queued = self.in_queue();
        let mut jobs = Vec::new();
        let mut destinations = std::collections::HashMap::new();
        let settings = &self.state.settings;
        let indexed: std::collections::HashMap<_,_> = self.state.packages.iter()
            .map(|p| (p.name.as_str(),p)).collect();
        for p in packages {
            if !queued.insert(p.name.to_lowercase()) || self.disk.matches(&p.name).is_some() {
                continue;
            }
            // Pasted links may not carry the source title. Use the same
            // classification as the catalogue whenever there is a match.
            let source = indexed.get(p.name.as_str()).copied().unwrap_or(&p);
            let tour = self.sources.resolve(source).tour;
            let root = match destinations.entry(tour).or_insert_with(||tours::destination(settings,tour)) {
                Ok(root) => root.clone(),
                Err(e) => {
                    dialogs::error_box(self.hwnd,&format!("{tour}\n{e}\n\nCheck the assignment in Settings. No new downloads were queued."));
                    return;
                }
            };
            let exists = |dir: &str| Path::new(dir).join(&p.name).exists()
                || Path::new(dir).join(links::stem_of(&p.name)).exists();
            if exists(&root) || (root != settings.folder && exists(&settings.folder)) { continue; }
            let concert = settings.concert_folders.then(|| tours::concert_folder(source)).flatten();
            let destination = if let Some(event) = &concert {
                let name = match naming::render(&settings.concert_pattern, event) {
                    Ok(name) => name,
                    Err(message) => {
                        dialogs::error_box(self.hwnd, &format!("{event}\n{message}\nCheck the concert folder pattern in Settings."));
                        return;
                    }
                };
                let path = Path::new(&root).join(name).to_string_lossy().into_owned();
                if exists(&path) { continue; }
                path
            } else { root };
            let routed = destination != settings.folder;
            let mut job = Job::new(p.url, p.name, destination, settings.extract);
            if routed { job.collection = Some(settings.folder.clone()); }
            job.delete_zip = settings.extract && settings.delete_zip;
            job.concert = concert.is_some();
            jobs.push(job);
        }
        if jobs.is_empty() {
            dialogs::error_box(self.hwnd, "These packages are already on disk or in the queue.");
            return;
        }
        self.state.jobs.extend(jobs);
        self.save();
        self.tab_to(true);
        self.fill();
        self.pump();
        unsafe {
            let n = self.state.jobs.len();
            if n > 0 && self.job_rows.len() == n {
                self.rebuilding = true;
                ctl::list_select_only(self.jobs, (n - 1) as i32);
                ctl::list_set_focus_row(self.jobs, (n - 1) as i32);
                self.rebuilding = false;
                self.job_selected();
            }
        }
    }

    // ------------------------------------------------------------- theme

    pub fn recolor(&mut self, mode: Appearance) {
        set_theme(mode);
        unsafe {
            apply_title_theme(self.hwnd);
            for h in [self.search, self.parallel_edit, self.lanes_edit, self.filter].into_iter().chain(self.advanced.combos) {
                apply_era_theme(h);
            }
            for list in [self.items, self.jobs] {
                apply_era_theme(list);
                ctl::apply_list_colors(list);
                ctl::theme_tooltip(SendMessageW(list, LVM_GETTOOLTIPS, 0, 0) as HWND);
            }
            tray::theme_tips();
            dialogs::refresh_open_dialog();
            invalidate_tree(self.hwnd);
        }
    }

    pub fn recheck_system_theme(&mut self) {
        let mode = dialogs::preview_mode().unwrap_or(self.state.settings.theme);
        if !self.quitting && mode == Appearance::System && resolve_dark(mode) != is_dark() {
            self.recolor(mode);
        }
    }

    // ------------------------------------------------------------- commands

    pub fn on_command(&mut self, id: u32, code: u32, ctl_hwnd: HWND) {
        const EN_CHANGE: u32 = 0x0300;
        const EN_KILLFOCUS: u32 = 0x0200;
        const BN_CLICKED: u32 = 0;
        const CBN_SELCHANGE: u32 = 1;
        let _ = ctl_hwnd;
        match id {
            ID_TAB_REC => self.tab_to(false),
            ID_TAB_DL => self.tab_to(true),
            ID_BTN_CHECK => self.scan(true),
            ID_BTN_ADD => self.add_link(),
            ID_BTN_SETTINGS => self.open_settings(),
            ID_ADVANCED if code == BN_CLICKED => unsafe { self.toggle_filters(); },
            ID_TOUR | ID_FORMAT | ID_SOURCE | ID_CODEC | ID_MEDIUM | ID_QUALITY | ID_ZIP_SIZE if code == CBN_SELCHANGE => {
                unsafe { self.advanced.choose(false); }
                self.fill();
            }
            ID_CLEAR_FILTERS if code == BN_CLICKED => {
                unsafe { self.advanced.choose(true); }
                self.fill();
            }
            ID_FILTER if code == CBN_SELCHANGE => self.fill(),
            ID_SEARCH if code == EN_CHANGE => self.fill(),
            ID_PARALLEL_EDIT if code == EN_CHANGE => self.on_numeric_change(true, false),
            ID_PARALLEL_EDIT if code == EN_KILLFOCUS => self.on_numeric_change(true, true),
            ID_LANES_EDIT if code == EN_CHANGE => self.on_numeric_change(false, false),
            ID_LANES_EDIT if code == EN_KILLFOCUS => self.on_numeric_change(false, true),
            ID_CHECK_AUTO if code == BN_CLICKED => {
                self.state.settings.extract = unsafe { ctl::check_get(self.auto) };
                if !self.state.settings.extract { self.state.settings.delete_zip = false; }
                self.sync_extraction();
                self.update_jobs();
                self.save();
            }
            ID_BTN_PAUSEALL => self.pause_all(),
            ID_BTN_RESUMEALL => self.resume_all(),
            ID_BTN_PAUSE => self.pause_selected(),
            ID_BTN_RESUME => self.resume_selected(),
            ID_BTN_REMOVE => self.remove_jobs(),
            ID_BTN_OPENJOB => self.open_job(),
            ID_BTN_CLEAR => self.clear_finished(),
            ID_FIND_ZIPS => unsafe { dialogs::organize::extract(self.hwnd, self.state.settings.clone()); },
            ID_BTN_DOWNLOAD => self.queue_selection(),
            ID_BTN_OPENPAGE => self.source(),
            ID_BTN_SHOW => self.show_selected(),
            ID_BTN_SEEN => self.mark_seen(true),
            ID_BTN_RESCAN => self.scan(false),
            ID_STATUS => self.details(),
            ID_JOB_NOTE => {
                if !self.selected_job_indices().is_empty() {
                    self.job_details();
                }
            }
            CMD_CHECK => self.scan(true),
            CMD_FIND => unsafe {
                self.tab_to(false);
                SetFocus(self.search);
                SendMessageW(self.search, EM_SETSEL, 0, -1);
            },
            CMD_ADDLINK => self.add_link(),
            CMD_ESC if !dialogs::modal_active() => unsafe {
                if GetFocus() == self.search && GetWindowTextLengthW(self.search) > 0 {
                    self.clear_search();
                } else {
                    ShowWindow(self.hwnd, SW_HIDE);
                }
            },
            _ => {}
        }
    }

    fn on_numeric_change(&mut self, parallel: bool, clamp: bool) {
        unsafe {
            let (edit, spin) = if parallel {
                (self.parallel_edit, self.parallel_spin)
            } else {
                (self.lanes_edit, self.lanes_spin)
            };
            if clamp {
                ctl::numeric_clamp(edit, spin);
            }
            let mut buf = [0u16; 32];
            let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            let text = util::from_wide(&buf[..n]);
            let v = match text.trim().parse::<i32>() {
                Ok(v) => v,
                Err(_) => return,
            };
            if parallel {
                if (1..=5).contains(&v) && v != self.state.settings.simultaneous {
                    self.state.settings.simultaneous = v;
                    self.save();
                    self.pump();
                }
            } else if (1..=5).contains(&v) && v != self.state.settings.connections {
                self.state.settings.connections = v;
                self.save();
                self.update_jobs();
            }
        }
    }

    pub fn on_spin_delta(&mut self, spin: HWND, pos: i32, delta: i32) -> bool {
        // Returns true when the change is allowed.
        let (which, min, max) = if spin == self.parallel_spin {
            (true, 1, 5)
        } else if spin == self.lanes_spin {
            (false, 1, 5)
        } else {
            return false;
        };
        let new = pos + delta;
        if new < min || new > max {
            return false;
        }
        if which {
            if self.state.settings.simultaneous != new {
                self.state.settings.simultaneous = new;
                self.save();
                self.pump();
            }
        } else if self.state.settings.connections != new {
            self.state.settings.connections = new;
            self.save();
            self.update_jobs();
        }
        true
    }

    pub fn on_menu(&mut self, cmd: u32) {
        match cmd {
            M_TRAY_OPEN => {
                self.restore();
                self.tab_to(false);
            }
            M_TRAY_DOWNLOADS => {
                self.restore();
                self.tab_to(true);
            }
            M_TRAY_CHECK => self.scan(true),
            M_TRAY_ADDLINK => {
                self.restore();
                self.add_link();
            }
            M_TRAY_COLLECTION => {
                let folder = self.state.settings.folder.clone();
                self.open_folder(&folder);
            }
            M_TRAY_PAUSEALL => self.pause_all(),
            M_TRAY_RESUMEALL => self.resume_all(),
            M_TRAY_SETTINGS => {
                self.restore();
                self.open_settings();
            }
            M_TRAY_EXIT => self.start_quit(),
            M_CAT_DOWNLOAD => self.queue_selection(),
            M_CAT_PAGE => self.source(),
            M_CAT_CONCERT | M_READ_SOURCE | M_READ_CONCERT => {
                let sel = self.selected_cat_packages();
                if sel.len() != 1 || self.editing || self.quitting { return; }
                let pkg = &self.state.packages[sel[0]];
                let concert = crate::wiki::Page::concert(pkg);
                if cmd == M_CAT_CONCERT {
                    if let Some(page) = concert { self.open_url(&page.url); }
                } else {
                    let recording = crate::wiki::Page::recording(pkg);
                    let active = usize::from(cmd == M_READ_CONCERT);
                    let pages = [recording, concert];
                    if pages[active].is_none() { return; }
                    self.editing = true;
                    dialogs::reader::show(self.hwnd, pages, active, Path::new(&self.file).with_file_name("wiki"));
                    self.editing = false;
                }
            }
            M_TOUR_FOLDER => {
                let selected = self.selected_cat_packages();
                let [index] = selected.as_slice() else { return };
                let tour = self.sources.resolve(&self.state.packages[*index]).tour;
                let settings = &self.state.settings;
                if let Some(relative) = settings.tour_folders.get(tour) {
                    match crate::state::tour_destination(&settings.folder,Path::new(relative)) {
                        Ok(path) => self.open_folder(&path.to_string_lossy()),
                        Err(e) => dialogs::error_box(self.hwnd,&e),
                    }
                }
            }
            M_CAT_SHOW => self.show_selected(),
            M_CAT_COPYURL => {
                let urls: Vec<String> = self
                    .selected_cat_packages()
                    .into_iter()
                    .map(|i| self.state.packages[i].url.clone())
                    .collect();
                self.copy_lines(urls);
            }
            M_CAT_COPYNAME => {
                let names: Vec<String> = self
                    .selected_cat_packages()
                    .into_iter()
                    .map(|i| self.state.packages[i].name.clone())
                    .collect();
                self.copy_lines(names);
            }
            M_CAT_SEEN => self.mark_seen(false),
            M_JOB_DETAILS => self.job_details(),
            M_JOB_COPYURL => {
                let urls: Vec<String> = self
                    .selected_job_indices()
                    .into_iter()
                    .filter_map(|i| self.state.jobs.get(i).map(|j| j.url.clone()))
                    .collect();
                self.copy_lines(urls);
            }
            M_JOB_EXTRACT => self.set_extract(Some(true)),
            M_JOB_KEEPZIP => self.set_extract(Some(false)),
            M_JOB_DEFAULT => self.set_extract(None),
            M_JOB_SAVED => self.extract_saved(),
            _ => {}
        }
    }

    pub fn open_settings(&mut self) {
        if unsafe { dialogs::organize::busy() } {
            dialogs::info_box(self.hwnd,"Finish extraction before changing collection settings.");
            return;
        }
        let bulk = dialogs::organize::window();
        if !bulk.is_null() { unsafe {dialogs::close_dialog(bulk);} }
        if self.editing || self.quitting || dialogs::modal_active() {
            return;
        }
        self.editing = true;
        let first = !self.state.configured;
        let old = self.state.settings.clone();
        let result = dialogs::settings_dialog(self.hwnd, &old, first);
        match result {
            None => {
                if !self.state.configured {
                    self.quitting = true;
                    self.closing = true;
                    unsafe {
                        DestroyWindow(self.hwnd);
                    }
                }
            }
            Some(new_opts) => {
                let changed = !old.folder.eq_ignore_ascii_case(&new_opts.folder);
                let review = !first && !changed && !self.state.packages.is_empty() &&
                    ((new_opts.auto_tour && !old.auto_tour) || (new_opts.concert_folders && !old.concert_folders));
                self.state.settings = new_opts;
                self.sync_extraction();
                self.state.configured = true;
                if changed {
                    self.disk = Disk::default();
                    // Stale sizes and file types must not follow the user to a different collection.
                    self.advanced.generation += 1;
                    self.advanced.details.clear();
                    self.advanced.invalidate();
                    for p in &mut self.state.packages {
                        p.found = None;
                        p.is_folder = false;
                        p.has_zip = false;
                        p.last_local = 0;
                    }
                }
                unsafe {
                    let checked = self.state.settings.extract;
                    SendMessageW(self.auto, BM_SETCHECK, if checked { 1 } else { 0 }, 0);
                }
                if changed { self.fill(); }
                self.save();
                self.start_timer();
                if first || changed {
                    self.scan(true);
                } else if !self.scanning {
                    self.status_update();
                }
                self.pump();
                if review && dialogs::confirm(self.hwnd,
                    "Review existing recordings for the new folder layout? You can also do this later under Settings → Review moves.") {
                    unsafe { dialogs::organize::show(self.hwnd, self.state.settings.clone()); }
                }
            }
        }
        self.editing = false;
        if !self.quitting {
            let mode = self.state.settings.theme;
            if resolve_dark(mode) != is_dark() { self.recolor(mode); }
        }
    }

    pub fn create_accel(&self) -> HACCEL {
        unsafe {
            let acc = [
                ACCEL { fVirt: FVIRTKEY, key: VK_F5 as u16, cmd: CMD_CHECK as u16 },
                ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'F' as u16, cmd: CMD_FIND as u16 },
                ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'L' as u16, cmd: CMD_ADDLINK as u16 },
                ACCEL { fVirt: FVIRTKEY, key: VK_ESCAPE as u16, cmd: CMD_ESC as u16 },
            ];
            CreateAcceleratorTableW(acc.as_ptr(), acc.len() as i32)
        }
    }

    pub fn cleanup_after_loop(&mut self) {
        unsafe {
            tray::remove();
            if !self.haccel.is_null() {
                DestroyAcceleratorTable(self.haccel);
                self.haccel = std::ptr::null_mut();
            }
            if self.schedule_on {
                KillTimer(self.hwnd, TIMER_SCHEDULE);
            }
            if self.live_on {
                KillTimer(self.hwnd, TIMER_LIVE);
            }
            if !self.quit_started.is_none() || !self.closing {
                KillTimer(self.hwnd, TIMER_QUIT);
            }
        }
    }
}

// ------------------------------------------------------------- static helpers

pub fn catalog_enter() {
    if let Some(a) = app_opt() {
        a.source();
    }
}

pub fn remove_jobs() {
    if let Some(a) = app_opt() {
        a.remove_jobs();
    }
}

pub fn select_all_list(kind: Option<ListKind>) {
    if let Some(a) = app_opt() {
        unsafe {
            match kind {
                Some(ListKind::Catalog) => {
                    a.rebuilding = true;
                    ctl::list_select_all(a.items);
                    a.rebuilding = false;
                    a.selected();
                }
                Some(ListKind::Jobs) => {
                    a.rebuilding = true;
                    ctl::list_select_all(a.jobs);
                    a.rebuilding = false;
                    a.job_selected();
                }
                Some(ListKind::Review) | None => {}
            }
        }
    }
}

pub fn copy_selected_links() {
    if let Some(a) = app_opt() {
        let urls: Vec<String> = a
            .selected_cat_packages()
            .into_iter()
            .map(|i| a.state.packages[i].url.clone())
            .collect();
        a.copy_lines(urls);
    }
}

pub fn on_list_resized(kind: Option<ListKind>) {
    if let Some(a) = app_opt() {
        match kind {
            Some(ListKind::Catalog) => a.columns(),
            Some(ListKind::Jobs) => a.job_columns(),
            Some(ListKind::Review) | None => {}
        }
    }
}

pub fn invalidate_tree(root: HWND) {
    if !root.is_null() {
        unsafe {
            RedrawWindow(root, std::ptr::null(), std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN | RDW_UPDATENOW);
        }
    }
}
