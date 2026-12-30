//! End-to-end UI tests that drive the real dmliveChecker.exe through Win32
//! messages. Each test runs in an isolated %LOCALAPPDATA% folder and forces the
//! wiki index request to fail fast through an unreachable proxy, so no test
//! depends on the live network.

#![cfg(all(windows, feature = "ui-tests"))]

#[allow(dead_code)]
mod common;

use dmlive_checker::state::{Phase, State, Store};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static APP_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    // Use physical pixels for both Win32 list messages and geometry checks.
    static DPI: std::sync::Once = std::sync::Once::new();
    DPI.call_once(|| unsafe { SetProcessDPIAware(); });
    APP_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

const ID_TAB_REC: u32 = 101;
const ID_TAB_DL: u32 = 102;
const ID_BTN_ADD: u32 = 104;
const ID_BTN_SETTINGS: u32 = 105;
const ID_FILTER: u32 = 201;
const ID_SEARCH: u32 = 202;
const ID_ITEMS: u32 = 203;
const ID_BTN_DOWNLOAD: u32 = 210;
const ID_BTN_SEEN: u32 = 213;
const ID_JOBS: u32 = 308;
const ID_BTN_REMOVE: u32 = 312;
const ID_STATUS: u32 = 401;
const ID_SET_PATH: u32 = 501;
const ID_SET_INTERVAL_EDIT: u32 = 503;
const ID_SET_STARTUP: u32 = 505;
const ID_SET_EXTRACT: u32 = 508;
const ID_SET_THEME: u32 = 509;
const ID_SET_OK: u32 = 510;
const ID_SET_CANCEL: u32 = 511;
const ID_ADD_INPUT: u32 = 601;
const ID_ADD_CHOICES: u32 = 603;
const ID_ADD_OK: u32 = 604;
const ID_ADD_CANCEL: u32 = 605;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

fn title_of(h: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(h);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

unsafe fn send(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    SendMessageW(h, msg, wp, lp)
}

fn send_cmd(h: HWND, id: u32, code: u32) {
    // Use PostMessage so a command that opens a modal dialog or message box
    // does not block the test thread; the test answers the box afterwards.
    unsafe {
        PostMessageW(h, WM_COMMAND, (id | (code << 16)) as usize, 0);
    }
}

fn wait_until<F: FnMut() -> bool>(ms: u64, mut f: F) -> bool {
    let start = Instant::now();
    loop {
        if f() {
            return true;
        }
        if start.elapsed() >= Duration::from_millis(ms) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn windows_of(pid: u32) -> Vec<HWND> {
    // Collect all top-level windows, then filter by pid.
    unsafe extern "system" fn collect(h: HWND, l: LPARAM) -> BOOL {
        (*(l as *mut Vec<HWND>)).push(h);
        1
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), &mut all as *mut Vec<HWND> as isize);
    }
    all.into_iter()
        .filter(|&h| {
            let mut p = 0u32;
            unsafe {
                GetWindowThreadProcessId(h, &mut p);
            }
            p == pid
        })
        .collect()
}

fn find_class(pid: u32, class_part: &str, visible_only: bool) -> Option<HWND> {
    for h in windows_of(pid) {
        if class_of(h).contains(class_part) {
            if !visible_only || unsafe { IsWindowVisible(h) != 0 } {
                return Some(h);
            }
        }
    }
    None
}

unsafe fn find_child<F: Fn(HWND) -> bool>(parent: HWND, pred: F) -> Option<HWND> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let data = &mut *(l as *mut (&mut dyn FnMut(HWND) -> bool, Option<HWND>));
        if (data.0)(h) {
            data.1 = Some(h);
            return 0;
        }
        1
    }
    let mut pred = pred;
    let mut data: (&mut dyn FnMut(HWND) -> bool, Option<HWND>) = (&mut pred, None);
    EnumChildWindows(parent, Some(cb), &mut data as *mut _ as isize);
    data.1
}

fn child_by_id(parent: HWND, id: u32) -> Option<HWND> {
    unsafe { find_child(parent, |h| GetDlgCtrlID(h) == id as i32) }
}

fn need_child(parent: HWND, id: u32) -> HWND {
    // The window is visible before build_ui() finishes, so wait for the
    // control to be created.
    let mut found: Option<HWND> = None;
    wait_until(6000, || {
        found = child_by_id(parent, id);
        found.is_some()
    });
    if let Some(h) = found {
        return h;
    }
    (|| {
        let seen: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        unsafe {
            find_child(parent, |c| {
                seen.borrow_mut().push(format!("{}:{}", GetDlgCtrlID(c), class_of(c)));
                false
            });
        }
        panic!(
            "child control {id} not found (parent class {}); children: {}",
            class_of(parent),
            seen.borrow().join(", ")
        )
    })()
}

struct Remote {
    proc: HANDLE,
    buf: *mut c_void,
    size: usize,
}

impl Remote {
    fn new(pid: u32, size: usize) -> Remote {
        unsafe {
            let proc = OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_QUERY_INFORMATION, 0, pid);
            assert!(!proc.is_null(), "OpenProcess failed");
            let buf = VirtualAllocEx(proc, std::ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            assert!(!buf.is_null(), "VirtualAllocEx failed");
            Remote { proc, buf, size }
        }
    }
    fn write<T>(&self, offset: usize, value: &T) {
        let bytes = std::mem::size_of::<T>();
        assert!(offset + bytes <= self.size);
        let mut done = 0usize;
        let ok = unsafe {
            WriteProcessMemory(self.proc, (self.buf as usize + offset) as *const c_void, value as *const T as *const c_void, bytes, &mut done)
        };
        assert!(ok != 0 && done == bytes, "WriteProcessMemory failed");
    }
    fn read_into(&self, offset: usize, out: &mut [u8]) {
        assert!(offset + out.len() <= self.size);
        let mut done = 0usize;
        let ok = unsafe {
            ReadProcessMemory(self.proc, (self.buf as usize + offset) as *const c_void, out.as_mut_ptr() as *mut c_void, out.len(), &mut done)
        };
        assert!(ok != 0 && done == out.len(), "ReadProcessMemory failed");
    }
    fn ptr(&self) -> *const c_void {
        self.buf
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        unsafe {
            VirtualFreeEx(self.proc, self.buf, 0, MEM_RELEASE);
            CloseHandle(self.proc);
        }
    }
}

fn lv_count(list: HWND) -> usize {
    unsafe { send(list, LVM_GETITEMCOUNT, 0, 0) as usize }
}

fn lv_set_selected(pid: u32, list: HWND, row: i32, selected: bool) {
    let r = Remote::new(pid, std::mem::size_of::<LVITEMW>());
    let mut lv: LVITEMW = unsafe { std::mem::zeroed() };
    lv.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
    lv.state = if selected { LVIS_SELECTED | LVIS_FOCUSED } else { 0 };
    r.write(0, &lv);
    unsafe {
        send(list, LVM_SETITEMSTATE, row as usize, r.ptr() as isize);
    }
}

fn lv_clear_selection(pid: u32, list: HWND) {
    let count = lv_count(list);
    for i in 0..count {
        let r = Remote::new(pid, std::mem::size_of::<LVITEMW>());
        let mut lv: LVITEMW = unsafe { std::mem::zeroed() };
        lv.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
        lv.state = 0;
        r.write(0, &lv);
        unsafe {
            send(list, LVM_SETITEMSTATE, i, r.ptr() as isize);
        }
    }
}

fn lv_text(pid: u32, list: HWND, row: i32, col: i32) -> String {
    let item_size = std::mem::size_of::<LVITEMW>();
    let text_off = (item_size + 7) & !7;
    let text_chars = 512usize;
    let r = Remote::new(pid, text_off + text_chars * 2);
    let mut lv: LVITEMW = unsafe { std::mem::zeroed() };
    lv.iSubItem = col;
    lv.pszText = (r.ptr() as usize + text_off) as *mut u16;
    lv.cchTextMax = text_chars as i32;
    r.write(0, &lv);
    unsafe {
        send(list, LVM_GETITEMTEXTW, row as usize, r.ptr() as isize);
    }
    let mut bytes = vec![0u8; text_chars * 2];
    r.read_into(text_off, &mut bytes);
    let mut out: Vec<u16> = Vec::new();
    for pair in bytes.chunks_exact(2) {
        let ch = u16::from_le_bytes([pair[0], pair[1]]);
        if ch == 0 {
            break;
        }
        out.push(ch);
    }
    String::from_utf16_lossy(&out)
}

fn edit_set(h: HWND, text: &str) {
    let w = wide(text);
    unsafe {
        send(h, WM_SETTEXT, 0, w.as_ptr() as isize);
    }
}

fn check_set(h: HWND, on: bool) {
    unsafe {
        send(h, BM_SETCHECK, if on { BST_CHECKED as usize } else { 0 }, 0);
    }
}

