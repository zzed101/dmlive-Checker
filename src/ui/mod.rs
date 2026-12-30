//! Native Win32 user interface for dmlive Checker.

pub mod app;
pub mod base;
pub mod ctl;
mod columns;
mod filters;
mod catalog_view;
mod metadata;
mod tours;
mod naming;
pub const ID_NAMING: u32 = 522;
mod technical;
mod sources;
pub mod dialogs;
pub mod logo;
pub mod menu;
pub mod monitor;
pub mod proc;
pub mod scan;
pub mod tray;

use crate::state::State;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub use app::App;

// Control identifiers (unique among siblings).
pub const ID_TAB_REC: u32 = 101;
pub const ID_TAB_DL: u32 = 102;
pub const ID_BTN_CHECK: u32 = 103;
pub const ID_BTN_ADD: u32 = 104;
pub const ID_BTN_SETTINGS: u32 = 105;

pub const ID_JOB_NOTE: u32 = 402;
pub const ID_FILTER: u32 = 201;
pub const ID_SEARCH: u32 = 202;
pub const ID_ITEMS: u32 = 203;
pub const ID_ADVANCED: u32 = 204;
pub const ID_TOUR: u32 = 205;
pub const ID_FORMAT: u32 = 206;
pub const ID_SOURCE: u32 = 207;
pub const ID_CLEAR_FILTERS: u32 = 208;
pub const ID_CODEC: u32 = 215;
pub const ID_MEDIUM: u32 = 216;
pub const ID_QUALITY: u32 = 217;
pub const ID_ZIP_SIZE: u32 = 218;
pub const ID_BTN_DOWNLOAD: u32 = 210;
pub const ID_BTN_OPENPAGE: u32 = 211;
pub const ID_BTN_SHOW: u32 = 212;
pub const ID_BTN_SEEN: u32 = 213;
pub const ID_BTN_RESCAN: u32 = 214;

pub const ID_PARALLEL_EDIT: u32 = 301;
pub const ID_PARALLEL_SPIN: u32 = 302;
pub const ID_LANES_EDIT: u32 = 303;
pub const ID_LANES_SPIN: u32 = 304;
pub const ID_CHECK_AUTO: u32 = 305;
pub const ID_BTN_PAUSEALL: u32 = 306;
pub const ID_BTN_RESUMEALL: u32 = 307;
pub const ID_JOBS: u32 = 308;
pub const ID_PROGRESS: u32 = 309;
pub const ID_BTN_PAUSE: u32 = 310;
pub const ID_BTN_RESUME: u32 = 311;
pub const ID_BTN_REMOVE: u32 = 312;
pub const ID_BTN_OPENJOB: u32 = 313;
pub const ID_BTN_CLEAR: u32 = 314;
pub const ID_FIND_ZIPS: u32 = 315;
pub const ID_LIMIT_HINT: u32 = 316;

pub const ID_STATUS: u32 = 401;

// Settings dialog controls.
pub const ID_SET_PATH: u32 = 501;
pub const ID_SET_BROWSE: u32 = 502;
pub const ID_SET_INTERVAL_EDIT: u32 = 503;
pub const ID_SET_INTERVAL_SPIN: u32 = 504;
pub const ID_SET_STARTUP: u32 = 505;
pub const ID_SET_FRESH: u32 = 506;
pub const ID_SET_MISSING: u32 = 507;
pub const ID_SET_EXTRACT: u32 = 508;
pub const ID_SET_THEME: u32 = 509;
pub const ID_SET_OK: u32 = 510;
pub const ID_SET_CANCEL: u32 = 511;
pub const ID_SET_ABOUT: u32 = 512;
pub const ID_ABOUT_SITE: u32 = 513;
pub const ID_SET_STORAGE: u32 = 515;
pub const ID_COMPACT: u32 = 516;
pub const ID_STORAGE_FOLDER: u32 = 517;
pub const ID_STORAGE_REFRESH: u32 = 518;
pub const ID_TOUR_MANAGER: u32 = 519;
pub const ID_AUTO_TOUR: u32 = 520;
pub const ID_CONCERT_FOLDERS: u32 = 521;
pub const ID_DELETE_ZIP: u32 = 523;
pub const ID_GITHUB: u32 = 524;
pub const ID_UPDATE: u32 = 525;
pub const ID_AUTO_UPDATE: u32 = 526;
pub const ID_ORGANIZE: u32 = 527;

// Add dialog controls.
pub const ID_ADD_INPUT: u32 = 601;
pub const ID_ADD_CHOICES: u32 = 603;
pub const ID_ADD_OK: u32 = 604;
pub const ID_ADD_CANCEL: u32 = 605;

// Accelerator commands.
pub const CMD_CHECK: u32 = 901;
pub const CMD_FIND: u32 = 902;
pub const CMD_ADDLINK: u32 = 903;
pub const CMD_ESC: u32 = 904;

