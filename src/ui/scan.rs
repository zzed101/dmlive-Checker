//! Scanning, status line, details, timers and orderly shutdown.

use super::ctl::Fg;
use super::*;
use crate::catalog::{Changes, Disk};
use crate::links;
use crate::net;
use crate::state::{Package, PRODUCT_NAME};
use crate::util;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

impl App {
    pub fn start_timer(&mut self) {
        unsafe {
            if self.schedule_on {
                KillTimer(self.hwnd, TIMER_SCHEDULE);
            }
            let mins = self.state.settings.interval.clamp(15, 1440) as u32;
            SetTimer(self.hwnd, TIMER_SCHEDULE, mins.saturating_mul(60_000), None);
            self.schedule_on = true;
        }
    }

    pub fn scan(&mut self, online: bool) {
        if !self.state.configured || self.quitting {
            return;
        }
        if self.scanning {
            self.pending_local = true;
            self.pending_check |= online;
            return;
        }
        self.scanning = true;
        unsafe {
            ctl::set_enabled(self.check_btn, false);
            ctl::label_set_text(self.status, if online { "Checking DM Live…" } else { "Scanning folders…" });
            ctl::label_set_fg(self.status, Fg::Blue);
            if self.state.packages.is_empty() {
                ctl::label_set_text(
                    self.placeholder,
                    if online { "Reading the DM Live package index…" } else { "Scanning your collection…" },
                );
            }
        }
        let folder = self.state.settings.folder.clone();
        let previous = self.state.packages.len();
        std::thread::spawn(move || {
            // A slow website must not hold back the local inventory. Only
            // the final event commits the scan and sends missing alerts.
            let request = online.then(|| std::thread::spawn(move || {
                links::index(
                    |url| net::block_on(net::fetch_wiki_text(url))
                        .map(|(body,_)|body),
                    |page| post_event(UiEvent::ScanProgress(page)),
                    previous,
                ).map_err(|e|(e.message,e.details))
            }));
            let mut disk = Some(Disk::scan(&folder));
            let latest = if let Some(request) = request {
                if previous != 0 && !request.is_finished() {
                    if let Some(snapshot) = disk.take() {
                        post_event(UiEvent::FolderReady(folder.clone(),snapshot));
                    }
                }
                request.join().unwrap_or_else(|_|Err(("Index check stopped".into(),
                    "The wiki worker exited before completing the request.".into())))
            } else {Ok(Vec::new())};
            post_event(UiEvent::ScanDone(ScanDone { online, folder, disk, latest }));
        });
    }

    pub fn on_scan_done(&mut self, done: ScanDone) {
        let mut latest: Option<Vec<Package>> = None;
        if done.online {
            match done.latest {
                Ok(v) => {
                    self.index_error = None;
                    latest = Some(v);
                }
                Err((msg, details)) => {
                    self.index_error = Some(msg);
                    net::log_diagnostics("Wiki index check failed", &details);
                }
            }
        }
        if !self.quitting && self.state.settings.folder == done.folder {
            let refresh = done.disk.is_some() || latest.is_some();
            if let Some(disk) = done.disk {self.disk = disk;}
            let changes = Changes::apply(&mut self.state, latest, &self.disk);
            if changes.persistent || self.save_error.is_some() {self.save();}
            if refresh {
                self.fill();
                self.refresh_details();
            }
            self.notify_changes(&changes);
            if done.online && self.index_error.is_none() { self.sync_reader(); }
            if done.online && self.index_error.is_none() && !self.source_pending {
                let ids = self.sources.pending(&self.state.packages);
                if !ids.is_empty() {
                    let mut cache = self.sources.clone();
                    let file = std::path::PathBuf::from(&self.file);
                    self.source_pending = true;
                    std::thread::spawn(move || {
                        cache.refresh(&ids, &file, |url| {
                            net::block_on(net::fetch_wiki_text(url)).ok().map(|(body, _)| body)
                        });
                        post_event(UiEvent::SourcesReady(cache));
                    });
                }
            }
        }
        self.scanning = false;
        if !self.quitting {
            ctl::set_enabled(self.check_btn, true);
            self.status_update();
            if self.pending_local {
                let again = self.pending_check;
                self.pending_local = false;
                self.pending_check = false;
                self.scan(again);
            }
        }
    }

    fn refresh_details(&mut self) {
        self.advanced.generation += 1;
        // Only one worker owns the cache. Overlapping requests collapse
        // into one follow-up scan using the newest disk and package list.
        let Some(mut cache) = self.metadata_cache.take() else { return };
        let generation = self.advanced.generation;
        let dir = std::path::Path::new(&self.file).with_file_name("wiki");
        let jobs: Vec<_> = self.state.packages.iter().map(|p| technical::Job::new(p, &self.disk)).collect();
        std::thread::spawn(move || {
            let index = cache.index(&dir, jobs);
            post_event(UiEvent::Technical(generation, index, cache));
        });
    }