fn check_get(h: HWND) -> bool {
    unsafe { send(h, BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
}

fn enabled(h: HWND) -> bool {
    unsafe { IsWindowEnabled(h) != 0 }
}

/// Waits for a native message box owned by `pid` and presses `button` (IDYES=6, IDOK=1, IDCANCEL=2).
fn answer_message_box(pid: u32, button: u32) -> bool {
    let mut clicked = false;
    let ok = wait_until(4000, || {
        if let Some(h) = find_class(pid, "#32770", true) {
            let captions: &[&str] = match button {
                x if x == IDOK as u32 => &["ok"],
                x if x == IDYES as u32 => &["yes"],
                x if x == IDNO as u32 => &["no"],
                x if x == IDCANCEL as u32 => &["cancel"],
                _ => &[],
            };
            let mut btn = child_by_id(h, button);
            if btn.is_none() {
                unsafe {
                    btn = find_child(h, |c| {
                        if class_of(c) != "Button" {
                            return false;
                        }
                        let t = title_of(c).replace('&', "").trim().to_lowercase();
                        captions.contains(&t.as_str())
                    });
                }
            }
            if let Some(btn) = btn {
                // Click the real button so the message box ends the same way
                // as it does for a user.
                unsafe {
                    PostMessageW(btn, BM_CLICK, 0, 0);
                }
                clicked = true;
                true
            } else {
                false
            }
        } else {
            false
        }
    });
    ok && clicked
}

struct Harness {
    child: Child,
    pid: u32,
    hwnd: HWND,
    root: PathBuf,
    appdata: PathBuf,
    state_path: PathBuf,
    coll: PathBuf,
    exe: PathBuf,
}

fn test_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_dmliveChecker"))
}

impl Harness {
    fn dirs(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("dmlive-ui-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let appdata = root.join("appdata");
        let state_dir = appdata.join("dmlive Checker");
        let coll = root.join("collection");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::create_dir_all(&coll).unwrap();
        let state_path = state_dir.join("state.xml");
        (root, appdata, coll, state_path)
    }

    fn spawn(_name: &str, appdata: &Path, coll: &Path, tray: bool) -> (Child, u32, HWND) {
        let exe = test_exe();
        let mut cmd = Command::new(&exe);
        if tray {
            cmd.arg("/tray");
        }
        let child = cmd
            .env("DMLIVE_TEST_PROFILE", std::process::id().to_string())
        .env("LOCALAPPDATA", appdata)
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .env("HTTP_PROXY", "http://127.0.0.1:9")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to start dmliveChecker");
        let _ = coll;
        let pid = child.id();
        let mut hwnd: HWND = std::ptr::null_mut();
        let found = wait_until(8000, || {
            if let Some(h) = find_class(pid, "DmLiveMain", false) {
                hwnd = h;
                h.is_null() == false
            } else {
                false
            }
        });
        assert!(found, "main window did not appear (process {pid})");
        (child, pid, hwnd)
    }

    fn state(&self) -> State {
        Store::load(&self.state_path).expect("state.xml should be readable")
    }

    fn diag_log(&self) -> String {
        std::fs::read_to_string(self.appdata.join("dmlive Checker").join("diagnostics.log")).unwrap_or_default()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::thread::sleep(Duration::from_millis(150));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn ticks(s: &str) -> i64 {
    // Fixed, non-zero .NET tick value: 2026-01-02T03:04:05Z.
    let _ = s;
    639030254450000000
}

/// Builds a C#-serializer-compatible state.xml with five packages and one paused job.
fn sample_state(folder: &Path, theme: &str) -> String {
    let folder = folder.to_string_lossy();
    format!(
        r#"<?xml version="1.0"?>
<State xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Settings>
    <Theme>{theme}</Theme>
    <Folder>{folder}</Folder>
    <Interval>60</Interval>
    <Connections>2</Connections>
    <Simultaneous>1</Simultaneous>
    <Startup>false</Startup>
    <NotifyNew>true</NotifyNew>
    <NotifyMissing>true</NotifyMissing>
    <Extract>false</Extract>
  </Settings>
  <Configured>true</Configured>
  <Checked>{checked}</Checked>
  <Packages>
    <Package Name="rec-a.zip" Title="1990-01-01 Alpha Hall/Source 1" Url="https://media.dmlive.wiki/downloads/rec-a.zip" Page="11" Discovered="0" Unread="false" LastLocal="0" />
    <Package Name="rec-b.flac.zip" Title="1991-02-02 Bravo Club/Source 2" Url="https://media.dmlive.wiki/downloads/rec-b.flac.zip" Page="12" Discovered="0" Unread="false" LastLocal="0" />
    <Package Name="rec-c.zip" Title="1992-03-03 Charlie Arena/Source 1" Url="https://media.dmlive.wiki/downloads/rec-c.zip" Page="13" Discovered="0" Unread="false" LastLocal="0" />
    <Package Name="rec-d.zip" Title="1994-05-05 Delta Theatre/Source 1" Url="https://media.dmlive.wiki/downloads/rec-d.zip" Page="14" Discovered="0" Unread="true" LastLocal="0" />
    <Package Name="rec-e.zip" Title="1995-06-06 Echo Park/Source 1" Url="https://media.dmlive.wiki/downloads/rec-e.zip" Page="15" Discovered="0" Unread="false" LastLocal="0" />
  </Packages>
  <Jobs>
    <Job>
      <Id>a1b2c3d4e5f60718293a4b5c6d7e8f90</Id>
      <Url>https://media.dmlive.wiki/downloads/rec-e.zip</Url>
      <Name>rec-e.zip</Name>
      <Root>{folder}</Root>
      <Extract>false</Extract>
      <Status>Paused</Status>
      <Size>1000</Size>
      <Partial>250</Partial>
    </Job>
  </Jobs>
</State>
"#,
        theme = theme,
        folder = folder,
        checked = ticks("x")
    )
}

/// Creates the collection files: rec-a.zip (ZIP on disk) and folder rec-b (extracted folder).
fn make_collection(coll: &Path) {
    std::fs::write(coll.join("rec-a.zip"), b"PK\x03\x04dummy").unwrap();
    std::fs::create_dir_all(coll.join("sub").join("rec-b.flac")).unwrap();
}

#[test]
fn ui_startup_fill_inventory_and_diagnostics() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("startup");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll, "Light")).unwrap();
    // Run the app once, then drop the harness paths into a Harness manually.
    let (child, pid, hwnd) = Harness::spawn("startup", &appdata, &coll, true);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };

    // /tray with a configured state starts hidden.
    assert_eq!(unsafe { IsWindowVisible(h.hwnd) }, 0, "configured /tray start must stay hidden");
    // A second instance started normally restores the hidden window; the
    // catalogue fills when the window becomes visible (same as the reference).
    let mut second = Command::new(&h.exe)
        .env("DMLIVE_TEST_PROFILE", std::process::id().to_string())
        .env("LOCALAPPDATA", &h.appdata)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("second instance");
    assert!(wait_until(4000, || matches!(second.try_wait(), Ok(Some(_)))), "second instance must exit");
    let _ = second.wait();
    assert!(wait_until(3000, || unsafe { IsWindowVisible(h.hwnd) != 0 }), "restore signal should show the window");

    let rec_tab = need_child(h.hwnd, ID_TAB_REC);
    let dl_tab = need_child(h.hwnd, ID_TAB_DL);
    let status = need_child(h.hwnd, ID_STATUS);
    let items = need_child(h.hwnd, ID_ITEMS);
    let mut summary: Option<HWND> = None;
    assert!(
        wait_until(4000, || {
            summary = unsafe {
                find_child(h.hwnd, |c| {
                    class_of(c) == "DmLiveLabel" && GetDlgCtrlID(c) == 0 && title_of(c).contains("on disk")
                })
            };
            summary.is_some()
        }),
        "summary label never appeared"
    );

    // Initial scan (fast failure through the dead proxy) completes and saves.
    assert!(
        wait_until(8000, || h.diag_log().contains("Wiki index check failed") && title_of(status).contains("Click for details")),
        "status={:?} log={:?}",
        title_of(status),
        h.diag_log()
    );
    assert!(wait_until(4000, || title_of(rec_tab) == "Recordings  5"), "rec tab = {:?}", title_of(rec_tab));
    assert_eq!(title_of(dl_tab), "Downloads  1");
    assert!(title_of(status).starts_with("Wiki check failed  ·  "), "status = {:?}", title_of(status));

    let log = h.diag_log();
    assert!(log.contains("Network stack: reqwest + rustls"), "log: {log}");
    assert!(log.contains("Error chain (outermost first):"), "log: {log}");
    assert!(log.contains("Wiki index request failed"), "log: {log}");
    assert!(log.contains("Request URL: https://dmlive.wiki/w/api.php"), "log: {log}");

    // Disk scan results are reflected in the summary label: 2 on disk, 3 missing, 1 new.
    let sum_text = loop {
        if let Some(s) = summary {
            let t = title_of(s);
            if t.contains("2 on disk") {
                break t;
            }
        }
        if !wait_until(3000, || {
            summary.map(|s| title_of(s).contains("2 on disk")).unwrap_or(false)
        }) {
            panic!("summary label did not reach '2 on disk' (got {:?})", summary.map(title_of));
        }
    };
    assert!(sum_text.contains("3 missing"), "summary = {sum_text:?}");
    assert!(sum_text.contains("1 new"), "summary = {sum_text:?}");

    // State is saved with the new persistent disk flags, keeping the five packages.
    let st = h.state();
    assert_eq!(st.packages.len(), 5);
    let by = |n: &str| st.packages.iter().find(|p| p.name == n).unwrap().clone();
    assert_eq!(by("rec-a.zip").last_local, 1);
    assert_eq!(by("rec-b.flac.zip").last_local, 1);
    assert_eq!(by("rec-c.zip").last_local, 2);
    assert_eq!(by("rec-d.zip").last_local, 2);
    assert_eq!(by("rec-e.zip").last_local, 2);
    assert!(by("rec-d.zip").unread);

    // List rows: the unread package sorts first and has the "New · " marker.
    assert_eq!(lv_count(items), 5);
    assert_eq!(lv_text(h.pid, items, 0, 0), "New · Missing");
    assert_eq!(lv_text(h.pid, items, 0, 1), "1994-05-05  ·  S1  ·  Delta Theatre");
    assert_eq!(lv_text(h.pid, items, 0, 2), "rec-d.zip");
    let all: Vec<(String, String, String)> = (0..5)
        .map(|r| (lv_text(h.pid, items, r, 0), lv_text(h.pid, items, r, 1), lv_text(h.pid, items, r, 2)))
        .collect();
    assert!(all.iter().any(|r| r.0 == "ZIP" && r.2 == "rec-a.zip"), "{all:?}");
    assert!(all.iter().any(|r| r.0 == "Folder" && r.2 == "rec-b.flac.zip"), "{all:?}");
    assert!(all.iter().any(|r| r.0 == "In queue" && r.2 == "rec-e.zip"), "{all:?}");
    // Remaining rows are sorted by title descending (order 1, ascending=false).
    let titles: Vec<&str> = all[1..].iter().map(|r| r.1.as_str()).collect();
    let mut sorted = titles.clone();
    sorted.sort_by(|a, b| b.to_lowercase().cmp(&a.to_lowercase()));
    assert_eq!(titles, sorted, "rows after the unread one should be title-descending");
}

