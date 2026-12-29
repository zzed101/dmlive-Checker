//! Download queue controller, monitor list updates, details and context menus.

use super::ctl::{self, Fg};
use super::*;
use crate::net;
use std::collections::HashSet;
use crate::state::Phase;
use crate::transfer::Transfer;
use crate::util;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use super::app::now_counter;

impl App {
    pub fn selected_job_indices(&self) -> Vec<usize> {
        unsafe { ctl::list_selected(self.jobs) }
    }

    pub fn pump(&mut self) {
        if self.quitting || !self.state.configured {
            return;
        }
        self.sync_extraction();
        let running = self.state.jobs.iter().filter(|j| j.running()).count() as i32;
        let allow = (self.state.settings.simultaneous - running).max(0) as usize;
        let waiting: Vec<usize> = self
            .state
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| !j.running() && j.status == Phase::Waiting)
            .map(|(i, _)| i)
            .take(allow)
            .collect();
        for i in waiting {
            self.run_job(i);
        }
        let any_running = self.state.jobs.iter().any(|j| j.running());
        unsafe {
            if any_running && !self.live_on {
                SetTimer(self.hwnd, TIMER_LIVE, 500, None);
                self.live_on = true;
            } else if !any_running && self.live_on {
                KillTimer(self.hwnd, TIMER_LIVE);
                self.live_on = false;
            }
        }
        self.update_jobs();
    }

    fn run_job(&mut self, idx: usize) {
        let connections = self.state.settings.connections;
        let t = {
            let j = &mut self.state.jobs[idx];
            j.diag = None;
            let t = Transfer::new(j, connections);
            let shared = t.shared();
            j.active = Some(shared);
            j.message = None;
            j.last_time = 0;
            j.speed = 0.0;
            t
        };
        std::thread::spawn(move || {
            let res = t.run();
            let shared = t.shared();
            let stopped = shared.stopped();
            let (outcome, message) = match res {
                Ok(()) => (Outcome::Complete, None),
                Err(e) => {
                    if stopped {
                        (Outcome::Stopped, None)
                    } else {
                        (Outcome::Error, Some(e.message()))
                    }
                }
            };
            let mut diag = shared.diag();
            if outcome == Outcome::Error && diag.is_none() {
                diag = Some(format!("Download failed: {}\nResult: {}", shared.note(), message.clone().unwrap_or_default()));
            }
            post_event(UiEvent::JobDone(JobDone {
                id: shared.id(),
                outcome,
                note: shared.note(),
                done: shared.done(),
                total: shared.total(),
                message,
                diag,
            }));
        });
    }

    pub fn on_job_done(&mut self, d: JobDone) {
        let idx = match self.state.jobs.iter().position(|j| j.id == d.id) {
            Some(i) => i,
            None => return,
        };
        let mut alert: Option<(String, String)> = None;
        let mut finished_now = false;
        let hidden = !self.quitting && !self.visible();
        {
            let j = &mut self.state.jobs[idx];
            match d.outcome {
                Outcome::Complete => {
                    j.status = Phase::Complete;
                    j.message = Some(d.note.clone());
                    finished_now = true;
                }
                Outcome::Stopped => {
                    j.status = if self.quitting { Phase::Waiting } else { Phase::Paused };
                    j.message = Some(d.note.clone());
                }
                Outcome::Error => {
                    j.status = Phase::Error;
                    j.message = d.message.clone();
                    if hidden {
                        self.transfer_alert = true;
                        alert = Some((j.name.clone(), d.message.clone().unwrap_or_default()));
                    }
                }
            }
            j.partial = d.done;
            j.size = d.total;
            j.active = None;
            j.speed = 0.0;
            if d.outcome == Outcome::Error {
                j.diag = d.diag.clone();
            }
        }
        if let Some(diag) = &d.diag {
            if d.outcome == Outcome::Error {
                net::log_diagnostics(&format!("Download failed: {}", self.state.jobs[idx].name), diag);
            }
        }
        if let Some((name, msg)) = alert {
            tray::balloon("Download needs attention", &format!("{name}\n{msg}"), true, 6000);
        }
        self.save();
        if self.quitting {
            return;
        }
        self.pump();
        self.fill();
        if finished_now || self.state.jobs[idx].target().exists() {
            self.scan(false);
        }
    }

    fn pause_where(&mut self, indices: Vec<usize>) {
        for i in indices {
            if let Some(j) = self.state.jobs.get_mut(i) {
                if let Some(active) = &j.active {
                    active.pause();
                } else if j.status == Phase::Waiting {
                    j.status = Phase::Paused;
                }
            }
        }
        self.save();
        self.update_jobs();
    }

    fn resume_where(&mut self, indices: Vec<usize>) {
        for i in indices {
            if let Some(j) = self.state.jobs.get_mut(i) {
                if !j.running() && !j.finished() {
                    j.status = Phase::Waiting;
                    j.message = None;
                }
            }
        }
        self.save();
        self.pump();
    }

    pub fn pause_all(&mut self) {
        let all: Vec<usize> = (0..self.state.jobs.len()).collect();
        self.pause_where(all);
    }

    pub fn resume_all(&mut self) {
        let paused: Vec<usize> = self
            .state
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| matches!(j.status, Phase::Paused | Phase::Error))
            .map(|(i, _)| i)
            .collect();
        self.resume_where(paused);
    }

    pub fn pause_selected(&mut self) {
        let sel = self.selected_job_indices();
        self.pause_where(sel);
    }

    pub fn resume_selected(&mut self) {
        let sel = self.selected_job_indices();
        self.resume_where(sel);
    }

    pub fn sync_extraction(&mut self) {
        let options = &self.state.settings;
        for job in &mut self.state.jobs {
            job.sync_extraction(options.extract, options.delete_zip);
        }
    }

    pub fn set_extract(&mut self, value: Option<bool>) {
        for i in self.selected_job_indices() {
            if let Some(j) = self.state.jobs.get_mut(i) {
                if !j.running() && !j.finished() && !j.local_only {
                    j.extract_override = value.is_some();
                    j.extract = value.unwrap_or(self.state.settings.extract);
                    if !j.extract { j.delete_zip = false; }
                }
            }
        }
        self.save();
        self.update_jobs();
    }

    pub fn extract_saved(&mut self) {
        for i in self.selected_job_indices() {
            if let Some(job) = self.state.jobs.get_mut(i) {
                if job.can_extract_saved() { job.queue_saved(); }
            }
        }
        self.save();
        self.pump();
        self.fill();
    }

    pub fn remove_jobs(&mut self) {
        let selected = self.selected_job_indices();
        if selected.is_empty() {
            return;
        }
        let any_running = selected.iter().any(|&i| self.state.jobs.get(i).map(|j| j.running()).unwrap_or(false));
        if any_running {
            dialogs::error_box(self.hwnd, "Pause the selected downloads before removing them.");
            return;
        }
        let ids: HashSet<String> = selected.iter()
            .filter_map(|&i| self.state.jobs.get(i).map(|j| j.id.clone())).collect();
        let any_partial = selected.iter().any(|&i| self.state.jobs.get(i).map(|j| !j.finished()).unwrap_or(false));
        if any_partial
            && !dialogs::confirm(
                self.hwnd,
                "Remove selected downloads and discard their partial data? Completed files will be kept.",
            )
        {
            return;
        }
        // The confirmation dialog pumps messages. Recheck running jobs and
        // match by ID before removing any partial files.
        let mut error = None;
        self.state.jobs.retain(|job| {
            if error.is_some() || !ids.contains(&job.id) || job.running() {
                return true;
            }
            if !job.finished() {
                if let Err(e) = job.clear_work() {
                    error = Some(e);
                    return true;
                }
            }
            false
        });
        if let Some(e) = error { dialogs::error_box(self.hwnd, &e); }
        self.save();
        self.pump();
        self.fill();
    }

    pub fn clear_finished(&mut self) {
        self.state.jobs.retain(|j| !j.finished());
        self.save();
        self.update_jobs();
        self.fill();
    }

    pub fn open_job(&mut self) {
        let sel = self.selected_job_indices();
        let Some(&i) = sel.first() else { return };
        let Some(j) = self.state.jobs.get(i) else { return };
        let folder = j.folder();
        let target = if folder.is_dir() { folder.to_string_lossy().into_owned() } else { j.root.clone() };
        self.open_folder(&target);
    }

    pub fn description(j: &crate::state::Job) -> String {
        let mode = if j.local_only { "Extract saved ZIP and keep original" } else if j.extract && j.delete_zip { "Extract and delete ZIP after verification" } else if j.extract { "Auto-extract" } else { "ZIP only" };
        let detail = match &j.active {
            Some(active) => active.note(),
            None => j.message.clone().unwrap_or_default(),
        };
        let mut parts = vec![mode];
        if let Some(base) = &j.collection {
            if let Some(folder) = std::path::Path::new(&j.root).strip_prefix(base).ok().and_then(|p|p.to_str()) {
                parts.push(folder);
            }
        }
        if !detail.is_empty() {parts.push(&detail);}
        parts.join("   ·   ")
    }

    pub fn job_details(&mut self) {
        let sel = self.selected_job_indices();
        let Some(&i) = sel.first() else { return };
        let Some(j) = self.state.jobs.get(i) else { return };
        let mut text = format!(
            "{}\n\n{}   ·   {}\n\n{}\n\n{}",
            j.name,
            j.label(),
            Self::description(j),
            if j.finished() && j.delete_zip { j.folder() } else { j.target() }.display(),
            j.url
        );
        if let Some(diag) = &j.diag {
            text.push_str("\n\n");
            text.push_str(diag);
        }
        dialogs::info_box(self.hwnd, &text);
    }

    pub fn job_selected(&mut self) {
        unsafe {
            let selected = self.selected_job_indices();
            let selected_jobs: Vec<usize> = selected.iter().copied().filter(|&i| i < self.state.jobs.len()).collect();
            let pause = selected_jobs.iter().any(|&i| {
                let j = &self.state.jobs[i];
                j.status == Phase::Waiting && (!j.running() || !j.active.as_ref().map(|a| a.stopped()).unwrap_or(false))
            });
            let resume = selected_jobs
                .iter()
                .any(|&i| !self.state.jobs[i].running() && matches!(self.state.jobs[i].status, Phase::Error | Phase::Paused));
            let retry = selected_jobs.iter().any(|&i| self.state.jobs[i].status == Phase::Error);
            ctl::set_enabled(self.pause_btn, pause);
            ctl::set_enabled(self.resume_btn, resume);
            ctl::button_label(self.resume_btn, if retry { "Retry" } else { "Resume" });
            ctl::set_enabled(self.open_job_btn, selected.len() == 1);
            let remove_ok = !selected.is_empty() && !selected_jobs.iter().any(|&i| self.state.jobs[i].running());
            ctl::set_enabled(self.remove_btn, remove_ok);
            ctl::set_enabled(self.clear_btn, self.state.jobs.iter().any(|j| j.finished()));
            let focus: Option<usize> = if selected.len() == 1 {
                Some(selected[0])
            } else {
                self.state.jobs.iter().position(|j| j.running())
            };
            let (total, done, finished) = match focus.and_then(|i| self.state.jobs.get(i)) {
                Some(j) => {
                    if let Some(active) = &j.active {
                        (active.total(), active.done(), j.finished())
                    } else {
                        (j.size, j.partial, j.finished())
                    }
                }
                None => (0, 0, false),
            };
            if total > 0 && !finished {
                if GetWindowLongW(self.progress, GWL_STYLE) as u32 & WS_VISIBLE == 0 {
                    ShowWindow(self.progress, SW_SHOWNA);
                }
                let pos = ((done as f64 * 1000.0 / total as f64).clamp(0.0, 1000.0)) as usize;
                if SendMessageW(self.progress, PBM_GETPOS, 0, 0) as usize != pos {
                    SendMessageW(self.progress, PBM_SETPOS, pos, 0);
                }
            } else if GetWindowLongW(self.progress, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
                ShowWindow(self.progress, SW_HIDE);
            }
            let note = if selected.len() == 1 {
                let i = selected[0];
                if let Some(j) = self.state.jobs.get(i) {
                    Self::description(j).trim_matches(|c| c == ' ' || c == '·').to_string()
                } else {
                    String::new()
                }
            } else if selected.len() > 1 {
                format!("{} downloads selected", selected.len())
            } else {
                "Pause and resume an active download to change its connection count.".to_string()
            };
            ctl::label_set_text(self.job_note, &note);
        }
    }

    pub fn update_jobs(&mut self) {
        self.render_jobs(false);
    }

    pub fn update_progress(&mut self) {
        self.render_jobs(true);
    }

    fn render_jobs(&mut self, tick: bool) {
        if self.quitting {
            return;
        }
        unsafe {
            let queued_now = self.state.jobs.iter().filter(|j| !j.finished()).count();
            ctl::button_label(self.dl_tab, &format!("Downloads  {queued_now}"));
            if !self.showing_jobs || !self.visible() {
                return;
            }
            if !tick {
                let s = &self.state.settings;
                let total = s.connections * s.simultaneous;
                let advice = if total > 4 { "High concurrency. Reduce to 1 file × 2 connections if transfers stall." }
                             else { "Start with 1 file × 2 connections. Try 2 × 2 if stable." };
                ctl::label_set_text(GetDlgItem(self.downloads, ID_LIMIT_HINT as i32),
                    &format!("Up to {total} simultaneous connections    ·    {advice}"));
            }
            self.rebuilding = true;
            let changed = self.job_ids.iter().ne(self.state.jobs.iter().map(|j| &j.id));
            if changed {
                SendMessageW(self.jobs, WM_SETREDRAW, 0, 0);
                let selected_ids: HashSet<String> = self
                    .selected_job_indices()
                    .into_iter()
                    .filter_map(|i| self.job_ids.get(i).cloned())
                    .collect();
                ctl::list_clear(self.jobs);
                self.job_ids = self.state.jobs.iter().map(|j| j.id.clone()).collect();
                self.job_rows.clear();
                self.job_speed_state = vec![(0, 0, 0.0); self.state.jobs.len()];
                for j in &self.state.jobs {
                    ctl::list_add_row(self.jobs, &[&j.name]);
                }
                if !selected_ids.is_empty() {
                    let rows: Vec<usize> = self
                        .job_ids
                        .iter()
                        .enumerate()
                        .filter(|(_, id)| selected_ids.contains(id.as_str()))
                        .map(|(i, _)| i)
                        .collect();
                    ctl::list_select_rows(self.jobs, &rows);
                }
            }
            let now = now_counter();
            for (idx, j) in self.state.jobs.iter_mut().enumerate() {
                // Queue commands and worker completions trigger a full update.
                // Timer ticks only change active downloads.
                if tick && !changed && !j.running() {continue;}
                let bytes = match &j.active {
                    Some(a) => a.done(),
                    None => if j.finished() { j.size } else { j.partial },
                };
                let length = match &j.active {
                    Some(a) => a.total(),
                    None => j.size,
                };
                let mut speed = 0.0;
                if j.running() {
                    let (mut lb, mut lt, mut sp) = self.job_speed_state[idx];
                    if bytes < lb {
                        sp = 0.0;
                        self.job_speed_state[idx] = (bytes, now, sp);
                    } else if lt != 0 && now.saturating_sub(lt) > 250 {
                        let current = (bytes - lb) as f64 * 1000.0 / (now - lt) as f64;
                        sp = if sp == 0.0 { current } else { 0.6 * sp + 0.4 * current };
                        lt = now;
                        lb = bytes;
                        self.job_speed_state[idx] = (lb, lt, sp);
                    } else if lt == 0 {
                        self.job_speed_state[idx] = (bytes, now, sp);
                    }
                    speed = sp;
                    j.speed = speed;
                } else {
                    self.job_speed_state[idx] = (0, 0, 0.0);
                }
                let tone = if j.finished() {
                    Fg::Green
                } else if j.status == Phase::Error {
                    Fg::Amber
                } else if j.running() {
                    Fg::Blue
                } else {
                    Fg::Muted
                };
                let label = j.label();
                let progress = if length > 0 {
                    format!("{}%", util::fmt_0_hash(100.0 * bytes as f64 / length as f64))
                } else {
                    "—".to_string()
                };
                let received = if length > 0 {
                    format!("{} / {}", util::size_text(bytes), util::size_text(length))
                } else {
                    util::size_text(bytes)
                };
                let speed_text = if j.running() && speed > 0.0 && bytes != length {
                    format!("{}/s", util::size_text(speed as i64))
                } else {
                    String::new()
                };
                let secs = if length > bytes && speed > 1.0 {
                    (((length - bytes) as f64 / speed).floor() as i64).min(9_999_999)
                } else {
                    0
                };
                let eta = util::format_eta(secs);
                let tip = format!("{}\n{}", j.name, Self::description(j));
                let row = super::app::JobRow {
                    tone,
                    cols: [j.name.clone(), label, progress, received, speed_text, eta],
                    tip,
                };
                let previous = self.job_rows.get(idx);
                for (slot, &col) in self.download_cols.fields.iter().enumerate() {
                    if previous.is_none_or(|old| old.cols[col] != row.cols[col]) {
                        ctl::list_set_sub(self.jobs, idx as i32, slot as i32, &row.cols[col]);
                    }
                }
                if let Some(old) = previous {
                    if old.tone != row.tone {
                        SendMessageW(self.jobs, LVM_REDRAWITEMS, idx, idx as isize);
                    }
                    self.job_rows[idx] = row;
                } else {
                    self.job_rows.push(row);
                }
            }
            self.rebuilding = false;
            if changed {
                SendMessageW(self.jobs, WM_SETREDRAW, 1, 0);
                self.job_columns();
                InvalidateRect(self.jobs, std::ptr::null(), 0);
            }
            ctl::label_show(self.empty_queue, self.state.jobs.is_empty());
            self.job_selected();
        }
    }

    pub fn catalog_context_menu(&mut self, x: i32, y: i32) {
        let sel = self.selected_cat_packages();
        if sel.is_empty() {
            return;
        }
        let any_unread = sel.iter().any(|&i| self.state.packages[i].unread);
        let pkg = &self.state.packages[sel[0]];
        let recording = sel.len() == 1 && crate::wiki::Page::recording(pkg).is_some();
        let parent = crate::wiki::Page::concert(pkg);
        let concert = sel.len() == 1 && parent.is_some();
        let artist = parent.is_some_and(|p| p.artist_overview());
        let mapped = sel.len()==1 && self.state.settings.tour_folders.contains_key(self.sources.resolve(pkg).tour);
        unsafe {
            let mut entries = vec![
                menu::item(M_CAT_DOWNLOAD, "Download selected", IsWindowEnabled(self.dl_btn) != 0),
                menu::item(M_CAT_SHOW, "Show on disk", IsWindowEnabled(self.show_btn) != 0),
                menu::sep(),
                menu::item(M_READ_SOURCE, "Read recording info", recording),
                menu::item(M_READ_CONCERT, if artist { "Read artist info" } else { "Read concert info" }, concert),
                menu::sep(),
                menu::item(M_CAT_PAGE, "Open recording page", recording),
                menu::item(M_CAT_CONCERT, if artist { "Open artist page" } else { "Open concert page" }, concert),
                menu::sep(),
                menu::item(M_CAT_COPYURL, "Copy ZIP links", true),
                menu::item(M_CAT_COPYNAME, "Copy filenames", true),
                menu::sep(),
                menu::item(M_CAT_SEEN, "Mark selected as seen", any_unread),
            ];
            if mapped {entries.insert(2,menu::item(M_TOUR_FOLDER,"Open tour folder",true));}
            if let Some(cmd) = menu::show(self.hwnd, x, y, &entries) {
                self.on_menu(cmd);
            }
        }
    }

    pub fn job_context_menu(&mut self, x: i32, y: i32) {
        let sel = self.selected_job_indices();
        if sel.is_empty() {
            return;
        }
        let editable = sel.iter().any(|&i| {
            self.state.jobs.get(i).map(|j| !j.finished() && !j.running() && !j.local_only).unwrap_or(false)
        });
        let saved = sel.iter().any(|&i| self.state.jobs.get(i).is_some_and(|j| j.can_extract_saved()));
        let mut entries = vec![
            menu::item(M_JOB_DETAILS, "Download details", true),
            menu::item(M_JOB_COPYURL, "Copy ZIP links", true),
            menu::sep(),
            menu::item(M_JOB_EXTRACT, "Extract after download", editable),
            menu::item(M_JOB_KEEPZIP, "Keep ZIP only", editable),
            menu::item(M_JOB_DEFAULT, "Use auto-extract setting", editable),
        ];
        if saved {
            entries.push(menu::sep());
            entries.push(menu::item(M_JOB_SAVED, "Extract saved ZIPs and keep originals", true));
        }
        if let Some(cmd) = menu::show(self.hwnd, x, y, &entries) {
            self.on_menu(cmd);
        }
    }
}