    fn sync_reader(&mut self) {
        if self.reader_progress.as_ref().is_some_and(|r|r.running()) {
            self.reader_rescan=true;
            return;
        }
        let packages=self.state.packages.clone();
        let dir=std::path::Path::new(&self.file).with_file_name("wiki");
        self.reader_progress=Some(crate::wiki::offline::Progress {total:packages.len().max(1), ..Default::default()});
        self.reader_rescan=false;
        std::thread::spawn(move || {
            let mut last = std::time::Instant::now();
            let mut last_refresh = last;
            crate::wiki::offline::sync(&packages,&dir,|report| {
                let (done,total)=(report.done,report.total);
                // A warm pass may verify thousands of rows in a few bursts.
                if done==0 || done==total || last.elapsed().as_millis()>=250 {
                    last = std::time::Instant::now();
                    post_event(UiEvent::ReaderProgress(report.clone()));
                }
                // During the initial long import expose new details in batches.
                if done<total && last_refresh.elapsed().as_secs()>=30 {
                    last_refresh = std::time::Instant::now();
                    post_event(UiEvent::RecordingSaved);
                }
            });
        });
    }

    fn reader_status(&self) -> Option<String> {
        let r = self.reader_progress.as_ref()?;
        if r.total==0 {return None;}
        if r.running() {return Some(format!("Offline reader   {} / {} pages checked",r.done,r.total));}
        let mut status = format!("Offline reader   {} / {} ready",r.ready(),r.total);
        if r.pending>0 {status.push_str(&format!(" · {} pending",r.pending));}
        if r.unavailable>0 {status.push_str(&format!(" · {} unavailable",r.unavailable));}
        Some(status)
    }

    fn notify_changes(&mut self, delta: &Changes) {
        let mut lines: Vec<String> = Vec::new();
        if self.state.settings.notify_new && delta.added > 0 {
            lines.push(if delta.added == 1 {
                format!("New release: {}", delta.first_new.clone().unwrap_or_default())
            } else {
                format!("{} new releases", delta.added)
            });
        }
        if self.state.settings.notify_missing && delta.missing > 0 {
            lines.push(if delta.missing == 1 && lines.is_empty() {
                format!("Missing: {}", delta.first_missing.clone().unwrap_or_default())
            } else {
                format!("Newly missing recordings · {}", delta.missing)
            });
        }
        if !lines.is_empty() {
            self.transfer_alert = false;
            tray::balloon(PRODUCT_NAME, &lines.join("\n"), false, 8000);
        }
    }

    pub fn status_update(&mut self) {
        let (text, fg) = if let Some(e) = &self.save_error {
            (format!("Save failed  ·  {e}"), Fg::Amber)
        } else if let Some(e) = &self.store_error {
            (format!("Reader storage unavailable · {e}"),Fg::Amber)
        } else if let Some(e) = &self.index_error {
            (format!("Wiki check failed  ·  {e}  ·  Click for details"), Fg::Amber)
        } else if let Some(p) = &self.disk.problem {
            (format!("Folder scan  ·  {p}"), Fg::Amber)
        } else if let Some(status)=self.reader_status().filter(|_|self.reader_progress.as_ref().is_some_and(|r|r.running() || r.pending+r.unavailable>0)) {
            (status,Fg::Muted)
        } else {
            let checked = if self.state.checked == 0 {
                "Waiting for first check".to_string()
            } else {
                format!("Checked {}", util::format_local_short(self.state.checked))
            };
            (
                format!(
                    "{}    ·    Every {} min    ·    {}",
                    checked, self.state.settings.interval, self.state.settings.folder
                ),
                Fg::Muted,
            )
        };
        unsafe {
            ctl::label_set_text(self.status, &text);
            ctl::label_set_fg(self.status, fg);
        }
    }

    pub fn details(&mut self) {
        if self.editing || self.quitting {return;}
        self.editing = true;
        unsafe { dialogs::report::show(self.hwnd); }
        self.editing = false;
    }

    pub fn setup_timers_and_initial(&mut self) {
        let dir=std::path::Path::new(&self.file).with_file_name("wiki");
        if dir.is_dir() {
            std::thread::spawn(move ||post_event(UiEvent::StoreReady(crate::wiki::storage::prepare(&dir))));
        }
        self.fill();
        unsafe {
            if !cfg!(feature="ui-tests") { SetTimer(self.hwnd, TIMER_UPDATE, 12000, None); }
            if !self.tray_start {
                ShowWindow(self.hwnd, SW_SHOW);
                UpdateWindow(self.hwnd);
                SetForegroundWindow(self.hwnd);
            }
        }
        if !self.state.configured {
            self.open_settings();
        } else {
            self.start_timer();
            self.scan(true);
            self.pump();
        }
    }