#[test]
fn ui_search_filter_and_mark_seen() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("search");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll, "Dark")).unwrap();
    let (child, pid, hwnd) = Harness::spawn("search", &appdata, &coll, false);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let items = need_child(h.hwnd, ID_ITEMS);
    let search = need_child(h.hwnd, ID_SEARCH);
    let filter = need_child(h.hwnd, ID_FILTER);
    let mut summary_h: HWND = std::ptr::null_mut();
    assert!(
        wait_until(5000, || {
            summary_h = unsafe {
                find_child(h.hwnd, |c| class_of(c) == "DmLiveLabel" && GetDlgCtrlID(c) == 0 && title_of(c).contains("on disk"))
            }
            .unwrap_or(std::ptr::null_mut());
            !summary_h.is_null() && lv_count(items) == 5 && title_of(summary_h).contains("3 missing")
        }),
        "summary label = {:?}, count = {}",
        if summary_h.is_null() { String::new() } else { title_of(summary_h) },
        lv_count(items)
    );
    let summary = summary_h;

    // Search by title.
    edit_set(search, "Delta");
    assert!(wait_until(2000, || lv_count(items) == 1), "count={}", lv_count(items));
    assert_eq!(lv_text(h.pid, items, 0, 2), "rec-d.zip");
    assert!(title_of(summary).starts_with("1 shown    ·    "), "summary={:?}", title_of(summary));
    // Search by ZIP name.
    edit_set(search, "rec-a");
    assert!(wait_until(2000, || lv_count(items) == 1));
    assert_eq!(lv_text(h.pid, items, 0, 2), "rec-a.zip");
    // No match.
    edit_set(search, "zzzz-nothing");
    assert!(wait_until(2000, || lv_count(items) == 0));
    edit_set(search, "");
    assert!(wait_until(2000, || lv_count(items) == 5));

    // Filter combo: Missing / New releases / On disk / ZIP / Folder / In queue / All.
    let set_filter = |idx: i32| {
        unsafe {
            send(filter, CB_SETCURSEL, idx as usize, 0);
            send(h.hwnd, WM_COMMAND, (ID_FILTER | (1 << 16)) as usize, filter as isize);
        }
    };
    set_filter(1);
    assert!(wait_until(2000, || lv_count(items) == 3), "missing count={}", lv_count(items));
    set_filter(2);
    assert!(wait_until(2000, || lv_count(items) == 1));
    set_filter(3);
    assert!(wait_until(2000, || lv_count(items) == 2));
    set_filter(4);
    assert_eq!(lv_count(items), 1);
    assert_eq!(lv_text(h.pid, items, 0, 0), "ZIP");
    set_filter(5);
    assert_eq!(lv_count(items), 1);
    assert_eq!(lv_text(h.pid, items, 0, 0), "Folder");
    set_filter(6);
    assert!(wait_until(2000, || lv_count(items) == 1));
    assert_eq!(lv_text(h.pid, items, 0, 2), "rec-e.zip");
    set_filter(0);
    assert!(wait_until(2000, || lv_count(items) == 5));

    // Mark all seen: unread flags cleared & persisted; New releases filter is empty.
    send_cmd(h.hwnd, ID_BTN_SEEN, 0);
    assert!(wait_until(2000, || title_of(summary).contains("0 new")), "summary={:?}", title_of(summary));
    let st = h.state();
    assert!(st.packages.iter().all(|p| !p.unread));
    // Rows are title-descending; rec-e.zip is first and still in the queue.
    assert_eq!(lv_text(h.pid, items, 0, 2), "rec-e.zip");
    assert_eq!(lv_text(h.pid, items, 0, 0), "In queue");
    set_filter(2);
    assert!(wait_until(2000, || lv_count(items) == 0));
}

#[test]
fn ui_queue_enqueue_failure_removal_and_add_link() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("queue");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll, "Light")).unwrap();
    let (child, pid, hwnd) = Harness::spawn("queue", &appdata, &coll, false);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let items = need_child(h.hwnd, ID_ITEMS);
    let dl_tab = need_child(h.hwnd, ID_TAB_DL);
    let dl_btn = need_child(h.hwnd, ID_BTN_DOWNLOAD);
    // Wait for the folder scan to finish: rows first show "Unknown" while the
    // scan is pending and "Missing" once it is reliable.
    assert!(
        wait_until(8000, || lv_count(items) == 5
            && title_of(dl_tab) == "Downloads  1"
            && lv_text(h.pid, items, 0, 0) == "New · Missing"),
        "row0={:?} dl_tab={:?}",
        if lv_count(items) > 0 { lv_text(h.pid, items, 0, 0) } else { String::new() },
        title_of(dl_tab)
    );
    assert!(!enabled(dl_btn), "Download must be disabled without a selection");

    // Select the missing rec-c.zip row.
    let row_c = (0..lv_count(items)).find(|&r| lv_text(h.pid, items, r as i32, 2) == "rec-c.zip").unwrap() as i32;
    lv_clear_selection(h.pid, items);
    lv_set_selected(h.pid, items, row_c, true);
    let sel_state = unsafe { send(items, LVM_GETITEMSTATE, row_c as usize, LVIS_SELECTED as isize) };
    assert!(
        wait_until(2000, || enabled(dl_btn)),
        "Download should enable after selecting a missing package (row {row_c}, state {sel_state:#x})"
    );

    // Queue it. The transfer then fails on the unreachable proxy and is logged.
    send_cmd(h.hwnd, ID_BTN_DOWNLOAD, 0);
    assert!(wait_until(4000, || title_of(dl_tab) == "Downloads  2"), "dl tab={:?}", title_of(dl_tab));
    let jobs = need_child(h.hwnd, ID_JOBS);
    // Four retries wait 2 + 4 + 8 + 16 seconds, plus the failed proxy connections.
    const FAILURE_TIMEOUT_MS: u64 = 55_000;
    assert!(wait_until(8000, || lv_count(jobs) == 2 && lv_text(h.pid, jobs, 1, 1) == "Retrying"));
    assert!(wait_until(FAILURE_TIMEOUT_MS, || lv_count(jobs) == 2 && lv_text(h.pid, jobs, 1, 1) == "Error"), "job row={:?}", if lv_count(jobs) > 1 { lv_text(h.pid, jobs, 1, 1) } else { String::new() });
    assert_eq!(lv_text(h.pid, jobs, 0, 0), "rec-e.zip");
    assert_eq!(lv_text(h.pid, jobs, 0, 1), "Paused");
    assert_eq!(lv_text(h.pid, jobs, 1, 0), "rec-c.zip");
    let st = h.state();
    assert_eq!(st.jobs.len(), 2);
    assert_eq!(st.jobs[1].status, Phase::Error);
    assert!(st.jobs[1].message.is_some());
    assert!(h.diag_log().contains("Download failed: rec-c.zip"));

    // Cancel path of the native confirm box keeps the job.
    lv_clear_selection(h.pid, jobs);
    lv_set_selected(h.pid, jobs, 1, true);
    let remove = need_child(h.hwnd, ID_BTN_REMOVE);
    assert!(wait_until(2000, || enabled(remove)));
    send_cmd(h.hwnd, ID_BTN_REMOVE, 0);
    // The Yes/No box has no Cancel button; No keeps the job.
    assert!(answer_message_box(h.pid, IDNO as u32), "confirm box for removal did not appear");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(h.state().jobs.len(), 2, "cancelled removal must keep the job");

    // Confirm removal: job and its staging folder are removed.
    send_cmd(h.hwnd, ID_BTN_REMOVE, 0);
    assert!(answer_message_box(h.pid, IDYES as u32), "confirm box for removal did not appear");
    let removed = wait_until(3000, || h.state().jobs.len() == 1 && lv_count(jobs) == 1);
    if !removed {
        let box_info = find_class(h.pid, "#32770", true)
            .map(|b| {
                let texts: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
                unsafe {
                    find_child(b, |c| {
                        let t = title_of(c);
                        if !t.is_empty() {
                            texts.borrow_mut().push(format!("{}({}): {}", class_of(c), GetDlgCtrlID(c), t));
                        }
                        false
                    });
                }
                format!("{} | {} | {:?}", class_of(b), title_of(b), texts.borrow())
            })
            .unwrap_or_else(|| "none".to_string());
        let jobs_state: Vec<String> = h.state().jobs.iter().map(|j| format!("{}={:?}", j.name, j.status)).collect();
        let rows: Vec<String> = (0..lv_count(jobs)).map(|r| lv_text(h.pid, jobs, r as i32, 1)).collect();
        panic!(
            "jobs after removal: state={:?} rows={:?} lv_count={} box={:?}",
            jobs_state,
            rows,
            lv_count(jobs),
            box_info
        );
    }
    let leftovers: Vec<_> = std::fs::read_dir(&h.coll)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".dmlive-"))
        .collect();
    assert!(leftovers.is_empty(), "staging folders left behind: {leftovers:?}");

    // Add link dialog: direct HTTPS ZIP URL enqueues a new job.
    send_cmd(h.hwnd, ID_BTN_ADD, 0);
    let dlg = wait_for_dialog(h.pid).expect("Add dialog did not open");
    assert_eq!(title_of(dlg), "Add a download");
    let input = need_child(dlg, ID_ADD_INPUT);
    edit_set(input, "https://media.dmlive.wiki/downloads/rec-f.zip");
    send_cmd(dlg, ID_ADD_OK, 0);
    assert!(wait_until(3000, || h.state().jobs.len() == 2), "job not enqueued from Add link dialog");
    let st = h.state();
    assert_eq!(st.jobs[1].name, "rec-f.zip");
    assert_eq!(st.jobs[1].url, "https://media.dmlive.wiki/downloads/rec-f.zip");
    assert_eq!(st.jobs[1].root, h.coll.to_string_lossy());
    let logged = wait_until(FAILURE_TIMEOUT_MS, || {
        h.state().jobs.iter().any(|j| j.name == "rec-f.zip" && j.status == Phase::Error)
            && h.diag_log().contains("Download failed: rec-f.zip")
            && h.diag_log().contains("GET https://media.dmlive.wiki/downloads/rec-f.zip")
    });
    if !logged {
        let js: Vec<String> = h.state().jobs.iter().map(|j| format!("{}={:?} msg={:?}", j.name, j.status, j.message)).collect();
        panic!("second failure not logged; jobs={:?}; log tail={:?}", js, &h.diag_log()[h.diag_log().len().saturating_sub(600)..]);
    }

    // Add link validation: a non-ZIP, non-wiki URL stays in the dialog with help text.
    send_cmd(h.hwnd, ID_BTN_ADD, 0);
    let dlg = wait_for_dialog(h.pid).expect("Add dialog did not reopen");
    let input = need_child(dlg, ID_ADD_INPUT);
    edit_set(input, "https://example.com/not-a-package.txt");
    send_cmd(dlg, ID_ADD_OK, 0);
    std::thread::sleep(Duration::from_millis(200));
    assert!(unsafe { IsWindow(dlg) != 0 }, "dialog must stay open after invalid input");
    let help = unsafe {
        find_child(dlg, |c| class_of(c) == "DmLiveLabel" && title_of(c).contains("Enter a direct HTTPS .zip link"))
    };
    assert!(help.is_some(), "help label should explain the accepted links");
    send_cmd(dlg, ID_ADD_CANCEL, 0);
    assert!(wait_until(2000, || unsafe { IsWindow(dlg) == 0 }), "Add dialog should close on Cancel");
}

