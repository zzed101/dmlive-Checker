//! Modal dialogs (Settings, Add link), native message boxes and the
//! conventional HKCU Run autostart registration.

use super::base::*;
use super::ctl::{self, BtnKind, Fg, LabelBg};
use super::proc::{self, DialogData, DialogKind, PanelKind};
use super::*;
use crate::links;
use crate::net;
use crate::state::{Appearance, Options, Package, PRODUCT_NAME};
use crate::util;
use std::cell::Cell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub mod reader;
pub mod report;
pub mod manager;
mod picker;
pub mod pattern;
pub mod update;
pub mod organize;
use picker::folder_browse;

thread_local! {
    static MODAL: Cell<bool> = const { Cell::new(false) };
    static CURRENT: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
}

pub fn modal_active() -> bool {
    MODAL.with(|m| m.get())
}

fn set_modal(v: bool) {
    MODAL.with(|m| m.set(v));
}

fn combo_mode(combo: HWND) -> Appearance {
    match unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) } {
        1 => Appearance::Light,
        2 => Appearance::Dark,
        _ => Appearance::System,
    }
}

pub fn preview_mode() -> Option<Appearance> {
    let mut dlg = CURRENT.with(|c| c.get());
    unsafe {
        while !dlg.is_null() {
            let combo = GetDlgItem(dlg, ID_SET_THEME as i32);
            if !combo.is_null() { return Some(combo_mode(combo)); }
            dlg = GetWindow(dlg, GW_OWNER);
        }
    }
    None
}

pub unsafe fn refresh_open_dialog() {
    let dlg = CURRENT.with(|c| c.get());
    if dlg.is_null() || IsWindow(dlg) == 0 { return; }
    apply_title_theme(dlg);
    reader::theme_changed(dlg);
    for id in [report::BODY, manager::LIST, ID_SET_PATH, ID_SET_INTERVAL_EDIT, ID_SET_THEME, ID_ADD_INPUT, ID_ADD_CHOICES] {
        let control = GetDlgItem(dlg, id as i32);
        if control.is_null() { continue; }
        if id == ID_SET_THEME {
            // SetWindowTheme closes a dropped picker while arrowing through
            // previews. The field and rows already draw from the palette.
            let mut info: COMBOBOXINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
            if GetComboBoxInfo(control, &mut info) != 0 && !info.hwndList.is_null() {
                InvalidateRect(info.hwndList, std::ptr::null(), 1);
            }
        } else {
            apply_era_theme(control);
        }
    }
    super::app::invalidate_tree(dlg);
}

unsafe fn message_owner(owner: HWND) -> HWND {
    let current = CURRENT.with(|c| c.get());
    if !current.is_null() && current != owner && IsWindow(current) != 0 &&
        GetAncestor(current, GA_ROOTOWNER) == GetAncestor(owner, GA_ROOTOWNER) &&
        IsWindowEnabled(owner) == 0 { current } else { owner }
}

unsafe fn message_box(owner: HWND, text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    let owner = message_owner(owner);
    let state = OwnerState::capture(owner);
    let t = util::wide(text);
    let c = util::wide(PRODUCT_NAME);
    let result = MessageBoxW(owner, t.as_ptr(), c.as_ptr(), style);
    state.restore(state.active());
    result
}

pub fn info_box(owner: HWND, text: &str) {
    unsafe { message_box(owner, text, MB_OK | MB_ICONINFORMATION); }
}

pub fn error_box(owner: HWND, text: &str) {
    unsafe { message_box(owner, text, MB_OK | MB_ICONWARNING); }
}

pub fn confirm(owner: HWND, text: &str) -> bool {
    unsafe { message_box(owner, text, MB_YESNO | MB_ICONQUESTION) == IDYES }
}

/// Writes or removes the conventional per-user Run entry. Called only when
/// the user saves the settings dialog with the sign-in option chosen.
pub fn set_startup(enable: bool) -> Result<(), String> {
    unsafe {
        let sub = util::wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let mut key: HKEY = std::ptr::null_mut();
        if enable {
            let mut disp: u32 = 0;
            let st = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                std::ptr::null(),
                &mut key,
                &mut disp,
            );
            if st != ERROR_SUCCESS {
                return Err(format!("Could not open the Run registry key (error {st})."));
            }
            let name = util::wide("dmliveChecker");
            let exe = util::exe_path();
            let value = util::wide(&format!("\"{exe}\" /tray"));
            let bytes: Vec<u8> = value.iter().flat_map(|u| u.to_le_bytes()).collect();
            let st = RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, bytes.as_ptr(), bytes.len() as u32);
            RegCloseKey(key);
            if st != ERROR_SUCCESS {
                return Err(format!("Could not write the startup setting (error {st})."));
            }
        } else {
            let st = RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key);
            if st == ERROR_SUCCESS {
                let name = util::wide("dmliveChecker");
                RegDeleteValueW(key, name.as_ptr());
                RegCloseKey(key);
            }
        }
        Ok(())
    }
}

/// The owner chain stays visible while a modal window is being edited.
#[derive(Clone, Copy)]
pub(super) struct OwnerState {
    owner: HWND,
    root: HWND,
    enabled: bool,
    root_visible: bool,
    focus: HWND,
}

impl OwnerState {
    pub(super) unsafe fn capture(owner: HWND) -> Self {
        let root = GetAncestor(owner, GA_ROOTOWNER);
        let focus = GetFocus();
        Self {
            owner, root,
            enabled: IsWindowEnabled(owner) != 0,
            root_visible: IsWindowVisible(root) != 0 && IsIconic(root) == 0,
            focus: if IsChild(owner, focus) != 0 { focus } else { std::ptr::null_mut() },
        }
    }

    unsafe fn enable(self) {
        if IsWindow(self.owner) != 0 {
            EnableWindow(self.owner, self.enabled as i32);
        }
    }