// Tray menu commands.
pub const M_TRAY_OPEN: u32 = 1001;
pub const M_TRAY_DOWNLOADS: u32 = 1002;
pub const M_TRAY_CHECK: u32 = 1003;
pub const M_TRAY_ADDLINK: u32 = 1004;
pub const M_TRAY_COLLECTION: u32 = 1005;
pub const M_TRAY_PAUSEALL: u32 = 1006;
pub const M_TRAY_RESUMEALL: u32 = 1007;
pub const M_TRAY_SETTINGS: u32 = 1008;
pub const M_TRAY_EXIT: u32 = 1009;

// Catalog context menu commands.
pub const M_CAT_DOWNLOAD: u32 = 1101;
pub const M_CAT_PAGE: u32 = 1102;
pub const M_CAT_SHOW: u32 = 1103;
pub const M_CAT_COPYURL: u32 = 1104;
pub const M_CAT_COPYNAME: u32 = 1105;
pub const M_CAT_SEEN: u32 = 1106;
pub const M_CAT_CONCERT: u32 = 1107;
pub const M_READ_SOURCE: u32 = 1108;
pub const M_READ_CONCERT: u32 = 1109;
pub const M_TOUR_FOLDER: u32 = 1110;

// Jobs context menu commands.
pub const M_JOB_DETAILS: u32 = 1201;
pub const M_JOB_COPYURL: u32 = 1202;
pub const M_JOB_EXTRACT: u32 = 1203;
pub const M_JOB_KEEPZIP: u32 = 1204;
pub const M_JOB_SAVED: u32 = 1205;
pub const M_JOB_DEFAULT: u32 = 1206;

pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_RESTORE: u32 = WM_APP + 2;
pub const WM_QUEUE: u32 = WM_APP + 3;
pub const WM_THEME_RECHECK: u32 = WM_APP + 4;

pub const TIMER_LIVE: usize = 1;
pub const TIMER_SCHEDULE: usize = 2;
pub const TIMER_UPDATE: usize = 4;
pub const TIMER_INSTALL: usize = 5;
pub const TIMER_QUIT: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Complete,
    Stopped,
    Error,
}

pub struct JobDone {
    pub id: String,
    pub outcome: Outcome,
    pub note: String,
    pub done: i64,
    pub total: i64,
    pub message: Option<String>,
    pub diag: Option<String>,
}

pub struct ScanDone {
    pub online: bool,
    pub folder: String,
    pub disk: Option<crate::catalog::Disk>,
    pub latest: Result<Vec<crate::state::Package>, (String, String)>,
}

pub enum UiEvent {
    Update(bool, Result<Option<String>, String>),
    Installer(Result<std::path::PathBuf, String>),
    ScanProgress(i32),
    FolderReady(String, crate::catalog::Disk),
    RecordingSaved,
    ScanDone(ScanDone),
    SourcesReady(sources::Cache),
    StoreReady(Result<(),String>),
    StorageStats(isize,u64,Result<crate::wiki::storage::Stats,String>),
    Technical(u64, technical::Index, Box<technical::Cache>),
    ReaderProgress(crate::wiki::offline::Progress),
    JobDone(JobDone),
    AddFetched { dlg: isize, result: Result<Vec<crate::state::Package>, String> },
}

// Worker threads only need the dispatch handle. The App itself belongs to
// the message loop and must never be borrowed on a download or scan thread.
use std::sync::atomic::{AtomicPtr, Ordering};
static EVENT_TARGET: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static mut APP_PTR: *mut App = std::ptr::null_mut();

#[allow(static_mut_refs)]
pub fn app() -> &'static mut App {
    unsafe { &mut *APP_PTR }
}

pub fn app_opt() -> Option<&'static mut App> {
    unsafe { APP_PTR.as_mut() }
}

pub fn set_app(a: Box<App>) {
    unsafe {
        APP_PTR = Box::into_raw(a);
    }
}

fn queue() -> &'static Mutex<Vec<UiEvent>> {
    static Q: OnceLock<Mutex<Vec<UiEvent>>> = OnceLock::new();
    Q.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn post_event(ev: UiEvent) {
    if let Ok(mut q) = queue().lock() {
        q.push(ev);
    }
    let target = EVENT_TARGET.load(Ordering::Acquire);
    if !target.is_null() {
        unsafe { PostMessageW(target, WM_QUEUE, 0, 0); }
    }
}

pub fn take_events() -> Vec<UiEvent> {
    match queue().lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => Vec::new(),
    }
}

pub fn boot_state(state: State, file: String, start_hidden: bool) -> Result<(), String> {
    base::set_theme(state.settings.theme);
    base::init_fonts();
    let a = Box::new(App::new(state, file, start_hidden));
    set_app(a);
    let a = app();
    a.create_window()?;
    EVENT_TARGET.store(a.hwnd, Ordering::Release);
    a.haccel = a.create_accel();
    Ok(())
}