fn wait_for_dialog(pid: u32) -> Option<HWND> {
    let mut found: Option<HWND> = None;
    wait_until(3000, || {
        if let Some(h) = find_class(pid, "DmLiveDialog", true) {
            found = Some(h);
            true
        } else {
            false
        }
    });
    found
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn read_run_value(name: &str) -> Option<String> {
    unsafe {
        let sub = wide(RUN_KEY);
        let val = wide(name);
        let mut buf = [0u16; 1024];
        let mut size: u32 = (buf.len() * 2) as u32;
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        );
        if st != ERROR_SUCCESS {
            return None;
        }
        let n = (size as usize) / 2;
        let mut v: Vec<u16> = buf[..n.min(buf.len())].to_vec();
        while v.last() == Some(&0) {
            v.pop();
        }
        Some(String::from_utf16_lossy(&v))
    }
}

/// Removes the real Run value when the test ends, even on a failed assertion.
struct RunGuard;
impl Drop for RunGuard {
    fn drop(&mut self) {
        delete_run_value("dmliveChecker");
    }
}

fn delete_run_value(name: &str) {
    unsafe {
        let sub = wide(RUN_KEY);
        let val = wide(name);
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key) == ERROR_SUCCESS {
            RegDeleteValueW(key, val.as_ptr());
            RegCloseKey(key);
        }
    }
}

#[test]
fn ui_settings_theme_validation_save_cancel() {
    exercise_settings(false);
}

#[test]
#[ignore = "writes the current user Run key, use only in a clean Windows test account"]
fn ui_settings_theme_validation_save_cancel_and_autostart() {
    assert!(read_run_value("dmliveChecker").is_none(), "existing startup entry must be preserved");
    exercise_settings(true);
}

fn exercise_settings(test_startup: bool) {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("settings");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll, "System")).unwrap();
    let (child, pid, hwnd) = Harness::spawn("settings", &appdata, &coll, false);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let _run_guard = test_startup.then_some(()).map(|_| RunGuard);
    let initial_run = read_run_value("dmliveChecker");

    // Open Settings.
    send_cmd(h.hwnd, ID_BTN_SETTINGS, 0);
    let dlg = wait_for_dialog(h.pid).expect("Settings dialog did not open");
    assert_eq!(title_of(dlg), "Settings  ·  dmlive Checker");
    let ok_btn = need_child(dlg, ID_SET_OK);
    assert_eq!(title_of(ok_btn), "Save");
    let _cancel_btn = need_child(dlg, ID_SET_CANCEL);
    let path_edit = need_child(dlg, ID_SET_PATH);
    let interval_edit = need_child(dlg, ID_SET_INTERVAL_EDIT);
    let theme_combo = need_child(dlg, ID_SET_THEME);
    let startup = need_child(dlg, ID_SET_STARTUP);
    assert!(!check_get(startup));
    assert_eq!(unsafe { send(theme_combo, CB_GETCURSEL, 0, 0) }, 0);

    unsafe {
        let mut title = [0u16;128];
        let n = GetWindowTextW(hwnd,title.as_mut_ptr(),title.len() as i32);
        assert_eq!(String::from_utf16_lossy(&title[..n as usize]),concat!("dmlive Checker ",env!("CARGO_PKG_VERSION")));
        let storage = need_child(dlg,515);
        let refresh = need_child(dlg,518);
        let pages = need_child(dlg,530);
        send_cmd(dlg,515,0);
        assert!(wait_until(3000, || IsWindowVisible(pages)!=0 && enabled(refresh)));
        assert_eq!(IsWindowVisible(storage),0);
        assert_eq!(IsWindowVisible(theme_combo),0);
        send_cmd(dlg,512,0);
        assert!(wait_until(1500, || IsWindowVisible(storage)!=0 && IsWindowVisible(pages)==0));
        assert!(GetDlgItem(dlg,514).is_null());
        let site = need_child(dlg,513);
        assert_eq!(IsWindowVisible(site), 0);
        send_cmd(dlg, 512, 0);
        assert!(wait_until(2000, || IsWindowVisible(site)!=0 && IsWindowVisible(theme_combo)==0));
        assert_eq!(IsWindowVisible(need_child(dlg,517)), 0);
        send_cmd(dlg, 512, 0);
        assert!(wait_until(2000, || IsWindowVisible(site)==0 && IsWindowVisible(theme_combo)!=0));
    }
    // Preview dark theme, then Cancel: nothing is saved and the theme is restored.
    unsafe {
        send(theme_combo, CB_SETCURSEL, 2, 0);
        send(dlg, WM_COMMAND, (ID_SET_THEME | (1 << 16)) as usize, theme_combo as isize);
    }
    send_cmd(dlg, ID_SET_CANCEL, 0);
    assert!(wait_until(2000, || unsafe { IsWindow(dlg) == 0 }));
    assert_eq!(h.state().settings.theme.as_str(), "System");
    assert_eq!(read_run_value("dmliveChecker"), initial_run);
    assert!(
        !h.state().settings.startup,
        "state after cancel: {}",
        std::fs::read_to_string(&h.state_path).unwrap_or_default()
    );

    // Open again: invalid folder is rejected with a message box; dialog stays open.
    send_cmd(h.hwnd, ID_BTN_SETTINGS, 0);
    let dlg = wait_for_dialog(h.pid).expect("Settings dialog did not reopen");
    let path_edit2 = need_child(dlg, ID_SET_PATH);
    edit_set(path_edit2, "relative\\folder");
    send_cmd(dlg, ID_SET_OK, 0);
    assert!(answer_message_box(h.pid, IDOK as u32), "invalid folder should show a warning box");
    std::thread::sleep(Duration::from_millis(250));
    assert!(unsafe { IsWindow(dlg) != 0 }, "dialog should remain open after invalid folder");

    // Valid save: theme Dark, interval clamped to 15, startup enabled (Run value written).
    let new_folder = h.root.join("moved collection");
    edit_set(path_edit2, &new_folder.to_string_lossy());
    edit_set(need_child(dlg, ID_SET_INTERVAL_EDIT), "10");
    check_set(need_child(dlg, ID_SET_STARTUP), test_startup);
    check_set(need_child(dlg, ID_SET_EXTRACT), true);
    unsafe {
        send(need_child(dlg, ID_SET_THEME), CB_SETCURSEL, 2, 0);
        send(dlg, WM_COMMAND, (ID_SET_THEME | (1 << 16)) as usize, need_child(dlg, ID_SET_THEME) as isize);
    }
    send_cmd(dlg, ID_SET_OK, 0);
    assert!(wait_until(3000, || unsafe { IsWindow(dlg) == 0 }), "dialog should close after Save");
    // The dialog closes before the main window saves the new settings.
    assert!(
        wait_until(3000, || {
            let cur = h.state();
            cur.settings.theme.as_str() == "Dark" && cur.settings.interval == 15 && cur.settings.startup == test_startup
        }),
        "saved settings = {:?}",
        h.state().settings
    );
    let st = h.state();
    assert_eq!(st.settings.theme.as_str(), "Dark");
    assert_eq!(st.settings.interval, 15);
    assert_eq!(st.settings.startup, test_startup);
    assert!(st.settings.extract);
    assert_eq!(st.settings.folder.to_lowercase(), new_folder.to_string_lossy().to_lowercase());
    assert!(new_folder.is_dir(), "Save must create the recording folder");
    if !test_startup {
        assert_eq!(read_run_value("dmliveChecker"), initial_run);
        return;
    }
    let run = read_run_value("dmliveChecker").expect("Run value should be written on Save");
    assert!(run.starts_with('"') && run.to_lowercase().ends_with("dmlivechecker.exe\" /tray"), "run value = {run:?}");
    assert!(run.to_lowercase().contains("target"), "run value should point at the tested exe: {run:?}");
    // Settings dialog Save triggers a rescan (fails fast here, but packages are kept).
    assert!(wait_until(3000, || h.state().packages.len() == 5));
    let _ = (path_edit, interval_edit, theme_combo);

    // Reopen, disable startup, Save: Run value is removed.
    send_cmd(h.hwnd, ID_BTN_SETTINGS, 0);
    let dlg = wait_for_dialog(h.pid).expect("Settings dialog did not reopen (2)");
    let startup2 = need_child(dlg, ID_SET_STARTUP);
    assert!(check_get(startup2), "startup checkbox should reflect saved state");
    check_set(startup2, false);
    send_cmd(dlg, ID_SET_OK, 0);
    assert!(wait_until(3000, || unsafe { IsWindow(dlg) == 0 }));
    assert!(wait_until(3000, || !h.state().settings.startup), "startup should be saved as false");
    assert!(read_run_value("dmliveChecker").is_none(), "Run value must be removed when startup is unchecked");
    delete_run_value("dmliveChecker");
}