    pub fn start_quit(&mut self) {
        unsafe {
            if dialogs::organize::busy() {
                dialogs::info_box(self.hwnd,"Finish extraction or choose Stop after ZIP before exiting.");
                return;
            }
        }
        if self.quitting || self.editing {
            return;
        }
        self.quitting = true;
        unsafe {
            if self.schedule_on {
                KillTimer(self.hwnd, TIMER_SCHEDULE);
                self.schedule_on = false;
            }
            ShowWindow(self.hwnd, SW_HIDE);
        }
        for j in &self.state.jobs {
            if let Some(active) = &j.active {
                active.pause();
            }
        }
        self.quit_started = Some(std::time::Instant::now());
        unsafe {
            SetTimer(self.hwnd, TIMER_QUIT, 80, None);
        }
    }

    pub fn on_quit_timer(&mut self) {
        let running = self.state.jobs.iter().any(|j| j.running());
        let expired = self
            .quit_started
            .map(|t| t.elapsed().as_millis() >= 8000)
            .unwrap_or(true);
        if !running || expired {
            self.finish_quit();
        }
    }

    pub fn finish_quit(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        unsafe {
            KillTimer(self.hwnd, TIMER_QUIT);
            KillTimer(self.hwnd, TIMER_LIVE);
            KillTimer(self.hwnd, TIMER_SCHEDULE);
        }
        self.live_on = false;
        self.save_columns();
        if self.state.configured {
            self.save();
        }
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }

    pub fn on_close_request(&mut self) -> LRESULT {
        if dialogs::modal_active() && !self.quitting { return 0; }
        self.save_columns();
        if !self.quitting {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
            return 0;
        }
        if !self.closing {
            self.closing = true;
            for j in &self.state.jobs {
                if let Some(active) = &j.active {
                    active.pause();
                }
            }
            if self.state.configured {
                self.save();
            }
        }
        unsafe {
            DestroyWindow(self.hwnd);
        }
        0
    }

    pub fn on_query_end_session(&mut self) -> LRESULT {
        self.save_columns();
        for j in &self.state.jobs {
            if let Some(active) = &j.active {
                active.pause();
            }
        }
        if self.state.configured {
            self.save();
        }
        1
    }

    pub fn on_end_session(&mut self, ending: bool) {
        if ending {
            self.quitting = true;
            self.closing = true;
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }

    pub fn on_destroy(&mut self) {
        EVENT_TARGET.store(std::ptr::null_mut(), Ordering::Release);
        unsafe {
            tray::remove();
            PostQuitMessage(0);
        }
    }

    pub fn drain_events(&mut self) {
        for ev in take_events() {
            match ev {
                UiEvent::Update(manual,result) => dialogs::update::result(manual,result),
                UiEvent::Installer(result) => dialogs::update::ready(result),
                UiEvent::ScanProgress(page) => {
                    if !self.quitting && self.scanning {
                        unsafe {
                            ctl::label_set_text(self.status, &format!("Checking DM Live  ·  Index page {page}…"));
                            ctl::label_set_fg(self.status, Fg::Blue);
                        }
                    }
                }
                UiEvent::FolderReady(folder,disk) => {
                    if !self.quitting && self.state.settings.folder == folder {
                        self.disk = disk;
                        for p in &mut self.state.packages { self.disk.locate(p); }
                        self.fill();
                        self.refresh_details();
                    }
                }
                UiEvent::RecordingSaved => {
                    if !self.quitting {self.refresh_details();}
                }
                UiEvent::ScanDone(d) => self.on_scan_done(d),
                UiEvent::StoreReady(result) => {
                    self.store_error=result.err();
                    if self.store_error.is_none() && !self.quitting && self.advanced.generation==0 {
                        self.refresh_details();
                    }
                    if !self.scanning && !self.quitting {self.status_update();}
                }
                UiEvent::StorageStats(hwnd,token,result) => {
                    if result.is_ok() {self.store_error=None;}
                    unsafe { dialogs::storage_result(hwnd as HWND,token,result); }
                }
                UiEvent::Technical(generation, index, cache) => {
                    self.metadata_cache = Some(cache);
                    if self.quitting {continue;}
                    if self.advanced.generation != generation {
                        self.refresh_details();
                    } else if self.advanced.details != index {
                        self.advanced.details = index;
                        self.advanced.invalidate();
                        self.fill();
                    }
                }
                UiEvent::ReaderProgress(report) => {
                    let (done,total)=(report.done,report.total);
                    self.reader_progress=Some(report);
                    if !self.quitting {
                        if done==total && self.reader_rescan {self.sync_reader();}
                        else if done==total {self.refresh_details();}
                        if !self.scanning {self.status_update();}
                    }
                }
                UiEvent::SourcesReady(cache) => {
                    self.source_pending = false;
                    let changed = self.state.packages.iter().any(|p| {
                        let before = self.sources.resolve(p);
                        let after = cache.resolve(p);
                        before.source != after.source || before.from_page != after.from_page
                    });
                    self.sources = cache;
                    if changed && !self.quitting {
                        self.advanced.invalidate();
                        self.fill();
                    }
                }
                UiEvent::JobDone(d) => self.on_job_done(d),
                UiEvent::AddFetched { dlg, result } => dialogs::on_add_fetched(dlg, result),
            }
        }
    }
}
