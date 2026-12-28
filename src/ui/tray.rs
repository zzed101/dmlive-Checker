//! Notification-area icon, balloon tips and native tooltips.

use super::*;
use windows_sys::core::PCWSTR;
use crate::util;
use std::cell::Cell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[repr(C)]
#[allow(non_snake_case)]
#[derive(Clone, Copy)]
struct ToolInfoW {
    cbSize: u32,
    uFlags: u32,
    hwnd: HWND,
    uId: usize,
    rect: RECT,
    hinst: HINSTANCE,
    lpszText: *mut u16,
    lParam: LPARAM,
    lpReserved: *mut core::ffi::c_void,
}

pub struct Tray {
    pub icon: HICON,
    pub added: bool,
    tip: String,
}

impl Default for Tray {
    fn default() -> Self {
        Tray { icon: std::ptr::null_mut(), added: false, tip: String::new() }
    }
}

// NOTIFYICONDATAW is packed on x86. Build the arrays in aligned locals
// and assign by value instead of borrowing the packed fields.
fn tray_text<const N: usize>(s: &str) -> [u16; N] {
    let mut dst = [0; N];
    let mut offset = 0;
    for ch in s.chars() {
        let end = offset + ch.len_utf16();
        if end >= N { break; }
        ch.encode_utf16(&mut dst[offset..end]);
        offset = end;
    }
    dst
}

fn base_nid() -> NOTIFYICONDATAW {
    let a = app();
    unsafe {
        let mut n: NOTIFYICONDATAW = std::mem::zeroed();
        n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = a.hwnd;
        n.uID = 1;
        n
    }
}

pub fn init() {
    unsafe {
        let a = app();
        let inst = a.inst;
        let sm = GetSystemMetrics(SM_CXSMICON);
        let icon = LoadImageW(
            inst,
            1usize as PCWSTR,
            IMAGE_ICON,
            sm,
            sm,
            LR_DEFAULTCOLOR,
        );
        let icon = if icon.is_null() { LoadIconW(inst, 1usize as PCWSTR) } else { icon };
        a.tray.icon = icon;
        let mut n = base_nid();
        n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = icon;
        n.szTip = tray_text(crate::state::PRODUCT_NAME);
        let ok = Shell_NotifyIconW(NIM_ADD, &n);
        a.tray.added = ok != 0;
        a.tray.tip.clear();
    }
}

pub fn set_tip(tip: &str) {
    let a = app();
    if !a.tray.added || a.tray.tip == tip { return; }
    unsafe {
        let mut n = base_nid();
        n.uFlags = NIF_TIP;
        n.szTip = tray_text(tip);
        if Shell_NotifyIconW(NIM_MODIFY, &n) != 0 { a.tray.tip = tip.into(); }
    }
}

pub fn balloon(title: &str, text: &str, warning: bool, timeout_ms: u32) {
    let a = app();
    if !a.tray.added {
        return;
    }
    unsafe {
        let mut n = base_nid();
        n.uFlags = NIF_INFO;
        n.szInfoTitle = tray_text(title);
        n.szInfo = tray_text(text);
        n.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        n.Anonymous.uTimeout = timeout_ms;
        Shell_NotifyIconW(NIM_MODIFY, &n);
    }
}

pub fn remove() {
    let a = app();
    if a.tray.added {
        unsafe {
            let n = base_nid();
            Shell_NotifyIconW(NIM_DELETE, &n);
        }
        a.tray.added = false;
    }
}

// ------------------------------------------------------------- tooltips

thread_local! {
    static TIPS: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
}

pub fn tips_init() {
    unsafe {
        let a = app();
        let class = util::wide("tooltips_class32");
        let h = CreateWindowExW(
            WS_EX_TOPMOST,
            class.as_ptr(),
            std::ptr::null(),
            WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
            -32000,
            -32000,
            10,
            10,
            a.hwnd,
            std::ptr::null_mut(),
            a.inst,
            std::ptr::null(),
        );
        if !h.is_null() {
            TIPS.with(|t| t.set(h));
        }
    }
}

pub fn theme_tips() {
    TIPS.with(|tips| unsafe { ctl::theme_tooltip(tips.get()); });
}

pub fn tip_add(tool: HWND, text: &str) {
    if tool.is_null() {
        return;
    }
    unsafe {
        let a = app();
        let tips = TIPS.with(|t| t.get());
        if tips.is_null() {
            return;
        }
        let w = util::wide(text);
        let leaked: &'static mut [u16] = Box::leak(w.into_boxed_slice());
        let mut ti: ToolInfoW = std::mem::zeroed();
        ti.cbSize = std::mem::size_of::<ToolInfoW>() as u32;
        ti.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
        ti.hwnd = a.hwnd;
        ti.uId = tool as usize;
        ti.lpszText = leaked.as_mut_ptr();
        SendMessageW(tips, TTM_ADDTOOLW, 0, &ti as *const ToolInfoW as isize);
    }
}

/// Shows the notification-area context menu at the cursor.
pub fn show_menu() {
    let hwnd = app().hwnd;
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
    }
    let entries = vec![
        menu::item_bold(M_TRAY_OPEN, "Open dmlive Checker"),
        menu::item(M_TRAY_DOWNLOADS, "Downloads", true),
        menu::item(M_TRAY_CHECK, "Check now", true),
        menu::item(M_TRAY_ADDLINK, "Add link…", true),
        menu::item(M_TRAY_COLLECTION, "Open collection", true),
        menu::sep(),
        menu::item(M_TRAY_PAUSEALL, "Pause all", true),
        menu::item(M_TRAY_RESUMEALL, "Resume all", true),
        menu::item(M_TRAY_SETTINGS, "Settings", true),
        menu::sep(),
        menu::item(M_TRAY_EXIT, "Exit", true),
    ];
    if let Some(cmd) = menu::show(hwnd, pt.x, pt.y, &entries) {
        app().on_menu(cmd);
    }
}

/// Balloon click: restore, show the matching tab and reveal new or missing rows.
pub fn balloon_click() {
    let a = app();
    a.restore();
    a.tab_to(a.transfer_alert);
    if !a.transfer_alert {
        let any_unread = a.state.packages.iter().any(|p| p.unread);
        let idx = if any_unread { 2 } else { 1 };
        unsafe {
            a.advanced.choose(true);
            ctl::combo_select(a.filter, idx);
        }
        a.clear_search();
        a.fill();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_text_leaves_a_terminator_and_whole_characters() {
        assert_eq!(super::tray_text::<3>("a🎵"), [97, 0, 0]);
        assert_eq!(super::tray_text::<4>("abcde"), [97, 98, 99, 0]);
    }
}