#[test]
fn ui_minimize_and_close_hide_to_tray() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("tray");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll, "Light")).unwrap();
    let (child, pid, hwnd) = Harness::spawn("tray", &appdata, &coll, false);
    let mut h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let items = need_child(h.hwnd, ID_ITEMS);
    assert!(wait_until(8000, || lv_count(items) == 5), "catalogue should fill");
    assert_ne!(unsafe { IsWindowVisible(h.hwnd) }, 0, "normal start is visible");

    // Minimize hides the window to the tray, like the reference app.
    unsafe {
        PostMessageW(h.hwnd, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
    }
    assert!(
        wait_until(2500, || unsafe { IsWindowVisible(h.hwnd) == 0 }),
        "minimizing should hide the window"
    );
    assert!(unsafe { IsIconic(h.hwnd) != 0 }, "the hidden window keeps its minimized state");

    // A second instance restores and un-minimizes the window.
    let mut second = Command::new(&h.exe)
        .env("DMLIVE_TEST_PROFILE", std::process::id().to_string())
        .env("LOCALAPPDATA", &h.appdata)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("second instance");
    assert!(wait_until(4000, || matches!(second.try_wait(), Ok(Some(_)))), "second instance must exit");
    let _ = second.wait();
    assert!(
        wait_until(3000, || unsafe { IsWindowVisible(h.hwnd) != 0 && IsIconic(h.hwnd) == 0 }),
        "second instance should restore the minimized window"
    );

    // Closing the window hides it to the tray; the process keeps running.
    unsafe {
        PostMessageW(h.hwnd, WM_CLOSE, 0, 0);
    }
    assert!(
        wait_until(2500, || unsafe { IsWindowVisible(h.hwnd) == 0 }),
        "close should hide the window"
    );
    std::thread::sleep(Duration::from_millis(250));
    assert!(matches!(h.child.try_wait(), Ok(None)), "process must keep running in the tray after close");
}

#[test]
fn ui_first_run_setup_and_cancel_quits() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("firstrun");
    let (child, pid, hwnd) = Harness::spawn("firstrun", &appdata, &coll, true);
    let mut h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    // Not configured: the window is shown and the setup dialog opens by itself.
    let dlg = wait_for_dialog(h.pid).expect("first-run setup dialog did not open");
    assert_eq!(title_of(dlg), "Set up dmlive Checker");
    assert_eq!(unsafe { IsWindowVisible(h.hwnd) }, 1);
    let ok_btn = need_child(dlg, ID_SET_OK);
    assert_eq!(title_of(ok_btn), "Save && scan");
    assert_eq!(unsafe { send(need_child(dlg, ID_SET_STARTUP), BM_GETCHECK, 0, 0) }, BST_CHECKED as isize);
    // Cancel on first run quits the application without creating a state file.
    send_cmd(dlg, ID_SET_CANCEL, 0);
    let exited = wait_until(4000, || matches!(h.child.try_wait(), Ok(Some(_))));
    assert!(exited, "first-run cancel should exit the app");
    assert!(!h.state_path.exists(), "no state.xml should be written before the first Save");
}

#[test]
fn ui_single_instance_signals_running_copy() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("single");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll, "Light")).unwrap();
    let (child, pid, hwnd) = Harness::spawn("single", &appdata, &coll, true);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    assert_eq!(unsafe { IsWindowVisible(h.hwnd) }, 0, "/tray start should be hidden");
    // A second instance started without /tray signals the first one and exits.
    let mut second = Command::new(&h.exe)
        .env("DMLIVE_TEST_PROFILE", std::process::id().to_string())
        .env("LOCALAPPDATA", &h.appdata)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("second instance");
    let status = wait_until(4000, || matches!(second.try_wait(), Ok(Some(_))));
    if !status {
        let _ = second.kill();
        let _ = second.wait();
        panic!("second instance did not exit");
    }
    assert!(wait_until(3000, || unsafe { IsWindowVisible(h.hwnd) != 0 }), "second instance should restore the hidden window");
}

/// Live check of the Add link dialog's wiki page lookup (needs real network access).
#[test]
#[ignore]
fn ui_add_link_page_live() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("addlive");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll, "Light")).unwrap();
    let exe = test_exe();
    let child = Command::new(&exe)
        .arg("/tray")
        .env("DMLIVE_TEST_PROFILE", std::process::id().to_string())
        .env("LOCALAPPDATA", &appdata)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut hwnd: HWND = std::ptr::null_mut();
    assert!(wait_until(8000, || {
        if let Some(h) = find_class(pid, "DmLiveMain", false) {
            hwnd = h;
            true
        } else {
            false
        }
    }));
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    send_cmd(h.hwnd, ID_BTN_ADD, 0);
    let dlg = wait_for_dialog(h.pid).expect("Add dialog did not open");
    let input = need_child(dlg, ID_ADD_INPUT);
    edit_set(input, "https://dmlive.wiki/w/index.php?curid=2789");
    send_cmd(dlg, ID_ADD_OK, 0);
    let choices = need_child(dlg, ID_ADD_CHOICES);
    assert!(wait_until(20000, || unsafe { IsWindowVisible(choices) != 0 }), "choices list did not appear");
    let n = unsafe { send(choices, LB_GETCOUNT, 0, 0) };
    assert!(n >= 1, "expected at least one ZIP choice");
    send_cmd(dlg, ID_ADD_CANCEL, 0);
    assert!(wait_until(2000, || unsafe { IsWindow(dlg) == 0 }));
}

#[test]
fn ui_theme_preview_hidden_page_and_tab_stability() {
    use dmlive_checker::ui::base::palette_for;
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("theme");
    make_collection(&coll);
    let mut xml = sample_state(&coll, "Light");
    let extra: String = (0..90).map(|i| format!(
        r#"<Package Name="item{i}.zip" Title="Concert {i}" Url="https://media.dmlive.wiki/downloads/item{i}.zip" Page="17" Discovered="0" Unread="false" LastLocal="0" />"#
    )).collect();
    xml = xml.replace("</Packages>", &format!("{extra}</Packages>"));
    std::fs::write(&state_path, xml).unwrap();
    let (child, pid, hwnd) = Harness::spawn("theme", &appdata, &coll, false);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let items = need_child(hwnd, ID_ITEMS);
    let jobs = need_child(hwnd, ID_JOBS);
    let status = need_child(hwnd, ID_STATUS);
    assert!(wait_until(8000, || lv_count(items) == 95 && title_of(status).contains("Click for details")));
    let colors = |dark| unsafe {
        let p = palette_for(dark);
        [items, jobs].iter().all(|&list| {
            send(list, LVM_GETBKCOLOR, 0, 0) as u32 == p.paper &&
            send(list, LVM_GETTEXTCOLOR, 0, 0) as u32 == p.ink &&
            send(list, LVM_GETTEXTBKCOLOR, 0, 0) as u32 == p.paper
        })
    };
    assert!(colors(false));
    lv_set_selected(pid, items, 62, true);
    unsafe {
        send(items, LVM_ENSUREVISIBLE, 62, 0);
        let top = send(items, LVM_GETTOPINDEX, 0, 0);
        assert!(top > 0);
        for _ in 0..12 {
            send(hwnd, WM_COMMAND, ID_TAB_DL as usize, 0);
            assert!(IsWindowVisible(jobs) != 0 && IsWindowVisible(items) == 0);
            send(hwnd, WM_COMMAND, ID_TAB_REC as usize, 0);
            assert!(IsWindowVisible(items) != 0 && IsWindowVisible(jobs) == 0);
            assert_eq!(send(items, LVM_GETTOPINDEX, 0, 0), top);
            assert_ne!(send(items, LVM_GETITEMSTATE, 62, LVIS_SELECTED as isize), 0);
        }
        send(hwnd, WM_COMMAND, ID_TAB_DL as usize, 0);
        send_cmd(hwnd, ID_BTN_SETTINGS, 0);
        let dlg = wait_for_dialog(pid).unwrap();
        let combo = need_child(dlg, ID_SET_THEME);
        // Previewing a selection must not close the picker. Enter commits
        // that choice without immediately saving the entire dialog.
        send(combo, CB_SHOWDROPDOWN, 1, 0);
        send(combo, CB_SETCURSEL, 2, 0);
        send(dlg, WM_COMMAND, (ID_SET_THEME | (CBN_SELCHANGE << 16)) as usize, combo as isize);
        assert!(colors(true));
        assert_ne!(send(combo, CB_GETDROPPEDSTATE, 0, 0), 0);
        PostMessageW(combo, WM_KEYDOWN, windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RETURN as usize, 0);
        assert!(wait_until(2000, || send(combo, CB_GETDROPPEDSTATE, 0, 0) == 0));
        assert_ne!(IsWindow(dlg), 0);
        for dark in [true, false, true] {
            send(combo, CB_SETCURSEL, if dark { 2 } else { 1 }, 0);
            send(dlg, WM_COMMAND, (ID_SET_THEME | (1 << 16)) as usize, combo as isize);
            assert!(colors(dark), "theme mismatch on active or hidden list");
        }
        send_cmd(dlg, ID_SET_CANCEL, 0);
        assert!(wait_until(3000, || IsWindow(dlg) == 0 && colors(false)));
        assert_eq!(h.state().settings.theme.as_str(), "Light");
        assert_ne!(IsWindowVisible(jobs), 0);
        send(hwnd, WM_COMMAND, ID_TAB_REC as usize, 0);
        assert_eq!(send(items, LVM_GETTOPINDEX, 0, 0), top);
        use windows_sys::Win32::Graphics::Gdi::{GetDC,GetDeviceCaps,ReleaseDC,LOGPIXELSX};
        let dc = GetDC(hwnd);
        let dpi = GetDeviceCaps(dc,LOGPIXELSX as i32);
        ReleaseDC(hwnd,dc);
        let px = |n:i32| (n*dpi+48)/96;
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, px(790), px(445), SWP_NOMOVE | SWP_NOZORDER);
        assert!(wait_until(2000, || {
            let mut r = RECT::default();
            GetClientRect(items, &mut r);
            let sum: i32 = (0..6).map(|i| send(items, LVM_GETCOLUMNWIDTH, i, 0) as i32).sum();
            sum == r.right && (GetWindowLongW(items, GWL_STYLE) as u32 & WS_HSCROLL) == 0
        }));
    
        for (list, count, tab) in [(items, 6usize, ID_TAB_REC), (jobs, 6, ID_TAB_DL)] {
            send(hwnd, WM_COMMAND, tab as usize, 0);
            assert_ne!(send(list, LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0) as u32 & LVS_EX_HEADERDRAGDROP, 0);
            let order = [2i32, 0, 1, 5, 4, 3];
            let buf = Remote::new(pid, std::mem::size_of_val(&order));
            buf.write(0, &order);
            assert_ne!(send(list, LVM_SETCOLUMNORDERARRAY, count, buf.ptr() as isize), 0);
            for i in 0..count {
                send(list, LVM_SETCOLUMNWIDTH, i, 320 + i as isize);
            }
            send(list, LVM_SCROLL, 170, 0);
            SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, px(850 + count as i32), px(500), SWP_NOMOVE | SWP_NOZORDER);
            send(hwnd, WM_COMMAND, ID_TAB_REC as usize, 0);
            send(hwnd, WM_COMMAND, ID_TAB_DL as usize, 0);
            send(hwnd, WM_COMMAND, tab as usize, 0);
            for i in 0..count {
                assert_eq!(send(list, LVM_GETCOLUMNWIDTH, i, 0), 320 + i as isize);
            }
            assert_ne!(send(list, LVM_GETCOLUMNORDERARRAY, count, buf.ptr() as isize), 0);
            let mut bytes = [0u8; 24];
            buf.read_into(0, &mut bytes);
            for i in 0..count {
                assert_eq!(bytes[i*4..i*4+4], order[i].to_ne_bytes());
            }
        }
    }
}