    // Raise the entire owned-window group only when returning to our own UI.
    // The disabled main window must stay behind Settings, above other apps.
    pub(super) unsafe fn restore(self, activate: bool) {
        if IsWindow(self.owner) == 0 { return; }
        self.enable();
        if self.root_visible && IsWindow(self.root) != 0 {
            if IsIconic(self.root) != 0 { ShowWindow(self.root, SW_RESTORE); }
            else if IsWindowVisible(self.root) == 0 { ShowWindow(self.root, SW_SHOWNOACTIVATE); }
            if activate {
                SetWindowPos(self.root, HWND_TOP, 0, 0, 0, 0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        if activate && self.enabled && IsWindowVisible(self.owner) != 0 {
            SetWindowPos(self.owner, HWND_TOP, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            SetActiveWindow(self.owner);
            if IsWindow(self.focus) != 0 && IsChild(self.owner, self.focus) != 0 &&
                IsWindowVisible(self.focus) != 0 && IsWindowEnabled(self.focus) != 0 {
                SetFocus(self.focus);
            }
        }
    }

    pub(super) unsafe fn active(self) -> bool {
        let foreground = GetForegroundWindow();
        foreground.is_null() || GetAncestor(foreground, GA_ROOTOWNER) == self.root
    }
}

/// Re-enable the immediate owner before destroying the active dialog.
/// Destroying it first makes Windows look for an unrelated active window.
pub(super) unsafe fn close_dialog(hwnd: HWND) {
    if IsWindow(hwnd) == 0 { return; }
    let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
    if !data.is_null() && matches!(&(*data).kind, DialogKind::Review(r) if r.moving) { return; }
    let owner = if data.is_null() { None } else { (*data).modal_owner.take() };
    let activate = owner.is_some_and(|o| o.active());
    if let Some(o) = owner { o.enable(); }
    DestroyWindow(hwnd);
    organize::release(hwnd);
    if let Some(o) = owner { o.restore(activate); }
}

struct NativeDialog {
    previous: HWND,
    hwnd: HWND,
    owner: HWND,
    data: *mut DialogData,
}

impl Drop for NativeDialog {
    fn drop(&mut self) {
        unsafe {
            close_dialog(self.hwnd);
            // Handle an externally destroyed window or a nested WM_QUIT too.
            if let Some(owner) = (*self.data).modal_owner.take() {
                owner.restore(owner.active());
            }
            drop(Box::from_raw(self.data));
            if CURRENT.with(|c| c.get()) == self.hwnd {
                CURRENT.with(|c| c.set(self.previous));
                set_modal(!self.previous.is_null());
            }
        }
    }
}

unsafe fn create_dialog(
    owner: HWND,
    title: &str,
    client_w: i32,
    client_h: i32,
    data_box: Box<DialogData>,
) -> Result<NativeDialog, String> {
    let inst = app().inst;
    let class = util::wide("DmLiveDialog");
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let exstyle = WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT;
    let mut rc = RECT { left: 0, top: 0, right: client_w, bottom: client_h };
    // Use a temporary window of the same dialog kind to keep the pointer alive.
    let data = Box::into_raw(data_box);
    AdjustWindowRectEx(&mut rc, style, 0, exstyle);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let mut orc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    GetWindowRect(owner, &mut orc);
    let ow = orc.right - orc.left;
    let oh = orc.bottom - orc.top;
    let x = orc.left + (ow - w) / 2;
    let y = orc.top + (oh - h) / 2;
    let tw = util::wide(title);
    let hwnd = CreateWindowExW(
        exstyle,
        class.as_ptr(),
        tw.as_ptr(),
        style,
        x,
        y,
        w,
        h,
        owner,
        std::ptr::null_mut(),
        inst,
        data as *const core::ffi::c_void,
    );
    if hwnd.is_null() {
        drop(Box::from_raw(data));
        return Err("Could not create the dialog window.".into());
    }
    (*data).hwnd = hwnd;
    Ok(NativeDialog { hwnd, owner, data, previous: CURRENT.with(|c|c.get()) })
}

// Size to the work area on the owner's monitor, including high DPI displays.
unsafe fn resizable(hwnd: HWND, owner: HWND, w: i32, h: i32) {
    SetWindowLongW(hwnd, GWL_STYLE, GetWindowLongW(hwnd, GWL_STYLE) | (WS_THICKFRAME | WS_MAXIMIZEBOX) as i32);
    let mut mon = MONITORINFO::default();
    mon.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mon);
    let area = mon.rcWork;
    let mut rc = RECT::default();
    GetWindowRect(owner, &mut rc);
    let width = (w + d(16)).min(area.right - area.left).max(d(660));
    let height = (h + d(40)).min(area.bottom - area.top).max(d(310));
    let x = ((rc.left + rc.right - width)/2).min(area.right - width).max(area.left);
    let y = ((rc.top + rc.bottom - height)/2).min(area.bottom - height).max(area.top);
    SetWindowPos(hwnd, std::ptr::null_mut(), x,y,width,height,SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE);
}

unsafe fn run_modal(dlg: &NativeDialog, initial_focus: HWND, select_all: bool) {
    let hwnd = dlg.hwnd;
    let data = dlg.data;
    set_modal(true);
    CURRENT.with(|c| c.set(hwnd));
    (*data).modal_owner = Some(OwnerState::capture(dlg.owner));
    EnableWindow(dlg.owner, 0);
    ShowWindow(hwnd, SW_SHOW);
    UpdateWindow(hwnd);
    if !initial_focus.is_null() {
        SetFocus(initial_focus);
        if select_all {
            SendMessageW(initial_focus, EM_SETSEL, 0, -1);
        }
    }
    SetForegroundWindow(hwnd);
    let mut msg: MSG = std::mem::zeroed();
    while IsWindow(hwnd) != 0 {
        let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
        if r <= 0 {
            if r == 0 { PostQuitMessage(msg.wParam as i32); }
            break;
        }
        // Some Windows configurations send the wheel to the focused text control.
        if msg.message == WM_MOUSEWHEEL && matches!((*data).kind, DialogKind::Reader(_)) {
            let image = GetDlgItem(hwnd,reader::PHOTO as i32);
            if WindowFromPoint(msg.pt) == image && image != msg.hwnd {
                SendMessageW(image,WM_MOUSEWHEEL,msg.wParam,msg.lParam);
                continue;
            }
        }
        let mut handled = false;
        if msg.message == WM_KEYDOWN && (msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd) != 0) {
            let focus = GetFocus();
            // Enter and Escape operate on an expanded picker first.
            if (msg.hwnd == (*data).theme_combo || GetDlgCtrlID(msg.hwnd) == reader::SECTION as i32) &&
                SendMessageW(msg.hwnd, CB_GETDROPPEDSTATE, 0, 0) != 0 &&
                matches!(msg.wParam as u16, VK_RETURN | VK_ESCAPE) {
                DispatchMessageW(&msg);
                continue;
            }
            match msg.wParam as u32 {
                x if x == VK_TAB as u32 => {
                    dialog_tab(data, focus, (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0);
                    handled = true;
                }
                x if x == VK_RETURN as u32 => {
                    if matches!((*data).kind, DialogKind::Reader(_)) {
                        if GetDlgCtrlID(focus) == reader::SECTION as i32 {
                            SendMessageW(focus, CB_SHOWDROPDOWN, 1, 0);
                        } else if (*data).tab_order.contains(&focus) && GetDlgCtrlID(focus) != reader::BODY {
                            SendMessageW(focus, BM_CLICK, 0, 0);
                        }
                    } else {
                        dialog_enter(data, focus);
                    }
                    handled = true;
                }
                x if x == VK_ESCAPE as u32 && (*data).in_subpage => {
                    switch_section(data,false);
                    handled = true;
                }
                x if x == VK_ESCAPE as u32 => {
                    if let DialogKind::Reader(r) = &mut (*data).kind {
                        if r.reduce_photo() { continue; }
                    }
                    close_dialog(hwnd);
                    handled = true;
                }
                x if x == VK_SPACE as u32 => {
                    if focus == (*data).choices && dialog_toggle_choice(data, -2) {
                        handled = true;
                    }
                }
                _ => {}
            }
        }
        if handled {
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

pub unsafe fn bulk_key(msg: &MSG) -> bool {
    let hwnd = organize::window();
    if hwnd.is_null() || msg.message != WM_KEYDOWN ||
        (msg.hwnd != hwnd && IsChild(hwnd,msg.hwnd)==0) { return false; }
    let data = GetWindowLongPtrW(hwnd,GWLP_USERDATA) as *mut DialogData;
    match msg.wParam as u16 {
        VK_TAB => dialog_tab(data, GetFocus(), GetKeyState(VK_SHIFT as i32)<0),
        VK_RETURN => dialog_enter(data,GetFocus()),
        VK_ESCAPE => close_dialog(hwnd),
        _ => return false,
    }
    true
}

unsafe fn dialog_tab(data: *mut DialogData, focus: HWND, shift: bool) {
    let order: Vec<_> = (*data).tab_order.iter().copied()
        .filter(|&control| IsWindowVisible(control) != 0 && IsWindowEnabled(control) != 0)
        .collect();
    if order.is_empty() {
        return;
    }
    let pos = order.iter().position(|&h| h == focus);
    let next = match pos {
        Some(i) => {
            if shift {
                (i + order.len() - 1) % order.len()
            } else {
                (i + 1) % order.len()
            }
        }
        None => 0,
    };
    let target = order[next];
    SetFocus(target);
    if target == (*data).path_edit || target == (*data).add_input {
        SendMessageW(target, EM_SETSEL, 0, -1);
    }
}

unsafe fn dialog_enter(data: *mut DialogData, focus: HWND) {
    let ok = (*data).ok_button;
    let cancel = (*data).cancel_button;
    let browse = (*data).browse_button;
    if matches!((*data).kind, DialogKind::Naming) {
        SendMessageW(if focus == (*data).path_edit { ok } else { focus }, BM_CLICK, 0, 0);
    } else if matches!((*data).kind,DialogKind::Tours(_)) {
        if GetDlgCtrlID(focus)==manager::LIST as i32 {
            manager::command((*data).hwnd,manager::CHOOSE,BN_CLICKED);
        } else {SendMessageW(focus,BM_CLICK,0,0);}
    } else if matches!((*data).kind,DialogKind::Report(_)|DialogKind::Review(_)|DialogKind::ConfirmMove(_)|DialogKind::Update) {
        if GetDlgCtrlID(focus) != report::BODY as i32 {SendMessageW(focus,BM_CLICK,0,0);}
    } else if (*data).in_subpage || matches!(GetDlgCtrlID(focus) as u32,ID_SET_ABOUT|ID_SET_STORAGE|ID_TOUR_MANAGER|ID_AUTO_TOUR|ID_CONCERT_FOLDERS|ID_NAMING|ID_ORGANIZE|ID_SET_EXTRACT|ID_DELETE_ZIP) {
        if (*data).tab_order.contains(&focus) { SendMessageW(focus, BM_CLICK, 0, 0); }
    } else if focus == cancel {
        SendMessageW(cancel, BM_CLICK, 0, 0);
    } else if focus == browse && !browse.is_null() {
        SendMessageW(browse, BM_CLICK, 0, 0);
    } else if !ok.is_null() {
        SendMessageW(ok, BM_CLICK, 0, 0);
    }
}

/// Toggles a choice; index -2 means the focused list item.
unsafe fn dialog_toggle_choice(data: *mut DialogData, idx: i32) -> bool {
    if let DialogKind::Add(ref mut st) = (*data).kind {
        if st.listbox.is_null() {
            return false;
        }
        let i = if idx == -2 {
            SendMessageW(st.listbox, LB_GETCURSEL, 0, 0) as i32
        } else {
            idx
        };
        if i >= 0 && (i as usize) < st.checked.len() {
            st.checked[i as usize] = !st.checked[i as usize];
            InvalidateRect(st.listbox, std::ptr::null(), 0);
            return true;
        }
    }
    false
}

pub unsafe fn on_choice_click(listbox: HWND, x: i32, y: i32) {
    let dlg_hwnd = GetParent(listbox);
    let data = GetWindowLongPtrW(dlg_hwnd, GWLP_USERDATA) as *mut DialogData;
    if data.is_null() {
        return;
    }
    let mut idx: i32 = -1;
    let r = SendMessageW(listbox, LB_ITEMFROMPOINT, 0, (((y as u16 as usize) << 16) | (x as u16 as usize)) as isize) as i32;
    if (r as u32) >> 16 == 0 {
        idx = r & 0xffff;
    }
    if idx >= 0 {
        dialog_toggle_choice(data, idx);
    }
}

// ------------------------------------------------------------- settings

pub fn settings_dialog(owner: HWND, o: &Options, first: bool) -> Option<Options> {
    unsafe {
        let inst = app().inst;
        let base_w = d(496);
        let base_h = d(558);
        let data = Box::new(DialogData::new(base_w, base_h));
        let dlg = match create_dialog(
            owner,
            if first { "Set up dmlive Checker" } else { "Settings  ·  dmlive Checker" },
            base_w,
            base_h,
            data,
        ) {
            Ok(d) => d,
            Err(e) => {
                error_box(owner, &e);
                return None;
            }
        };
        let hwnd = dlg.hwnd;
        let data = dlg.data;
        (*data).kind = DialogKind::Settings;
        (*data).pattern = Some(o.concert_pattern.clone());
        (*data).tour_root = o.folder.clone();
        (*data).tour_paths = o.tour_folders.clone();
        let mut l: Vec<LayoutItem> = Vec::new();
        let mut tab: Vec<HWND> = Vec::new();
        let label = |text: &str, x: i32, y: i32, w: i32, h: i32, bold: bool, l: &mut Vec<LayoutItem>| -> HWND {
            let h_lbl = ctl::new_label(
                hwnd,
                inst,
                0,
                text,
                bold,
                if bold { Fg::Ink } else { Fg::Muted },
                LabelBg::Surface,
                Align::Left,
                false,
                0,
            );
            ctl::place(h_lbl, x, y, w, h, A_DEFAULT, l);
            h_lbl
        };
        label("Recording folder", 18, 12, 400, 24, true, &mut l);
        let path = ctl::new_edit(hwnd, inst, ID_SET_PATH as usize, 0, None, false);
        ctl::place(path, 20, 40, 348, 28, A_DEFAULT, &mut l);
        let pw = util::wide(&o.folder);
        SetWindowTextW(path, pw.as_ptr());
        tab.push(path);
        let browse = ctl::new_button(hwnd, inst, ID_SET_BROWSE as usize, "Browse…", BtnKind::Normal, false);
        ctl::place(browse, 376, 40, 100, 28, A_DEFAULT, &mut l);
        tab.push(browse);
        label("Keep the ZIP name for extracted folders. Subfolders are included.", 18, 68, 470, 22, false, &mut l);
        let auto=ctl::new_check(hwnd,inst,ID_AUTO_TOUR as usize,"Automatically move release to tour folder",o.auto_tour);
        ctl::place(auto,20,99,286,28,A_DEFAULT,&mut l);
        let manage=ctl::new_button(hwnd,inst,ID_TOUR_MANAGER as usize,"Manage tour folders…",BtnKind::Normal,false);
        ctl::place(manage,308,99,168,28,A_DEFAULT,&mut l);
        let concerts = ctl::new_check(hwnd, inst, ID_CONCERT_FOLDERS as usize,
            "Use concert folders", o.concert_folders);
        ctl::place(concerts, 20, 135, 286, 28, A_DEFAULT, &mut l);
        let names = ctl::new_button(hwnd, inst, ID_NAMING as usize, "Folder naming…", BtnKind::Normal, false);
        ctl::place(names, 308, 135, 168, 28, A_DEFAULT, &mut l);
        tab.extend([auto, manage, concerts, names]);
        label("Organize existing recordings", 18, 171, 286, 28, false, &mut l);
        let review = ctl::new_button(hwnd, inst, ID_ORGANIZE as usize, "Review moves…", BtnKind::Normal, false);
        ctl::place(review, 308, 171, 168, 28, A_DEFAULT, &mut l);
        ctl::set_enabled(review, !first);
        tab.push(review);
        let shift_from=l.len();
        let line1 = proc::create_panel(hwnd, inst, PanelKind::Line, d(456), d(1));
        ctl::place(line1, 20, 102, 456, 1, A_DEFAULT, &mut l);
        label("Automatic checks", 18, 112, 215, 22, true, &mut l);
        label("Check every", 18, 142, 85, 22, false, &mut l);
        let (iv_edit, iv_spin) = ctl::new_spin(hwnd, inst, ID_SET_INTERVAL_EDIT as usize, ID_SET_INTERVAL_SPIN as usize, 15, 1440, o.interval);
        ctl::place_spin(iv_edit, iv_spin, 108, 142, 70, &mut l);
        tab.push(iv_edit);
        label("minutes", 184, 142, 62, 22, false, &mut l);
        let c1 = ctl::new_check(hwnd, inst, ID_SET_STARTUP as usize, "Start in the tray when I sign in to Windows", o.startup);
        ctl::place(c1, 20, 170, 452, 24, A_DEFAULT, &mut l);
        tab.push(c1);
        let c2 = ctl::new_check(hwnd, inst, ID_SET_FRESH as usize, "Notify me about new releases", o.notify_new);
        ctl::place(c2, 20, 197, 452, 24, A_DEFAULT, &mut l);
        tab.push(c2);
        let c3 = ctl::new_check(hwnd, inst, ID_SET_MISSING as usize, "Notify me when a recording is missing", o.notify_missing);
        ctl::place(c3, 20, 224, 452, 24, A_DEFAULT, &mut l);
        tab.push(c3);
        let line2 = proc::create_panel(hwnd, inst, PanelKind::Line, d(456), d(1));
        ctl::place(line2, 20, 258, 456, 1, A_DEFAULT, &mut l);
        label("Downloads", 18, 267, 400, 22, true, &mut l);
        let c4 = ctl::new_check(hwnd, inst, ID_SET_EXTRACT as usize, "Extract downloads", o.extract);
        ctl::place(c4, 20, 291, 184, 24, A_DEFAULT, &mut l);
        let delete = ctl::new_check(hwnd, inst, ID_DELETE_ZIP as usize, "Delete ZIP after extraction", o.extract && o.delete_zip);
        ctl::place(delete, 212, 291, 264, 24, A_DEFAULT, &mut l);
        ctl::set_enabled(delete, o.extract);
        tab.extend([c4, delete]);
        let note = if first { "Setup downloads wiki pages and images for offline reading." }
            else { "ZIPs are deleted only after all extracted files pass verification." };
        label(note, 18, 317, 460, 22, false, &mut l);
        let line3 = proc::create_panel(hwnd, inst, PanelKind::Line, d(456), d(1));
        ctl::place(line3, 20, 348, 456, 1, A_DEFAULT, &mut l);
        label("Theme", 18, 358, 110, 24, true, &mut l);
        let mode = ctl::new_combo(hwnd, inst, ID_SET_THEME as usize, &["System", "Light", "Dark"]);
        ctl::place(mode, 133, 359, 165, 24 + 3 * 19 + 4, A_DEFAULT, &mut l);
        let theme_idx = match o.theme {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        };
        ctl::combo_select(mode, theme_idx);
        tab.push(mode);
        let ok = ctl::new_button(hwnd, inst, ID_SET_OK as usize, if first { "Save && scan" } else { "Save" }, BtnKind::Primary, false);
        ctl::place(ok, 252, 406, 108, 28, A_DEFAULT, &mut l);
        let cancel = ctl::new_button(hwnd, inst, ID_SET_CANCEL as usize, "Cancel", BtnKind::Normal, false);
        ctl::place(cancel, 368, 406, 108, 28, A_DEFAULT, &mut l);
        let about = ctl::new_button(hwnd, inst, ID_SET_ABOUT as usize, "About", BtnKind::Normal, false);
        ctl::place(about, 20, 406, 108, 28, A_DEFAULT, &mut l);
        let storage=ctl::new_button(hwnd,inst,ID_SET_STORAGE as usize,"Storage",BtnKind::Normal,false);
        ctl::place(storage,136,406,108,28,A_DEFAULT,&mut l);
        // Tab through the footer in reading order.
        tab.extend([about, storage, ok, cancel]);
        for item in &mut l[shift_from..] {item.y+=d(112);}
        let start = l.len();
        let mark = proc::create_logo(hwnd, inst);
        ctl::place(mark, 22, 24, 42, 42, A_DEFAULT, &mut l);
        label(PRODUCT_NAME, 78, 20, 396, 24, true, &mut l);
        label(&format!("Version {}   ·   {}", crate::state::VERSION, crate::state::PLATFORM), 78, 43, 396, 23, false, &mut l);
        let rule = proc::create_panel(hwnd, inst, PanelKind::Line, d(456), d(1));
        ctl::place(rule, 20, 89, 456, 1, A_DEFAULT, &mut l);
        label("Your DM Live collection", 20, 106, 456, 24, true, &mut l);
        label("Compare your recordings with the wiki, download missing", 20, 138, 456, 22, false, &mut l);
        label("sources and organize them by tour and concert. The offline", 20, 160, 456, 22, false, &mut l);
        label("reader keeps concert notes and photos available on your PC.", 20, 182, 456, 22, false, &mut l);
        label("Independent project. Page text and images by DM Live contributors.", 20, 217, 456, 22, false, &mut l);
        for (id, text, x) in [(ID_ABOUT_SITE,"DM Live wiki",20),(ID_GITHUB,"GitHub project",252)] {
            let b = ctl::new_button(hwnd,inst,id as usize,text,BtnKind::Normal,false);
            ctl::place(b,x,254,224,28,A_DEFAULT,&mut l);
            tab.push(b);
        }
        let line = proc::create_panel(hwnd,inst,PanelKind::Line,d(456),d(1));
        ctl::place(line,20,311,456,1,A_DEFAULT,&mut l);
        label("Software updates", 20, 329, 456, 24, true, &mut l);
        let automatic = ctl::new_check(hwnd,inst,ID_AUTO_UPDATE as usize,"Automatically check for updates",o.auto_update);
        ctl::place(automatic,20,364,456,24,A_DEFAULT,&mut l);
        label("Checks GitHub on startup and daily. You decide when to install.",20,391,456,22,false,&mut l);
        let update = ctl::new_button(hwnd,inst,ID_UPDATE as usize,"Check for updates",BtnKind::Normal,false);
        ctl::place(update,20,431,224,28,A_DEFAULT,&mut l);
        tab.extend([automatic,update]);
        (*data).about = l[start..].iter().map(|it| it.hwnd).collect();
        for &h in &(*data).about { ShowWindow(h, SW_HIDE); }
        let start=l.len();
        label("Offline reader",20,16,450,24,true,&mut l);
        label("Pages and images are saved automatically for offline reading.",20,43,456,24,false,&mut l);
        for (i,key) in ["Pages with all images","Unique images","Database size","Unused images","Reusable space"].iter().enumerate() {
            let y=84+30*i as i32;
            label(key,20,y,218,23,false,&mut l);
            let value=ctl::new_label(hwnd,inst,530+i,"",true,Fg::Ink,LabelBg::Surface,Align::Right,false,0);
            ctl::place(value,242,y,232,23,A_DEFAULT,&mut l);
        }
        let rule=proc::create_panel(hwnd,inst,PanelKind::Line,d(456),d(1));
        ctl::place(rule,20,244,456,1,A_DEFAULT,&mut l);
        label("Free up disk space",20,257,452,23,true,&mut l);
        label("The reader reuses empty space. Compact the database to",20,285,456,21,false,&mut l);
        label("remove unused images and return that space to Windows.",20,305,456,21,false,&mut l);
        for (id,text,x,w) in [(ID_COMPACT,"Compact database…",20,146),
            (ID_STORAGE_REFRESH,"Refresh",175,146),(ID_STORAGE_FOLDER,"Open app data folder",330,146)] {
            let b=ctl::new_button(hwnd,inst,id as usize,text,BtnKind::Normal,false);
            ctl::place(b,x,343,w,28,A_DEFAULT,&mut l);
            tab.push(b);
        }
        (*data).storage=l[start..].iter().map(|it|it.hwnd).collect();
        for &h in &(*data).storage {ShowWindow(h,SW_HIDE);}
        proc::set_dialog_layout(hwnd, l);
        (*data).tab_order = tab;
        (*data).ok_button = ok;
        (*data).cancel_button = cancel;
        (*data).browse_button = browse;
        (*data).path_edit = path;
        (*data).interval_edit = iv_edit;
        (*data).interval_spin = iv_spin;
        (*data).theme_combo = mode;
        apply_title_theme(hwnd);
        proc::position_dialog(hwnd, owner, base_w, base_h);
        run_modal(&dlg, path, true);
        let result = (*data).result_options.clone();
        // dlg drops here (Destroys if still alive, frees data), before caller reads.
        drop(dlg);
        result
    }
}

unsafe fn storage_request(data:*mut DialogData, compact:bool) {
    use std::sync::atomic::{AtomicU64,Ordering};
    static NEXT:AtomicU64=AtomicU64::new(1);
    let token=NEXT.fetch_add(1,Ordering::Relaxed);
    (*data).storage_token=token;
    let hwnd=(*data).hwnd;
    for id in [ID_COMPACT,ID_STORAGE_REFRESH] {ctl::set_enabled(GetDlgItem(hwnd,id as i32),false);}
    for i in 0..5 {ctl::label_set_text(GetDlgItem(hwnd,530+i),"");}
    ctl::label_set_text(GetDlgItem(hwnd,530),if compact {"Compacting…"} else {"Checking…"});
    let dir=std::path::Path::new(&app().file).with_file_name("wiki");
    let handle=hwnd as isize;
    std::thread::spawn(move || {
        let result=crate::wiki::storage::stats(&dir,compact);
        post_event(UiEvent::StorageStats(handle,token,result));
    });
}

pub unsafe fn storage_result(hwnd:HWND,token:u64,result:Result<crate::wiki::storage::Stats,String>) {
    if CURRENT.with(|c|c.get())!=hwnd {return;}
    let ptr=GetWindowLongPtrW(hwnd,GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() || (*ptr).storage_token!=token {return;}
    ctl::set_enabled(GetDlgItem(hwnd,ID_STORAGE_REFRESH as i32),true);
    match result {
        Ok(s)=>{
            let values=[format!("{} of {}",s.ready,s.pages),s.images.to_string(),
                util::size_text(s.bytes),s.unused.to_string(),util::size_text(s.reusable)];
            for (i,value) in values.iter().enumerate() {
                ctl::label_set_text(GetDlgItem(hwnd,530+i as i32),value);
            }
            ctl::set_enabled(GetDlgItem(hwnd,ID_COMPACT as i32),s.unused>0 || s.reusable>0);
        }
        Err(e)=>{
            ctl::label_set_text(GetDlgItem(hwnd,530),"Unavailable");
            if IsWindowVisible(GetDlgItem(hwnd,530))!=0 {error_box(hwnd,&e);}
        }
    }
}

unsafe fn switch_section(data: *mut DialogData, storage:bool) {
    let dlg = (*data).hwnd;
    let about = GetDlgItem(dlg, ID_SET_ABOUT as i32);
    let show = !(*data).in_subpage;
    (*data).in_subpage = show;
    SendMessageW(dlg, WM_SETREDRAW, 0, 0);
    for it in &(*data).layout {
        if it.hwnd != about {
            let in_about=(*data).about.contains(&it.hwnd);
            let in_storage=(*data).storage.contains(&it.hwnd);
            let visible=if !show {!in_about && !in_storage} else if storage {in_storage} else {in_about};
            ShowWindow(it.hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }
    let text = if show { "Back" } else { "About" };
    ctl::button_label(about, text);
    SetWindowTextW(about, util::wide(text).as_ptr());
    SendMessageW(dlg, WM_SETREDRAW, 1, 0);
    if show && storage {storage_request(data,false);}
    SetFocus(about);
    super::app::invalidate_tree(dlg);
}

pub unsafe fn on_settings_command(dlg: HWND, id: u32, code: u32) {
    if dlg.is_null() {
        return;
    }
    let data = GetWindowLongPtrW(dlg, GWLP_USERDATA) as *mut DialogData;
    if data.is_null() {
        return;
    }
    match id {
        ID_SET_EXTRACT if code == BN_CLICKED => {
            let enabled = check_checked(dlg, ID_SET_EXTRACT);
            let delete = GetDlgItem(dlg, ID_DELETE_ZIP as i32);
            if !enabled { SendMessageW(delete, BM_SETCHECK, 0, 0); }
            ctl::set_enabled(delete, enabled);
            InvalidateRect(delete, std::ptr::null(), 0);
        }
        ID_GITHUB if code == BN_CLICKED => app().open_url(update::REPO),
        ID_UPDATE if code == BN_CLICKED => update::check(true),
        ID_ORGANIZE if code == BN_CLICKED => {
            let mut opts = app().state.settings.clone();
            let folder = util::normalize_full_path(&recording_path((*data).path_edit));
            if !folder.eq_ignore_ascii_case(&opts.folder) {
                error_box(dlg, "Save the new recording folder and let the scan finish first.");
                return;
            }
            opts.auto_tour = check_checked(dlg,ID_AUTO_TOUR);
            opts.concert_folders = check_checked(dlg,ID_CONCERT_FOLDERS);
            opts.concert_pattern = (*data).pattern.clone().unwrap_or_default();
            if (*data).tour_root.eq_ignore_ascii_case(&folder) { opts.tour_folders = (*data).tour_paths.clone(); }
            organize::show(dlg, opts);
        }
        ID_NAMING if code == BN_CLICKED => pattern::edit(data),
        ID_TOUR_MANAGER if code == BN_CLICKED => { manager::edit(data); }
        ID_AUTO_TOUR if code == BN_CLICKED && check_checked(dlg, ID_AUTO_TOUR) => {
            if !manager::has_routes(data) {
                manager::edit(data);
                if !manager::has_routes(data) {
                    SendMessageW(GetDlgItem(dlg,ID_AUTO_TOUR as i32),BM_SETCHECK,0,0);
                }
            }
        }
        ID_SET_ABOUT if code == BN_CLICKED => switch_section(data,false),
        ID_ABOUT_SITE if code == BN_CLICKED => app().open_url("https://dmlive.wiki/"),
        ID_SET_STORAGE if code==BN_CLICKED=>switch_section(data,true),
        ID_STORAGE_REFRESH if code==BN_CLICKED=>storage_request(data,false),
        ID_COMPACT if code==BN_CLICKED=>{
            if confirm(dlg,"Remove unused images and compact the database? Saved pages and recordings will be kept. Windows may need extra disk space during this step.") {
                storage_request(data,true);
            }
        }
        ID_STORAGE_FOLDER if code == BN_CLICKED => {
            let file = std::path::PathBuf::from(&app().file);
            if let Some(dir) = file.parent() { app().open_folder(&dir.to_string_lossy()); }
        }
        ID_SET_BROWSE => {
            let p = (*data).path_edit;
            let cur = recording_path(p);
            if let Some(path) = folder_browse(dlg, &cur,"Choose the root folder for your DM Live collection") {
                let w = util::wide(&path);
                SetWindowTextW(p, w.as_ptr());
            }
        }
        ID_SET_THEME if code == CBN_SELCHANGE || code == CBN_CLOSEUP => {
            let mode = combo_mode((*data).theme_combo);
            if resolve_dark(mode) != is_dark() { app().recolor(mode); }
        }
        ID_SET_OK if code == 0 => {
            try_save_settings(dlg, data);
        }
        ID_SET_CANCEL if code == 0 => {
            close_dialog(dlg);
        }
        _ => {}
    }
}

unsafe fn recording_path(edit: HWND) -> String {
    let mut buf = vec![0u16; GetWindowTextLengthW(edit) as usize + 1];
    GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
    util::from_wide(&buf).trim().trim_matches('"').to_owned()
}

unsafe fn try_save_settings(dlg: HWND, data: *mut DialogData) {
    let mut folder = recording_path((*data).path_edit);
    let root_len = if folder.len() >= 2 && folder.as_bytes()[1] == b':' {
        3
    } else if folder.starts_with("\\\\") {
        folder.len().max(3)
    } else {
        0
    };
    if !util::is_path_rooted(&folder) || root_len < 3 || folder.starts_with("\\\\.\\") || folder.starts_with("//./") {
        error_box(dlg, "Enter a full folder path, such as D:\\Recordings.");
        return;
    }
    folder = util::normalize_full_path(&folder);
    if let Err(e) = std::fs::create_dir_all(&folder) {
        error_box(dlg, &e.to_string());
        return;
    }
    let theme = combo_mode((*data).theme_combo);
    let interval = ctl::numeric_clamp((*data).interval_edit, (*data).interval_spin);
    let startup = check_checked(dlg, ID_SET_STARTUP);
    let fresh = check_checked(dlg, ID_SET_FRESH);
    let missing = check_checked(dlg, ID_SET_MISSING);
    let extract = check_checked(dlg, ID_SET_EXTRACT);
    let auto_tour = check_checked(dlg, ID_AUTO_TOUR);
    let tour_folders = if (*data).tour_root.eq_ignore_ascii_case(&folder) {
        (*data).tour_paths.clone()
    } else {Default::default()};
    if auto_tour && tour_folders.is_empty() {
        error_box(dlg,"Assign at least one tour folder for this collection or turn off automatic moves.");
        return;
    }
    let old = app().state.settings.clone();
    if startup || old.startup {
        if let Err(e) = set_startup(startup) {
            error_box(dlg, &e);
            return;
        }
    }
    let opts = Options {
        theme,
        folder,
        interval,
        connections: old.connections,
        simultaneous: old.simultaneous,
        startup,
        notify_new: fresh,
        notify_missing: missing,
        auto_tour,
        concert_pattern: (*data).pattern.clone().unwrap_or_default(),
        concert_folders: check_checked(dlg, ID_CONCERT_FOLDERS),
        tour_folders,
        extract,
        delete_zip: extract && check_checked(dlg, ID_DELETE_ZIP),
        auto_update: check_checked(dlg, ID_AUTO_UPDATE),
        skipped_version: old.skipped_version,
    };
    (*data).result_options = Some(opts);
    close_dialog(dlg);
}

unsafe fn check_checked(dlg: HWND, id: u32) -> bool {
    let h = GetDlgItem(dlg, id as i32);
    if h.is_null() {
        false
    } else {
        SendMessageW(h, BM_GETCHECK, 0, 0) == BST_CHECKED as isize
    }
}

// ------------------------------------------------------------- add dialog

pub struct AddState {
    pub input: HWND,
    pub help: HWND,
    pub listbox: HWND,
    pub add_btn: HWND,
    pub resolved: Option<Vec<Package>>,
    pub checked: Vec<bool>,
    pub pending: bool,
    pub result_packages: Option<Vec<Package>>,
}

pub fn add_dialog(owner: HWND) -> Option<Vec<Package>> {
    unsafe {
        let inst = app().inst;
        let base_w = d(550);
        let base_h = d(154);
        let data = Box::new(DialogData::new(base_w, base_h));
        let dlg = match create_dialog(owner, "Add a download", base_w, base_h, data) {
            Ok(d) => d,
            Err(e) => {
                error_box(owner, &e);
                return None;
            }
        };
        let hwnd = dlg.hwnd;
        let data = dlg.data;
        let mut l: Vec<LayoutItem> = Vec::new();
        let title_lbl = ctl::new_label(hwnd, inst, 0, "HTTPS ZIP link or DM Live recording page", true, Fg::Ink, LabelBg::Surface, Align::Left, false, 0);
        ctl::place(title_lbl, 16, 11, 510, 23, A_DEFAULT, &mut l);
        let input = ctl::new_edit(hwnd, inst, ID_ADD_INPUT as usize, 0, Some("https://…"), false);
        ctl::place(input, 18, 42, 514, 26, A_DEFAULT, &mut l);
        let help = ctl::new_label(hwnd, inst, 0, "A source page lets you choose which packages to queue.", false, Fg::Muted, LabelBg::Surface, Align::Left, false, 0);
        ctl::place(help, 16, 69, 520, 26, A_DEFAULT, &mut l);
        let lb_class = util::wide("LISTBOX");
        let listbox = CreateWindowExW(
            0,
            lb_class.as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_TABSTOP | WS_VSCROLL | WS_HSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32 | LBS_OWNERDRAWFIXED as u32 | LBS_HASSTRINGS as u32,
            0,
            0,
            10,
            10,
            hwnd,
            ID_ADD_CHOICES as usize as HMENU,
            inst,
            std::ptr::null(),
        );
        apply_era_theme(listbox);
        SendMessageW(listbox, WM_SETFONT, font(false) as usize, 1);
        ctl::place(listbox, 18, 102, 514, 126, A_DEFAULT, &mut l);
        let add_btn = ctl::new_button(hwnd, inst, ID_ADD_OK as usize, "Add to queue", BtnKind::Primary, false);
        ctl::place(add_btn, 284, 107, 120, 28, A_BOTTOMRIGHT, &mut l);
        let cancel_btn = ctl::new_button(hwnd, inst, ID_ADD_CANCEL as usize, "Cancel", BtnKind::Normal, false);
        ctl::place(cancel_btn, 412, 107, 120, 28, A_BOTTOMRIGHT, &mut l);
        proc::set_dialog_layout(hwnd, l);
        SetWindowSubclass(listbox, Some(listbox_sub), 3, 0);
        (*data).tab_order = vec![input, listbox, add_btn, cancel_btn];
        (*data).ok_button = add_btn;
        (*data).cancel_button = cancel_btn;
        (*data).add_input = input;
        (*data).choices = listbox;
        (*data).kind = DialogKind::Add(AddState {
            input,
            help,
            listbox,
            add_btn,
            resolved: None,
            checked: Vec::new(),
            pending: false,
            result_packages: None,
        });
        ShowWindow(listbox, SW_HIDE);
        apply_title_theme(hwnd);
        proc::position_dialog(hwnd, owner, base_w, base_h);
        run_modal(&dlg, input, false);
        let result = if let DialogKind::Add(st) = &(*data).kind { st.result_packages.clone() } else { None };
        drop(dlg);
        result
    }
}

unsafe extern "system" fn listbox_sub(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _uid: usize, _data: usize) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN => {
            let x = (lp & 0xffff) as i16 as i32;
            let y = ((lp >> 16) & 0xffff) as i16 as i32;
            let r = DefSubclassProc(hwnd, msg, wp, lp);
            on_choice_click(hwnd, x, y);
            r
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(listbox_sub), 3);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

pub unsafe fn draw_choice_item(dis: *const DRAWITEMSTRUCT) -> bool {
    let dr = &*dis;
    let listbox = dr.hwndItem;
    let dlg_hwnd = GetParent(listbox);
    let data = GetWindowLongPtrW(dlg_hwnd, GWLP_USERDATA) as *mut DialogData;
    if data.is_null() {
        return false;
    }
    let (checked, text) = match &(*data).kind {
        DialogKind::Tours(manager) => return manager.draw(dr),
        DialogKind::Add(st) => {
            let i = dr.itemID as usize;
            let chk = st.checked.get(i).copied().unwrap_or(false);
            let Some(pkg) = st.resolved.as_ref().and_then(|list| list.get(i)) else {
                return false;
            };
            let s = pkg.name.clone();
            (chk, s)
        }
        _ => return false,
    };
    let p = pal();
    let rc = dr.rcItem;
    let selected = (dr.itemState & ODS_SELECTED) != 0;
    fill_rect(dr.hDC, &rc, if selected { p.select } else { p.paper });
    let sz = d(13);
    let bx = rc.left + d(3);
    let by = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    ctl::check_mark(dr.hDC, bx, by, sz, checked, false);
    let mut tr = rc;
    tr.left = bx + sz + d(5);
    draw_text(dr.hDC, &text, tr, p.ink, false, Align::Left, true);
    true
}

pub unsafe fn on_add_command(dlg: HWND, id: u32, code: u32) {
    if dlg.is_null() {
        return;
    }
    let data = GetWindowLongPtrW(dlg, GWLP_USERDATA) as *mut DialogData;
    if data.is_null() {
        return;
    }
    match id {
        ID_ADD_INPUT if code == 0x0300 => {
            if let DialogKind::Add(st) = &mut (*data).kind {
                if st.resolved.is_some() && !st.pending {
                    st.resolved = None;
                    st.checked.clear();
                    ShowWindow(st.listbox, SW_HIDE);
                    proc::resize_dialog_client(dlg, d(550), d(154));
                    ctl::label_set_text(st.help, "A source page lets you choose which packages to queue.");
                }
            }
        }
        ID_ADD_OK if code == 0 => submit_add(dlg, data),
        ID_ADD_CANCEL if code == 0 => {
            close_dialog(dlg);
        }
        _ => {}
    }
}

unsafe fn submit_add(dlg: HWND, data: *mut DialogData) {
    let st = match &mut (*data).kind {
        DialogKind::Add(st) => st,
        _ => return,
    };
    if st.pending {
        return;
    }
    if let Some(resolved) = st.resolved.clone() {
        let pkgs: Vec<Package> = resolved
            .iter()
            .enumerate()
            .filter(|(i, _)| st.checked.get(*i).copied().unwrap_or(false))
            .map(|(_, p)| p.clone())
            .collect();
        if pkgs.is_empty() {
            ctl::label_set_text(st.help, "Select at least one ZIP.");
            return;
        }
        st.result_packages = Some(pkgs);
        close_dialog(dlg);
        return;
    }
    let mut buf = [0u16; 2048];
    let n = GetWindowTextW(st.input, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    let url = util::from_wide(&buf[..n]).trim().to_string();
    if let Some(zip) = links::from_url(&url, None, None, false) {
        st.result_packages = Some(vec![zip]);
        close_dialog(dlg);
        return;
    }
    let uri = match url::Url::parse(&url) {
        Ok(u) => u,
        Err(_) => {
            ctl::label_set_text(st.help, "Enter a direct HTTPS .zip link or a dmlive.wiki/wiki/ page.");
            return;
        }
    };
    let ok_host = uri.host_str().map(|h| h.eq_ignore_ascii_case("dmlive.wiki")).unwrap_or(false);
    let path_ok = uri.path().starts_with("/wiki/") || uri.path() == "/w/index.php";
    if !links::on_wiki(&uri) || !ok_host || !path_ok {
        ctl::label_set_text(st.help, "Enter a direct HTTPS .zip link or a dmlive.wiki/wiki/ page.");
        return;
    }
    st.pending = true;
    st.resolved = None;
    EnableWindow(st.input, 0);
    EnableWindow(st.add_btn, 0);
    ctl::label_set_text(st.help, "Looking up ZIP links…");
    let dlg_key = dlg as isize;
    std::thread::spawn(move || {
        let res = match net::block_on(net::fetch_wiki_text(&url)) {
            Ok((body, _)) => Ok(links::from_page(&uri, &body)),
            Err(f) => Err(f.message),
        };
        post_event(UiEvent::AddFetched { dlg: dlg_key, result: res });
    });
}

pub fn on_add_fetched(dlg_key: isize, result: Result<Vec<Package>, String>) {
    unsafe {
        let cur = CURRENT.with(|c| c.get());
        if cur.is_null() || cur as isize != dlg_key || IsWindow(cur) == 0 {
            return;
        }
        let data = GetWindowLongPtrW(cur, GWLP_USERDATA) as *mut DialogData;
        if data.is_null() {
            return;
        }
        let st = match &mut (*data).kind {
            DialogKind::Add(st) => st,
            _ => return,
        };
        st.pending = false;
        EnableWindow(st.input, 1);
        EnableWindow(st.add_btn, 1);
        match result {
            Err(msg) => ctl::label_set_text(st.help, &msg),
            Ok(list) => {
                if list.is_empty() {
                    ctl::label_set_text(st.help, "No ZIP links found. Paste a direct package link instead.");
                    return;
                }
                SendMessageW(st.listbox, LB_RESETCONTENT, 0, 0);
                st.checked = vec![list.len() == 1; list.len()];
                for p in &list {
                    let w = util::wide(&p.name);
                    SendMessageW(st.listbox, LB_ADDSTRING, 0, w.as_ptr() as isize);
                }
                st.resolved = Some(list);
                proc::resize_dialog_client(cur, d(550), d(293));
                ShowWindow(st.listbox, SW_SHOW);
                ctl::label_set_text(st.help, "Choose packages to download.");
                InvalidateRect(st.listbox, std::ptr::null(), 0);
            }
        }
    }
}