fn load_state() -> Result<(State, String), String> {
    let dir = crate::util::app_data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (state, recovered) = crate::state::Store::open(&dir)?;
    if recovered {
        unsafe {
            let msg = crate::util::wide("The latest state file was missing or damaged. The previous copy was restored.");
            let cap = crate::util::wide(crate::state::PRODUCT_NAME);
            MessageBoxW(std::ptr::null_mut(), msg.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONWARNING);
        }
    }
    Ok((state, dir.join("state.xml").to_string_lossy().into_owned()))
}

fn user_sid() -> String {
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        }
        let mut needed: u32 = 0;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        let mut buf = vec![0u8; needed.max(64) as usize];
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut needed);
        CloseHandle(token);
        if ok == 0 {
            return std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        }
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s: *mut u16 = std::ptr::null_mut();
        let mut out = String::new();
        if ConvertSidToStringSidW(tu.User.Sid, &mut s) != 0 && !s.is_null() {
            let mut v: Vec<u16> = Vec::new();
            let mut i = 0usize;
            while *s.add(i) != 0 && i < 256 {
                v.push(*s.add(i));
                i += 1;
            }
            out = String::from_utf16_lossy(&v);
            LocalFree(s as HLOCAL);
        }
        if out.is_empty() {
            std::env::var("USERNAME").unwrap_or_else(|_| "user".into())
        } else {
            out
        }
    }
}

pub fn run() -> i32 {
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
        let screen = GetDC(std::ptr::null_mut());
        let dpi = GetDeviceCaps(screen, LOGPIXELSX as i32);
        ReleaseDC(std::ptr::null_mut(), screen);
        base::init_scale(dpi);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hidden_arg = args.iter().any(|a| a.eq_ignore_ascii_case("/tray"));
    let event_name = format!("Local\\dmliveChecker.v1.{}", user_sid());
    // A test instance must never signal a user's running copy.
    #[cfg(feature = "ui-tests")]
    let event_name = match std::env::var("DMLIVE_TEST_PROFILE") {
        Ok(id) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) =>
            format!("{event_name}.test.{id}"),
        _ => event_name,
    };
    let ev_name_w = crate::util::wide(&event_name);
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, ev_name_w.as_ptr()) };
    let created = unsafe { GetLastError() != ERROR_ALREADY_EXISTS };
    if !created {
        if !hidden_arg && !event.is_null() {
            unsafe {
                if let Ok(w) = create_event_w_check(&ev_name_w) {
                    SetEvent(w);
                    CloseHandle(w);
                }
            }
        }
        if !event.is_null() {
            unsafe { CloseHandle(event) };
        }
        return 0;
    }
    let (state, file) = match load_state() {
        Ok(v) => v,
        Err(e) => {
            unsafe {
                let msg = crate::util::wide(&e);
                let cap = crate::util::wide(crate::state::PRODUCT_NAME);
                MessageBoxW(std::ptr::null_mut(), msg.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONWARNING);
            }
            return 1;
        }
    };
    let configured = state.configured;
    let start_hidden = hidden_arg && configured;
    if let Err(e) = boot_state(state, file, start_hidden) {
        unsafe {
            let msg = crate::util::wide(&e);
            let cap = crate::util::wide(crate::state::PRODUCT_NAME);
            MessageBoxW(std::ptr::null_mut(), msg.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONWARNING);
        }
        return 1;
    }
    let a = app();
    a.inst = unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) };
    unsafe {
        logo::init_logo(a.inst);
    }
    tray::init();
    // Waiter thread for a second instance started without /tray.
    let ev_raw = event as usize;
    let main_raw = a.hwnd as usize;
    std::thread::spawn(move || unsafe {
        let ev = ev_raw as HANDLE;
        let main_hwnd = main_raw as HWND;
        loop {
            let r = WaitForSingleObject(ev, u32::MAX);
            if r == WAIT_OBJECT_0 {
                PostMessageW(main_hwnd, WM_RESTORE, 0, 0);
            } else {
                break;
            }
        }
    });

    a.setup_timers_and_initial();
    let haccel = a.haccel;
    let hwnd = a.hwnd;
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        loop {
            let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            if dialogs::bulk_key(&msg) { continue; }
            let filter_open = msg.message == WM_KEYDOWN && (msg.hwnd == app().filter || app().advanced.combos.contains(&msg.hwnd))
                && SendMessageW(msg.hwnd, CB_GETDROPPEDSTATE, 0, 0) != 0;
            let handled = if dialogs::modal_active() || filter_open || GetAncestor(msg.hwnd,GA_ROOT) != hwnd {
                0
            } else if !haccel.is_null() {
                TranslateAcceleratorW(hwnd, haccel, &msg)
            } else {
                0
            };
            if handled != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some(a) = app_opt() {
        a.cleanup_after_loop();
    }
    if !event.is_null() {
        unsafe { CloseHandle(event) };
    }
    0
}

unsafe fn create_event_w_check(name: &[u16]) -> Result<HANDLE, ()> {
    let h = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
    if h.is_null() {
        Err(())
    } else {
        Ok(h)
    }
}