#[test]
fn ui_metadata_hidden_zip_and_intersecting_filters() {
    use dmlive_checker::ui::{ID_ADVANCED, ID_CLEAR_FILTERS, ID_TOUR, ID_FORMAT, ID_SOURCE};
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("facets");
    make_collection(&coll);
    let xml = sample_state(&coll, "Dark")
        .replace("rec-d.zip", "dm2024-04-08.aud.taper1.flac1644.zip")
        .replace("rec-c.zip", "dm2024-04-08.sbd.taper2.mp3320.zip");
    std::fs::write(&state_path, xml).unwrap();
    // Hidden ZIP package, tour first visually. Ensure subitem access is stable.
    std::fs::write(state_path.with_file_name("columns.txt"),
        "59 1 3 0 1 5 4 2 110 310 180 201 95 110\n").unwrap();
    let (child, pid, hwnd) = Harness::spawn("facets", &appdata, &coll, false);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let list = need_child(hwnd, ID_ITEMS);
    let search = need_child(hwnd, ID_SEARCH);
    assert!(wait_until(5000, || lv_count(list) == 5));
    let choose = |id, n| unsafe {
        let handle = need_child(hwnd, id);
        send(handle, CB_SETCURSEL, n, 0);
        send(hwnd, WM_COMMAND, (id | (CBN_SELCHANGE << 16)) as usize, handle as isize);
    };
    unsafe {
        let header = send(list, LVM_GETHEADER, 0, 0) as HWND;
        assert_eq!(send(header, HDM_GETITEMCOUNT, 0, 0), 5);
        assert_eq!(send(header, HDM_ORDERTOINDEX, 0, 0), 2);
        use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
        let dc = GetDC(hwnd);
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(hwnd, dc);
        assert_eq!(send(list, LVM_GETCOLUMNWIDTH, 2, 0), (201 * dpi as isize + 48) / 96);
        send(hwnd, WM_COMMAND, ID_ADVANCED as usize, 0);
        assert_ne!(IsWindowVisible(need_child(hwnd, ID_TOUR)), 0);
    }
    choose(ID_TOUR, 1);
    assert_eq!(lv_count(list), 2);
    choose(ID_FORMAT, 1);
    choose(ID_SOURCE, 1);
    use dmlive_checker::ui::{ID_CODEC,ID_MEDIUM,ID_QUALITY,ID_ZIP_SIZE};
    for id in [ID_CODEC,ID_MEDIUM,ID_QUALITY,ID_ZIP_SIZE] {
        let control=need_child(hwnd,id);
        assert!(unsafe { IsWindowVisible(control)!=0 });
        // Only the matching FLAC variant may supply the remaining choices.
        assert_eq!(unsafe { send(control,CB_GETCOUNT,0,0) },2);
        choose(id,1);
    }
    assert_eq!(lv_count(list), 1);
    assert!(lv_text(pid, list, 0, 2).contains("Memento Mori"));
    assert_eq!(lv_text(pid, list, 0, 3), "FLAC");
    assert_eq!(lv_text(pid, list, 0, 4), "Audience");
    unsafe { send(hwnd, WM_COMMAND, ID_ADVANCED as usize, 0); }
    lv_set_selected(pid, list, 0, true);
    assert_eq!(unsafe { send(list, LVM_GETSELECTEDCOUNT, 0, 0) }, 1);
    edit_set(search, "taper2");
    assert!(wait_until(2000, || lv_count(list) == 0));
    unsafe { send(hwnd, WM_COMMAND, ID_CLEAR_FILTERS as usize, 0); }
    assert_eq!(lv_count(list), 1);
    assert_eq!(lv_text(h.pid, list, 0, 4), "Soundboard");
    // Filtering the selected package out must not select its replacement.
    assert_eq!(unsafe { send(list, LVM_GETSELECTEDCOUNT, 0, 0) }, 0);
    lv_set_selected(pid, list, 0, true);
    edit_set(search, "Memento Mori");
    assert!(wait_until(2000, || lv_count(list) == 2));
    let selected = unsafe { send(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize) };
    assert!(selected >= 0);
    assert_eq!(lv_text(pid, list, selected as i32, 4), "Soundboard");
    choose(ID_FILTER, 2);
    assert_eq!(lv_count(list), 1);
}

#[test]
fn ui_reader_from_grouped_recording_menu() {
    use dmlive_checker::ui::{M_CAT_CONCERT, M_READ_SOURCE, M_READ_CONCERT};
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("reader");
    std::fs::write(&state_path, sample_state(&coll, "Dark")).unwrap();
    let dir = state_path.with_file_name("wiki");
    std::fs::create_dir(&dir).unwrap();
    for (query, text) in [("curid=14", "## Lineage\n- Source-specific notes"),
        ("title=1994-05-05%20Delta%20Theatre", "## Set list\n1. Test item")] {
        let url = format!("https://dmlive.wiki/w/index.php?{query}");
        let key = crc32fast::hash(url.as_bytes());
        std::fs::write(dir.join(format!("{key:08x}.txt")), format!("{url}\n{text}")).unwrap();
    }
    let url = "https://dmlive.wiki/w/index.php?curid=14";
    let key = crc32fast::hash(url.as_bytes());
    let html = r#"<h2>Lineage</h2><p>Source-specific notes</p>
        <figure><img src="/images/ticket.png"><figcaption>Ticket</figcaption></figure>
        <h2>Watch</h2><p>YouTube</p>"#;
    let escaped = dmlive_checker::xml::escape_text(html);
    std::fs::write(dir.join(format!("{key:08x}.xml")),
        format!("{url}\n<api><parse><text>{escaped}</text></parse></api>")).unwrap();
    let picture = "https://dmlive.wiki/images/ticket.png";
    let key = crc32fast::hash(picture.as_bytes());
    std::fs::write(dir.join(format!("photo-{key:08x}.url")), picture).unwrap();
    std::fs::write(dir.join(format!("photo-{key:08x}.bin")), include_bytes!("../assets/mark.png")).unwrap();
    let (child, pid, hwnd) = Harness::spawn("reader", &appdata, &coll, false);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let list = need_child(hwnd, ID_ITEMS);
    assert!(wait_until(8000, || h.diag_log().contains("Wiki index check failed") && lv_count(list) == 5));
    assert_eq!(lv_text(pid, list, 0, 2), "rec-d.zip");
    unsafe {
        let mut rc = RECT::default();
        GetWindowRect(send(list, LVM_GETHEADER, 0, 0) as HWND, &mut rc);
        let point = (((rc.bottom - rc.top + 6) << 16) | 80) as isize;
        PostMessageW(list, WM_RBUTTONDOWN, 2, point);
        PostMessageW(list, WM_RBUTTONUP, 0, point);
        let mut popup = std::ptr::null_mut();
        assert!(wait_until(3000, || {
            popup = find_class(pid, "#32768", true).unwrap_or(std::ptr::null_mut());
            !popup.is_null()
        }));
        let menu = send(popup, 0x01e1, 0, 0) as HMENU; // MN_GETHMENU
        assert!(GetMenuItemCount(menu) > 0);
        let separators = (0..GetMenuItemCount(menu)).filter(|&i|
            GetMenuState(menu, i as u32, MF_BYPOSITION) & MF_SEPARATOR != 0).count();
        assert_eq!(separators, 4);
        for id in [M_READ_SOURCE, M_READ_CONCERT, M_CAT_CONCERT] {
            assert_eq!(GetMenuState(menu, id, MF_BYCOMMAND) & (MF_DISABLED | MF_GRAYED), 0);
        }
        for _ in 0..15 {
            if GetMenuState(menu, M_READ_CONCERT, MF_BYCOMMAND) & MF_HILITE != 0 { break; }
            PostMessageW(hwnd, WM_KEYDOWN, 40, 0);
            std::thread::sleep(Duration::from_millis(70));
        }
        assert_ne!(GetMenuState(menu, M_READ_CONCERT, MF_BYCOMMAND) & MF_HILITE, 0);
        PostMessageW(hwnd, WM_KEYDOWN, 13, 0);
        let dlg = wait_for_dialog(pid).unwrap();
        let body = need_child(dlg, 705);
        let content = || {
            let mut buf = [0u16; 512];
            let n = send(body, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize);
            String::from_utf16_lossy(&buf[..n as usize])
        };
        assert!(wait_until(2000, || content().contains("Test item")));
        send_cmd(dlg, 701, 0);
        assert!(wait_until(2000, || content().contains("Source-specific notes")));
        assert!(content().contains("Delta Theatre") && content().contains("Source 1"));
        assert!(!content().contains("YouTube"));
        assert!(dir.join("reader.sqlite3").is_file());
        assert!(!dir.join(format!("photo-{key:08x}.bin")).exists());
        let image = need_child(dlg, 708);
        assert!(IsWindowVisible(image) != 0);
        assert_eq!(send(need_child(dlg,711), CB_GETCOUNT,0,0), 2);
        let save=need_child(dlg,712);
        assert!(enabled(save));
        for expanded in [false,true] {
            let center=(100<<16)+100;
            let mut r=RECT::default();
            GetWindowRect(image,&mut r);
            let point=(((r.top+100)<<16)|(r.left+100)) as isize;
            send(image,WM_MOUSEWHEEL,480<<16,point);
            for k in 0..40 {send(image,WM_MOUSEMOVE,0,center+k);}
            send(image,WM_LBUTTONDOWN,1,center);
            send(image,WM_MOUSEMOVE,1,center+60);
            send(image,WM_LBUTTONUP,0,center+60);
            std::thread::sleep(Duration::from_millis(80));
            assert_eq!(IsWindowVisible(body)==0,expanded);
            send(image,WM_LBUTTONDOWN,1,center);
            send(image,WM_LBUTTONUP,0,center);
            assert!(wait_until(1500, || (IsWindowVisible(body)!=0)==expanded));
        }
        assert!(wait_until(1500, || IsWindowVisible(body)!=0));
        send_cmd(dlg, 702, 0);
        assert!(wait_until(2000, || content().contains("Test item")));
        assert_eq!(IsWindowVisible(image),0);
        send_cmd(dlg, 707, 0);
        assert!(wait_until(2000, || IsWindow(dlg) == 0 && enabled(hwnd)));
    }
}

#[test]
fn ui_technical_columns_and_archive_totals() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("technical");
    let name = "dm2024-04-08.aud.x.h265.1080p.zip";
    std::fs::write(coll.join("rec-b.flac.zip"),common::stored_zip("track.flac",&[1;1024])).unwrap();
    let folder = coll.join("rec-b.flac").join("disc");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("track.flac"), [2;4096]).unwrap();
    let zip = common::stored_zip("show.mkv", &[1;2048]);
    std::fs::write(coll.join(name), zip).unwrap();
    std::fs::write(&state_path, sample_state(&coll,"Dark").replace("rec-d.zip",name)).unwrap();
    std::fs::write(state_path.with_file_name("columns.txt"),
        "2047 0 0 1 3 5 7 4 6 8 9 10 2 110 190 190 150 88 108 95 120 138 100 118\n").unwrap();
    let (child, pid, hwnd) = Harness::spawn("technical", &appdata, &coll, false);
    let _h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let list = need_child(hwnd, ID_ITEMS);
    edit_set(need_child(hwnd, ID_SEARCH), "H.265");
    assert!(wait_until(8000, || lv_count(list)==1 && lv_text(pid,list,0,10)=="2.00 KiB"));
    assert_eq!(lv_text(pid,list,0,4),"MKV");
    assert_eq!(lv_text(pid,list,0,6),"H.265");
    assert_eq!(lv_text(pid,list,0,8),"1080p");
    assert_eq!(lv_text(pid,list,0,9),"—");
    unsafe {
        // Force overflow even on a wide desktop, then exercise both edges.
        let header=send(list,LVM_GETHEADER,0,0) as HWND;
        let mut client=RECT::default();
        GetClientRect(list,&mut client);
        send(list,LVM_SETCOLUMNWIDTH,1,client.right as isize + 300);
        let mut initial=RECT::default();
        GetWindowRect(header,&mut initial);
        for _ in 0..3 {
            send(list,WM_HSCROLL,SB_RIGHT as usize,0);
            let mut end=RECT::default();
            GetWindowRect(header,&mut end);
            assert!(end.left<initial.left);
            send(list,WM_HSCROLL,SB_LEFT as usize,0);
            let mut back=RECT::default();
            GetWindowRect(header,&mut back);
            assert_eq!(back.left,initial.left);
            assert_eq!(send(list,LVM_GETCOLUMNWIDTH,1,0),client.right as isize+300);
        }
    }
    edit_set(need_child(hwnd, ID_SEARCH), "Bravo Club");
    assert!(wait_until(2000, || lv_count(list)==1 && lv_text(pid,list,0,10)=="4.00 KiB"));
}

#[test]
fn ui_status_and_tour_routing_are_scoped_to_settings() {
    use dmlive_checker::ui::{ID_AUTO_TOUR, ID_TOUR_MANAGER, ID_CONCERT_FOLDERS};
    let _g = lock();
    let (root,appdata,coll,state_path)=Harness::dirs("tours");
    make_collection(&coll);
    let dest=coll.join("19 - Memento Mori Tour");
    std::fs::create_dir(&dest).unwrap();
    let name="dm2024-04-08.aud.foo.flac1644.zip";
    let concert = "2024-04-08 Lanxess-Arena, Cologne, Germany";
    std::fs::write(&state_path, sample_state(&coll, "Dark").replace("rec-d.zip", name)
        .replace("1994-05-05 Delta Theatre", concert)).unwrap();
    let (child,pid,hwnd)=Harness::spawn("tours",&appdata,&coll,false);
    let h=Harness {child,pid,hwnd,root,appdata,state_path,coll,exe:test_exe()};
    let list=need_child(hwnd,ID_ITEMS);
    assert!(wait_until(6000,||lv_count(list)==5 && lv_text(pid,list,0,0)=="New · Missing"));
    send_cmd(hwnd,ID_STATUS,0);
    let report=wait_for_dialog(pid).unwrap();
    assert!(title_of(report).starts_with("Collection status"));
    let mut body=[0u16;4096];
    let len=unsafe {send(need_child(report,841),WM_GETTEXT,body.len(),body.as_mut_ptr() as isize)};
    assert!(String::from_utf16_lossy(&body[..len as usize]).contains("Recording folder"));
    assert!(title_of(need_child(report,846)).contains("5 indexed"));
    send_cmd(report,844,0);
    assert!(wait_until(2000,||unsafe{IsWindow(report)==0}));
    for save in [false,true] {
        send_cmd(hwnd,ID_BTN_SETTINGS,0);
        let settings=wait_for_dialog(pid).unwrap();
        assert!(!check_get(need_child(settings,ID_AUTO_TOUR)));
        let concerts = need_child(settings, ID_CONCERT_FOLDERS);
        assert!(!check_get(concerts));
        assert!(enabled(concerts));
        send_cmd(settings,ID_TOUR_MANAGER,0);
        let mut manager=std::ptr::null_mut();
        assert!(wait_until(3000,||{
            manager=windows_of(pid).into_iter().find(|&w|title_of(w).starts_with("Tour folders")
                && unsafe { IsWindowVisible(w)!=0 }).unwrap_or(std::ptr::null_mut());
            !manager.is_null()
        }));
        let apply=need_child(manager,855);
        assert!(wait_until(4000,||enabled(apply)));
        assert!(title_of(need_child(manager,857)).contains("1 suggested"));
        send_cmd(manager,855,0);
        assert!(wait_until(2000,||unsafe{IsWindow(manager)==0} && enabled(settings)));
        check_set(need_child(settings,ID_AUTO_TOUR),true);
        check_set(concerts, true);
        send_cmd(settings, 522, 0);
        let mut editor = std::ptr::null_mut();
        assert!(wait_until(3000, || {
            editor = windows_of(pid).into_iter().find(|&w| title_of(w) == "Concert folder naming"
                && unsafe { IsWindowVisible(w) != 0 }).unwrap_or(std::ptr::null_mut());
            !editor.is_null()
        }));
        let field = need_child(editor, 870);
        edit_set(field, "%date%/invalid");
        assert!(!enabled(need_child(editor, 871)));
        edit_set(field, "[%date%] %CITY%{, %state%} - %venue%");
        send_cmd(editor, 871, 0);
        assert!(wait_until(2000, || unsafe { IsWindow(editor) == 0 }));

        let delete = need_child(settings, dmlive_checker::ui::ID_DELETE_ZIP);
        assert!(!enabled(delete));
        check_set(need_child(settings, ID_SET_EXTRACT), true);
        send_cmd(settings, ID_SET_EXTRACT, 0);
        assert!(wait_until(2000, || enabled(delete)));
        check_set(delete, true);
        send_cmd(settings,if save {ID_SET_OK} else {ID_SET_CANCEL},0);
        if save {
            assert!(answer_message_box(pid, IDNO as u32), "offer to review existing recordings");
        }
        assert!(wait_until(2000,||unsafe{IsWindow(settings)==0} && enabled(hwnd)));
        assert!(wait_until(3000,||h.state().settings.auto_tour==save));
        assert_eq!(h.state().settings.tour_folders.len(),usize::from(save));
        assert_eq!(h.state().settings.concert_folders, save);
        assert_eq!(h.state().settings.concert_pattern.contains("%CITY%"), save);
        assert!(!dest.join(concert).exists());
    }
    lv_set_selected(pid,list,0,true);
    assert!(wait_until(2000,||enabled(need_child(hwnd,ID_BTN_DOWNLOAD))));
    send_cmd(hwnd,ID_BTN_DOWNLOAD,0);
    assert!(wait_until(4000,||h.state().jobs.len()==2));
    let state=h.state();
    assert_eq!(state.jobs[0].root,h.coll.to_string_lossy());
    assert_eq!(state.jobs[1].root, dest.join("[2024-04-08] COLOGNE - Lanxess-Arena").to_string_lossy());
    assert!(state.jobs[1].concert);
    assert!(!state.jobs[0].concert);
    assert!(state.jobs[1].extract);
    assert!(state.jobs[1].delete_zip);
    assert!(!state.jobs[0].delete_zip);
    assert_eq!(state.jobs[1].name,name);
    assert!(h.coll.join("rec-a.zip").is_file());
}

#[test]
fn ui_nested_dialog_cancel_preserves_owner_chain_and_button_layout() {
    let _g = lock();
    let (root,appdata,coll,state_path)=Harness::dirs("nested-dialogs");
    make_collection(&coll);
    std::fs::write(&state_path, sample_state(&coll,"Dark")).unwrap();
    let (child,pid,hwnd)=Harness::spawn("nested-dialogs",&appdata,&coll,false);
    let h=Harness {child,pid,hwnd,root,appdata,state_path,coll,exe:test_exe()};

    // Test actual button messages, not just posted WM_COMMANDs.
    let click = |window, id| unsafe { PostMessageW(need_child(window,id), BM_CLICK,0,0); };
    let popup = |owner: HWND| {
        let mut found = None;
        assert!(wait_until(5000,||{
            found=windows_of(pid).into_iter().find(|&w| unsafe {
                GetWindow(w,GW_OWNER)==owner && IsWindowVisible(w)!=0
            });
            found.is_some() && !enabled(owner)
        }), "no modal child of {owner:?}");
        found.unwrap()
    };
    let owner_chain = |owner: HWND, closed: HWND| {
        assert!(wait_until(3000,|| unsafe {
            IsWindow(closed)==0 && IsWindowVisible(owner)!=0 && IsWindowEnabled(owner)!=0 &&
                IsWindowVisible(hwnd)!=0 && IsIconic(hwnd)==0
        }), "closing the child hid or disabled its owner");
        let z=windows_of(pid);
        if hwnd != owner {
            assert!(!enabled(hwnd), "the main window must stay disabled while Settings is open");
            assert!(z.iter().position(|&w|w==owner)<z.iter().position(|&w|w==hwnd));
        }
    };
    let equal_row = |parent, ids: &[u32]| {
        let rects=ids.iter().map(|&id| {
            let mut r=RECT::default();
            unsafe {GetWindowRect(need_child(parent,id),&mut r);}
            r
        }).collect::<Vec<_>>();
        let first=rects[0];
        let gap=rects[1].left-first.right;
        assert!(gap>0);
        for r in &rects {
            assert_eq!(r.right-r.left,first.right-first.left);
            assert_eq!(r.bottom-r.top,first.bottom-first.top);
            assert_eq!(r.top,first.top);
        }
        for pair in rects.windows(2) {
            assert!(((pair[1].left-pair[0].right)-gap).abs()<=1);
        }
    };

    for theme in [1,2] {
        send_cmd(hwnd,ID_BTN_SETTINGS,0);
        let settings=popup(hwnd);
        unsafe {
            let combo=need_child(settings,ID_SET_THEME);
            send(combo,CB_SETCURSEL,theme,0);
            send(settings,WM_COMMAND,(ID_SET_THEME|(CBN_SELCHANGE<<16)) as usize,combo as isize);
        }
        equal_row(settings,&[512,515,510,511]);
        for how in [0,1,2] {
            click(settings,522);
            let editor=popup(settings);
            edit_set(need_child(editor,870),"[%date%] %CITY%");
            if how==0 {
                // A close request to the disabled main window must not hide it.
                unsafe {send(hwnd,WM_CLOSE,0,0);}
                assert!(unsafe {IsWindowVisible(hwnd)!=0});
            }
            match how {
                0=>click(editor,872),
                1=>unsafe{PostMessageW(editor,WM_KEYDOWN,0x1b,0);},
                _=>unsafe{PostMessageW(editor,WM_CLOSE,0,0);}
            }
            owner_chain(settings,editor);
        }
        click(settings,519);
        let manager=popup(settings);
        equal_row(manager,&[852,853,859]);
        equal_row(manager,&[855,856]);
        click(manager,852);
        let picker=popup(manager);
        assert_eq!(class_of(picker),"#32770");
        click(picker,IDCANCEL as u32);
        assert!(wait_until(3000, || unsafe{IsWindow(picker)==0} && enabled(manager)));
        assert!(!enabled(settings));
        assert!(unsafe{IsWindowVisible(settings)!=0 && IsWindowVisible(hwnd)!=0});
        click(manager,856);
        owner_chain(settings,manager);
        click(settings,502);
        let picker=popup(settings);
        click(picker,IDCANCEL as u32);
        owner_chain(settings,picker);
        click(settings,515);
        assert!(wait_until(3000, || unsafe{IsWindowVisible(need_child(settings,517))!=0}));
        equal_row(settings,&[516,518,517]);
        click(settings,512);
        assert!(wait_until(2000, || unsafe{IsWindowVisible(need_child(settings,510))!=0}));
        click(settings,511);
        owner_chain(hwnd,settings);
        assert!(h.state().settings.concert_pattern.is_empty());
    }
}

/// Time the whole synchronous edit -> filter -> native list update path.
/// No live requests, user catalogue, or machine-specific performance threshold.
#[test]
#[ignore = "manual release timing"]
fn catalogue_search_timing() {
    let _g = lock();
    let (root, appdata, coll, state_path) = Harness::dirs("timing");
    let mut state = dmlive_checker::state::from_xml(&sample_state(&coll,"Dark")).unwrap();
    let seed = state.packages[0].clone();
    state.jobs.clear();
    state.packages = (0..1200).map(|i| {
        let mut p = seed.clone();
        p.name = format!("dm2024-04-08.aud.taper{i}.0.flac1644.zip");
        p.title = format!("2024-04-08 Arena, City {i}/Source 1");
        p.url = format!("https://media.dmlive.wiki/downloads/{}",p.name);
        p
    }).collect();
    Store::save(&state_path, &state).unwrap();
    let (child, pid, hwnd) = Harness::spawn("timing", &appdata, &coll, false);
    let h = Harness { child, pid, hwnd, root, appdata, state_path, coll, exe: test_exe() };
    let list = need_child(hwnd, ID_ITEMS);
    let search = need_child(hwnd, ID_SEARCH);
    assert!(wait_until(8000, || h.diag_log().contains("Wiki index check failed") && lv_count(list)==1200));
    let mut times = Vec::new();
    for pass in 0..11 {
        for (term, expected) in [("a",1200), ("arena",1200), ("city 1",311), ("city 11",111),
                                  ("city 117",11), ("city 1178",1), ("no result",0), ("",1200)] {
            let start=Instant::now();
            edit_set(search,term);
            let elapsed=start.elapsed().as_micros();
            assert_eq!(lv_count(list),expected);
            if pass>0 {times.push(elapsed);}
        }
    }
    times.sort_unstable();
    println!("80 edits, median {} us, p95 {} us, total {} us",times[39],times[75],times.iter().sum::<u128>());
}

#[test]
fn ui_bulk_zip_review_and_retry_all() {
    use std::fs;
    use dmlive_checker::state::{from_xml, to_xml, Job};
    let _g = lock();
    for delete in [false,true] {
        let (root,appdata,coll,state_path)=Harness::dirs(if delete {"bulk-delete"} else {"bulk-keep"});
        let mut state=from_xml(&sample_state(&coll,"Dark")).unwrap();
        state.settings.extract=true;
        state.settings.delete_zip=delete;
        state.jobs.clear();
        let data=common::stored_zip("sample.bin", b"fixture");
        for (name,phase) in [("paused.zip",Phase::Paused),("failed.zip",Phase::Error)] {
            let mut j=Job::new(format!("https://media.dmlive.wiki/downloads/{name}"),
                name.into(),coll.to_string_lossy().into_owned(),false);
            j.status=phase;
            fs::create_dir(j.work()).unwrap();
            fs::write(j.work().join("owner"),&j.id).unwrap();
            fs::write(j.work().join("published"),data.len().to_string()).unwrap();
            fs::write(j.target(),&data).unwrap();
            state.jobs.push(j);
        }
        let dir=coll.join("Tour").join("Concert");
        let external=coll.with_file_name("External");
        fs::create_dir_all(&external).unwrap();
        fs::write(external.join("outside.zip"),&data).unwrap();
        fs::create_dir_all(dir.join("existing")).unwrap();
        fs::create_dir_all(dir.join(".dmlive-job.work")).unwrap();
        for name in ["existing.zip","first.zip","second.ZIP",".dmlive-job.work/partial.zip"] {
            fs::write(dir.join(name),&data).unwrap();
        }
        fs::write(&state_path,to_xml(&state)).unwrap();
        let (child,pid,hwnd)=Harness::spawn("bulk",&appdata,&coll,false);
        let h=Harness {child,pid,hwnd,root,appdata,state_path,coll,exe:test_exe()};
        send_cmd(hwnd,ID_TAB_DL,0);
        send_cmd(hwnd,307,0);
        assert!(wait_until(8000,||h.state().jobs.iter().all(|j|j.finished())));
        assert!(h.coll.join("paused/sample.bin").exists() && h.coll.join("failed/sample.bin").exists());
        send_cmd(hwnd,ID_TAB_REC,0);
        send_cmd(hwnd,315,0);
        let dlg=wait_for_dialog(pid).unwrap();
        let list=need_child(dlg,957);
        assert!(wait_until(5000,||lv_count(list)==2));
        assert!(enabled(hwnd));
        assert!(unsafe {GetWindow(dlg,GW_OWNER)}.is_null());
        send_cmd(hwnd,ID_TAB_DL,0);
        assert!(wait_until(2000,||unsafe{IsWindowVisible(need_child(hwnd,ID_JOBS))!=0}));
        send_cmd(hwnd,ID_TAB_REC,0);
        for (cmd,answer) in [(959,954),(959,958),(953,958)] {
            send_cmd(dlg,cmd,0);
            let mut confirm=std::ptr::null_mut();
            assert!(wait_until(2000,|| {
                confirm=windows_of(pid).into_iter().find(|&w| title_of(w).starts_with("Confirm extraction")).unwrap_or_default();
                !confirm.is_null()
            }));
            send_cmd(confirm,answer,0);
            assert!(wait_until(3000,||unsafe{IsWindow(confirm)==0}));
            let expected=if answer==954 {2} else if cmd==959 {1} else {0};
            assert!(wait_until(5000,||lv_count(list)==expected && enabled(need_child(dlg,954))));
            assert_eq!(dir.join("first/sample.bin").exists(),answer==958);
            assert_eq!(dir.join("second/sample.bin").exists(),cmd==953);
        }
        assert_eq!(dir.join("first.zip").exists(),!delete);
        assert_eq!(dir.join("second.ZIP").exists(),!delete);
        assert!(external.join("outside.zip").exists() && !external.join("outside").exists());
        assert!(dir.join("existing.zip").exists());
        assert!(!dir.join("existing/sample.bin").exists());
        assert!(dir.join(".dmlive-job.work/partial.zip").exists());
        send_cmd(dlg,954,0);
        assert!(wait_until(2000,||unsafe{IsWindow(dlg)==0}));
    }
}
