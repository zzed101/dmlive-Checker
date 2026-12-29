//! Window classes, window procedures and message dispatch.

use super::base::*;
use super::ctl::{self, Fg};
use super::dialogs::{self, AddState};
use super::*;
use crate::state::Options;
use crate::util;
use std::cell::RefCell;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq)]
pub enum PanelKind {
    Surface,
    Line,
}

pub struct PanelData {
    pub kind: PanelKind,
    pub base_w: i32,
    pub base_h: i32,
    pub layout: RefCell<Vec<LayoutItem>>,
}

pub enum DialogKind {
    None,
    Settings,
    Naming,
    Update,
    ConfirmMove(bool),
    Review(Box<dialogs::organize::Review>),
    Report(String),
    Tours(Box<dialogs::manager::Manager>),
    Add(AddState),
    Reader(Box<dialogs::reader::Reader>),
}

pub struct DialogData {
    pub hwnd: HWND,
    pub(super) modal_owner: Option<dialogs::OwnerState>,
    pub base_w: i32,
    pub base_h: i32,
    pub layout: Vec<LayoutItem>,
    pub kind: DialogKind,
    pub tab_order: Vec<HWND>,
    pub ok_button: HWND,
    pub cancel_button: HWND,
    pub browse_button: HWND,
    pub path_edit: HWND,
    pub interval_edit: HWND,
    pub interval_spin: HWND,
    pub theme_combo: HWND,
    pub about: Vec<HWND>,
    pub in_subpage: bool,
    pub storage: Vec<HWND>,
    pub storage_token: u64,
    pub pattern: Option<String>,
    pub tour_root: String,
    pub tour_paths: crate::state::TourFolders,
    pub add_input: HWND,
    pub choices: HWND,
    pub result_options: Option<Options>,
}

impl DialogData {
    pub fn new(base_w: i32, base_h: i32) -> DialogData {
        DialogData {
            hwnd: std::ptr::null_mut(),
            modal_owner: None,
            base_w,
            base_h,
            layout: Vec::new(),
            kind: DialogKind::None,
            tab_order: Vec::new(),
            ok_button: std::ptr::null_mut(),
            cancel_button: std::ptr::null_mut(),
            browse_button: std::ptr::null_mut(),
            path_edit: std::ptr::null_mut(),
            interval_edit: std::ptr::null_mut(),
            interval_spin: std::ptr::null_mut(),
            theme_combo: std::ptr::null_mut(),
            about: Vec::new(),
            in_subpage: false,
            storage: Vec::new(),
            storage_token: 0,
            pattern: None,
            tour_root: String::new(),
            tour_paths: Default::default(),
            add_input: std::ptr::null_mut(),
            choices: std::ptr::null_mut(),
            result_options: None,
        }
    }
}

pub fn register_classes(inst: HINSTANCE) {
    unsafe {
        let cursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        let reg = |name: &str, p: WNDPROC| {
            let w = util::wide(name);
            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            wc.style = 0;
            wc.lpfnWndProc = p;
            wc.hInstance = inst;
            wc.hCursor = cursor;
            wc.lpszClassName = w.as_ptr();
            RegisterClassExW(&wc);
        };
        reg("DmLiveLabel", Some(ctl::label_proc));
        reg("DmLivePanel", Some(panel_proc));
        reg("DmLiveLogo", Some(logo_proc));
        reg("DmLiveDialog", Some(dialog_proc));
        // Main window class with icons.
        let w = util::wide("DmLiveMain");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(main_proc);
        wc.hInstance = inst;
        wc.hCursor = cursor;
        wc.hIcon = LoadImageW(
            inst,
            1usize as PCWSTR,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            LR_DEFAULTCOLOR,
        );
        wc.hIconSm = LoadImageW(
            inst,
            1usize as PCWSTR,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        wc.lpszClassName = w.as_ptr();
        RegisterClassExW(&wc);
    }
}

pub unsafe fn create_panel(parent: HWND, inst: HINSTANCE, kind: PanelKind, base_w: i32, base_h: i32) -> HWND {
    let data = Box::new(PanelData { kind, base_w, base_h, layout: RefCell::new(Vec::new()) });
    let class = util::wide("DmLivePanel");
    CreateWindowExW(
        0,
        class.as_ptr(),
        std::ptr::null(),
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
        0,
        0,
        10,
        10,
        parent,
        std::ptr::null_mut(),
        inst,
        Box::into_raw(data) as *const core::ffi::c_void,
    )
}

pub unsafe fn create_logo(parent: HWND, inst: HINSTANCE) -> HWND {
    let class = util::wide("DmLiveLogo");
    CreateWindowExW(
        0,
        class.as_ptr(),
        std::ptr::null(),
        WS_CHILD | WS_VISIBLE,
        0,
        0,
        10,
        10,
        parent,
        std::ptr::null_mut(),
        inst,
        std::ptr::null(),
    )
}

pub unsafe fn set_panel_layout(hwnd: HWND, items: Vec<LayoutItem>) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelData;
    if ptr.is_null() {
        return;
    }
    let (bw, bh) = ((*ptr).base_w, (*ptr).base_h);
    *(*ptr).layout.borrow_mut() = items;
    let rc = box_of(hwnd);
    let items = (*ptr).layout.borrow();
    layout_children(&items, bw, bh, rc.right, rc.bottom);
    drop(items);
}

pub unsafe fn set_dialog_layout(hwnd: HWND, items: Vec<LayoutItem>) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() {
        return;
    }
    (*ptr).layout = items;
    let rc = box_of(hwnd);
    layout_children(&(*ptr).layout, (*ptr).base_w, (*ptr).base_h, rc.right, rc.bottom);
}

pub unsafe fn position_dialog(hwnd: HWND, owner: HWND, _cw: i32, _ch: i32) {
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    GetWindowRect(hwnd, &mut rc);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let (x, y) = if IsWindowVisible(owner) != 0 {
        let mut orc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetWindowRect(owner, &mut orc);
        (
            orc.left + ((orc.right - orc.left) - w) / 2,
            orc.top + ((orc.bottom - orc.top) - h) / 2,
        )
    } else {
        let mut wa = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut core::ffi::c_void, 0);
        (
            wa.left + ((wa.right - wa.left) - w) / 2,
            wa.top + ((wa.bottom - wa.top) - h) / 2,
        )
    };
    SetWindowPos(hwnd, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER);
}

pub unsafe fn resize_dialog_client(hwnd: HWND, cw: i32, ch: i32) {
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let mut rc = RECT { left: 0, top: 0, right: cw, bottom: ch };
    AdjustWindowRectEx(&mut rc, style, 0, ex);
    let mut cur = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    GetWindowRect(hwnd, &mut cur);
    SetWindowPos(
        hwnd,
        std::ptr::null_mut(),
        cur.left,
        cur.top,
        rc.right - rc.left,
        rc.bottom - rc.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

// ------------------------------------------------------------- painting

unsafe fn paint_panel(hwnd: HWND) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelData;
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let rc = box_of(hwnd);
    let color = if !ptr.is_null() && (*ptr).kind == PanelKind::Line {
        pal().line
    } else {
        pal().surface
    };
    fill_rect(hdc, &rc, color);
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn logo_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let rc = box_of(hwnd);
            fill_rect(hdc, &rc, pal().surface);
            super::logo::draw_logo(hdc, 0, 0, rc.right - rc.left, rc.bottom - rc.top);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ------------------------------------------------------------- panel proc

pub unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = lp as *const CREATESTRUCTW;
            let data = (*cs).lpCreateParams as *mut PanelData;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, data as _);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_panel(hwnd);
            0
        }
        WM_SIZE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelData;
            if !ptr.is_null() {
                let rc = box_of(hwnd);
                let items = (*ptr).layout.borrow();
                layout_children(&items, (*ptr).base_w, (*ptr).base_h, rc.right, rc.bottom);
                drop(items);
            }
            0
        }
        WM_DRAWITEM => {
            let r = dispatch::draw_item(hwnd, lp);
            if r != 0 { 1 } else { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_MEASUREITEM => {
            if dispatch::measure_item(hwnd, lp) {
                1
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_NOTIFY => dispatch::on_notify(hwnd, lp),
        WM_COMMAND => {
            if lp != 0 && matches!(wp as u32 & 0xffff, ID_FILTER | ID_SET_THEME | ID_TOUR | ID_FORMAT | ID_SOURCE | ID_CODEC | ID_MEDIUM | ID_QUALITY | ID_ZIP_SIZE) {
                InvalidateRect(lp as HWND, std::ptr::null(), 0);
            }
            dispatch::on_command(wp, lp);
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => dispatch::ctl_color(msg, wp as HDC, lp as HWND),
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelData;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ------------------------------------------------------------- dialog proc

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp == dialogs::manager::TIMER => {
            dialogs::manager::poll(hwnd);
            0
        }
        WM_TIMER if wp == dialogs::report::TIMER => {
            dialogs::report::refresh(hwnd);
            0
        }
        dialogs::reader::READY => {
            dialogs::reader::ready(hwnd);
            0
        }
        WM_GETMINMAXINFO if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0 => {
            let limits = &mut *(lp as *mut MINMAXINFO);
            limits.ptMinTrackSize = POINT { x: d(660), y: d(310) };
            0
        }
        WM_NCCREATE => {
            let cs = lp as *const CREATESTRUCTW;
            let data = (*cs).lpCreateParams as *mut DialogData;
            if !data.is_null() {
                (*data).hwnd = hwnd;
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, data as _);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let rc = box_of(hwnd);
            fill_rect(hdc, &rc, pal().surface);
            EndPaint(hwnd, &ps);
            0
        }
        WM_SIZE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
            if !ptr.is_null() {
                let rc = box_of(hwnd);
                layout_children(&(*ptr).layout, (*ptr).base_w, (*ptr).base_h, rc.right, rc.bottom);
                if let DialogKind::Reader(r) = &(*ptr).kind { r.layout(); }
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_TIMER if wp == dialogs::organize::TIMER => {
            dialogs::organize::tick(hwnd);
            0
        }
        WM_DRAWITEM => {
            if wp == dialogs::reader::PHOTO as usize && lp != 0 {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
                if !ptr.is_null() {
                    if let DialogKind::Reader(r) = &(*ptr).kind {
                        r.draw_photo(&*(lp as *const DRAWITEMSTRUCT));
                        return 1;
                    }
                }
            }
            let r = dispatch::draw_item(hwnd, lp);
            if r != 0 { 1 } else { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_MEASUREITEM => {
            if dispatch::measure_item(hwnd, lp) {
                1
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_NOTIFY => dispatch::on_notify(hwnd, lp),
        WM_COMMAND => {
            if lp != 0 && matches!(wp as u32 & 0xffff, ID_FILTER | ID_SET_THEME | ID_TOUR | ID_FORMAT | ID_SOURCE | ID_CODEC | ID_MEDIUM | ID_QUALITY | ID_ZIP_SIZE | dialogs::reader::SECTION) {
                InvalidateRect(lp as HWND, std::ptr::null(), 0);
            }
            let id = (wp & 0xffff) as u32;
            let code = ((wp >> 16) & 0xffff) as u32;
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
            if !ptr.is_null() {
                match (*ptr).kind {
                    DialogKind::Tours(_) => dialogs::manager::command(hwnd, id, code),
                    DialogKind::Report(_) if code == BN_CLICKED => dialogs::report::command(hwnd, id),
                    DialogKind::ConfirmMove(_) if code == BN_CLICKED => {
                        (*ptr).kind=DialogKind::ConfirmMove(id==958);
                        dialogs::close_dialog(hwnd);
                    }
                    DialogKind::Update if code == BN_CLICKED => dialogs::update::choose(ptr,id),
                    DialogKind::Review(_) if code == BN_CLICKED => dialogs::organize::command(ptr,id),
                    DialogKind::Naming => dialogs::pattern::command(ptr, id, code),
                    DialogKind::Settings => dialogs::on_settings_command(hwnd, id, code),
                    DialogKind::Add(_) => dialogs::on_add_command(hwnd, id, code),
                    DialogKind::Reader(ref mut reader) if code == BN_CLICKED ||
                        (id == dialogs::reader::SECTION && code == CBN_SELCHANGE) => reader.command(id),
                    _ => {}
                }
            }
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => dispatch::ctl_color(msg, wp as HDC, lp as HWND),
        WM_CLOSE => {
            dialogs::close_dialog(hwnd);
            0
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ------------------------------------------------------------- main proc

pub unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            if let Some(a) = app_opt() {
                let mmi = &mut *(lp as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = a.min_w;
                mmi.ptMinTrackSize.y = a.min_h;
                return 0;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => {
            let hdc = wp as HDC;
            let rc = box_of(hwnd);
            fill_rect(hdc, &rc, pal().surface);
            1
        }
        WM_SIZE => {
            if wp == SIZE_MINIMIZED as usize {
                // Keep the owner available while a dialog is active.
                if !dialogs::modal_active() { ShowWindow(hwnd, SW_HIDE); }
                return 0;
            }
            if let Some(a) = app_opt() {
                a.layout_main();
            }
            0
        }
        WM_DRAWITEM => {
            let r = dispatch::draw_item(hwnd, lp);
            if r != 0 { 1 } else { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_MEASUREITEM => {
            if dispatch::measure_item(hwnd, lp) {
                1
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_NOTIFY => dispatch::on_notify(hwnd, lp),
        WM_COMMAND => {
            dispatch::on_command(wp, lp);
            0
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => dispatch::ctl_color(msg, wp as HDC, lp as HWND),
        WM_CLOSE => {
            if let Some(a) = app_opt() {
                a.on_close_request()
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_QUERYENDSESSION => {
            if let Some(a) = app_opt() {
                a.on_query_end_session()
            } else {
                1
            }
        }
        WM_ENDSESSION => {
            if let Some(a) = app_opt() {
                a.on_end_session(wp != 0);
            }
            0
        }
        WM_DESTROY => {
            if let Some(a) = app_opt() {
                a.on_destroy();
            }
            0
        }
        WM_QUEUE => {
            if let Some(a) = app_opt() {
                a.drain_events();
            }
            0
        }
        WM_RESTORE => {
            if let Some(a) = app_opt() {
                a.restore();
            }
            0
        }
        WM_THEME_RECHECK => {
            if let Some(a) = app_opt() {
                a.recheck_system_theme();
            }
            0
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            if let Some(a) = app_opt() {
                if !a.quitting {
                    PostMessageW(hwnd, WM_THEME_RECHECK, 0, 0);
                }
            }
            0
        }
        WM_TIMER => {
            if let Some(a) = app_opt() {
                match wp {
                    TIMER_LIVE => a.update_progress(),
                    TIMER_UPDATE => dialogs::update::automatic(hwnd),
                    TIMER_INSTALL => dialogs::update::install(hwnd),
                    TIMER_SCHEDULE => a.scan(true),
                    TIMER_QUIT => a.on_quit_timer(),
                    _ => {}
                }
            }
            0
        }
        WM_TRAY => {
            if let Some(a) = app_opt() {
                match lp as u32 {
                    x if x == WM_LBUTTONUP => a.restore(),
                    x if x == WM_RBUTTONUP => tray::show_menu(),
                    x if x == windows_sys::Win32::UI::Shell::NIN_BALLOONUSERCLICK => tray::balloon_click(),
                    _ => {}
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ------------------------------------------------------------- dispatch

pub mod dispatch {
    use super::*;

    pub unsafe fn draw_item(_parent: HWND, lp: LPARAM) -> LRESULT {
        let dis = lp as *const DRAWITEMSTRUCT;
        let d = &*dis;
        match d.CtlType {
            ODT_BUTTON => {
                let info = match ctl::button_info(d.hwndItem) {
                    Some(i) => i,
                    None => return 0,
                };
                let disabled = (d.itemState & ODS_DISABLED) != 0;
                let pressed = (d.itemState & ODS_SELECTED) != 0;
                ctl::draw_button(d.hDC, &d.rcItem, &info, disabled, pressed);
                if d.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS {
                    let mut focus = d.rcItem;
                    InflateRect(&mut focus, -base::d(3), -base::d(3));
                    DrawFocusRect(d.hDC, &focus);
                }
                1
            }
            ODT_COMBOBOX => {
                let p = pal();
                if d.itemState & ODS_COMBOBOXEDIT != 0 {
                    ctl::paint_combo(d.hwndItem, d.hDC);
                    return 1;
                }
                let selected = (d.itemState & ODS_SELECTED) != 0;
                let rc = d.rcItem;
                let idx = d.itemID as i32;
                if idx < 0 {
                    fill_rect(d.hDC, &rc, p.paper);
                } else {
                    let text = ctl::combo_text(d.hwndItem, idx as usize);
                    ctl::draw_combo_item(d.hDC, &rc, &text, selected);
                }
                1
            }
            ODT_LISTBOX => {
                if dialogs::draw_choice_item(dis) {
                    1
                } else {
                    0
                }
            }
            ODT_MENU => {
                if menu::draw(dis) {
                    1
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    pub unsafe fn measure_item(owner: HWND, lp: LPARAM) -> bool {
        let mis = lp as *mut MEASUREITEMSTRUCT;
        if mis.is_null() {
            return false;
        }
        let m = &mut *mis;
        match m.CtlType {
            ODT_COMBOBOX | ODT_LISTBOX => {
                m.itemHeight = d(19) as u32;
                m.itemWidth = 0;
                true
            }
            ODT_MENU => {
                menu::measure(owner, mis);
                true
            }
            _ => false,
        }
    }

    pub unsafe fn on_command(wp: WPARAM, lp: LPARAM) {
        let id = (wp & 0xffff) as u32;
        let code = ((wp >> 16) & 0xffff) as u32;
        if let Some(a) = app_opt() {
            a.on_command(id, code, lp as HWND);
        }
    }

    pub unsafe fn ctl_color(msg: u32, hdc: HDC, ctl_hwnd: HWND) -> LRESULT {
        let p = pal();
        if msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX
            || (msg == WM_CTLCOLORSTATIC && (ctl::is_edit(ctl_hwnd) || GetDlgCtrlID(ctl_hwnd)==dialogs::report::BODY as i32)) {
            SetTextColor(hdc, p.ink);
            SetBkColor(hdc, p.paper);
            return brush(p.paper) as LRESULT;
        }
        // Static and button (checkbox) controls.
        SetTextColor(hdc, p.ink);
        SetBkColor(hdc, p.surface);
        brush(p.surface) as LRESULT
    }

    unsafe fn list_row_selected(list: HWND, row: i32) -> bool {
        let st = SendMessageW(list, LVM_GETITEMSTATE, row as usize, LVIS_SELECTED as isize) as u32;
        (st & LVIS_SELECTED) != 0
    }

    unsafe fn draw_list_cell(a: &App, list: HWND, hdc: HDC, row: i32, slot: usize, col: usize, selected: bool, row_rc: RECT) {
        let p = pal();
        let mut rc = ctl::list_cell_rect(list, row_rc, slot);
        if rc.left >= row_rc.right || rc.right <= 0 { return; }
        rc.left += d(5);
        rc.right -= d(5);
        if rc.right <= rc.left {
            return;
        }
        if list == a.items {
            let r = match a.cat_rows.get(row as usize) {
                Some(r) => r,
                None => return,
            };
            let (text, fg, bold) = match col {
                0 => {
                    let fg = if selected {
                        p.ink
                    } else if r.unread {
                        p.blue
                    } else if r.found {
                        p.green
                    } else if r.missing {
                        p.amber
                    } else {
                        p.muted
                    };
                    (r.status, fg, r.unread)
                }
                1 => (r.title.as_str(), p.ink, false),
                2 => (r.name.as_str(), p.muted, false),
                _ => (r.text(col), if r.text(col) == metadata::UNKNOWN { p.muted } else { p.ink }, false),
            };
            let align = if matches!(col,9|10) {Align::Right} else {Align::Left};
            draw_text(hdc, text, rc, fg, bold, align, true);
        } else if list == a.jobs {
            let r = match a.job_rows.get(row as usize) {
                Some(r) => r,
                None => return,
            };
            let fg = if selected {
                p.ink
            } else if col == 1 {
                match r.tone {
                    Fg::Green => p.green,
                    Fg::Amber => p.amber,
                    Fg::Blue => p.blue,
                    _ => p.muted,
                }
            } else {
                p.ink
            };
            draw_text(hdc, &r.cols[col], rc, fg, false, Align::Left, true);
        }
    }

    unsafe fn on_custom_draw(list: HWND, lp: LPARAM) -> LRESULT {
        let nm = &*(lp as *const NMCUSTOMDRAW);
        let stage = nm.dwDrawStage;
        if stage == CDDS_PREPAINT {
            ctl::begin_list_paint(list);
            return CDRF_NOTIFYITEMDRAW as LRESULT;
        }
        if stage == CDDS_ITEMPREPAINT {
            let a = app();
            let row = nm.dwItemSpec as i32;
            let selected = list_row_selected(list, row);
            let p = pal();
            let bg = if selected { p.select } else if row % 2 == 0 { p.paper } else { p.alternate };
            let mut rc = ctl::list_item_rect(list, row);
            rc.left = 0;
            rc.right = box_of(list).right;
            fill_rect(nm.hdc, &rc, bg);
            let columns = if list == a.items { &a.record_cols } else { &a.download_cols };
            for (slot, &field) in columns.fields.iter().enumerate() {
                draw_list_cell(a, list, nm.hdc, row, slot, field, selected, rc);
            }
            return CDRF_SKIPDEFAULT as LRESULT;
        }
        CDRF_DODEFAULT as LRESULT
    }

    pub unsafe fn on_notify(_parent: HWND, lp: LPARAM) -> LRESULT {
        if lp == 0 {
            return 0;
        }
        let hdr = &*(lp as *const NMHDR);
        let code = hdr.code;
        let from = hdr.hwndFrom;
        if code == NM_CUSTOMDRAW && matches!(hdr.idFrom as u32,
            ID_CHECK_AUTO | ID_AUTO_UPDATE | ID_DELETE_ZIP | ID_AUTO_TOUR | ID_CONCERT_FOLDERS | ID_SET_STARTUP | ID_SET_FRESH | ID_SET_MISSING | ID_SET_EXTRACT) {
            return ctl::draw_check(&*(lp as *const NMCUSTOMDRAW));
        }
        let a = match app_opt() {
            Some(a) => a,
            None => return 0,
        };
        if from == a.parallel_spin || from == a.lanes_spin {
            if code == UDN_DELTAPOS {
                let nm = &*(lp as *const NMUPDOWN);
                let allow = a.on_spin_delta(from, nm.iPos, nm.iDelta);
                return if allow { 0 } else { 1 };
            }
            return 0;
        }
        if hdr.idFrom as u32==dialogs::organize::LIST {
            return dialogs::organize::notify(from,code,lp);
        }
        if from != a.items && from != a.jobs {
            return 0;
        }
        if code == NM_CUSTOMDRAW {
            return on_custom_draw(from, lp);
        }
        if code == LVN_ENDSCROLL {
            let scroll = &*(lp as *const NMLVSCROLL);
            if scroll.dx != 0 { ctl::redraw_columns(from); }
            return 0;
        }
        if from == a.items && code == LVN_GETDISPINFOW {
            let item = &mut (*(lp as *mut NMLVDISPINFOW)).item;
            if item.mask & LVIF_TEXT != 0 && item.cchTextMax > 0 && !item.pszText.is_null() {
                let text = a.cat_rows.get(item.iItem as usize)
                    .zip(a.record_cols.fields.get(item.iSubItem as usize))
                    .map_or("", |(row,&field)|row.text(field));
                let mut dst = item.pszText;
                for ch in text.encode_utf16().take(item.cchTextMax as usize - 1) {
                    *dst = ch;
                    dst = dst.add(1);
                }
                *dst = 0;
            }
            return 0;
        }
        if from == a.items && code == LVN_ODFINDITEMW {
            let find = &*(lp as *const NMLVFINDITEMW);
            if find.lvfi.flags & LVFI_STRING == 0 || find.lvfi.psz.is_null() {return -1;}
            let n = (0..4096).take_while(|&i|*find.lvfi.psz.add(i) != 0).count();
            let term = String::from_utf16_lossy(std::slice::from_raw_parts(find.lvfi.psz,n)).to_lowercase();
            let start = (find.iStart.max(0) as usize).min(a.cat_rows.len());
            let end = if find.lvfi.flags & LVFI_WRAP != 0 {start} else {0};
            let field = a.record_cols.fields[0];
            return (start..a.cat_rows.len()).chain(0..end)
                .find(|&i|a.cat_rows[i].text(field).to_lowercase().starts_with(&term))
                .map_or(-1, |i|i as isize);
        }
        if code == LVN_ITEMCHANGED || code == LVN_ODSTATECHANGED {
            if !a.rebuilding {
                if from == a.items {
                    a.selected();
                } else if from == a.jobs {
                    a.job_selected();
                }
            }
            return 0;
        }
        if code == LVN_COLUMNCLICK && from == a.items {
            let nm = &*(lp as *const NMLISTVIEW);
            let Some(&field) = a.record_cols.fields.get(nm.iSubItem as usize) else { return 0; };
            let col = field as i32;
            a.ascending = a.order != col || !a.ascending;
            a.order = col;
            a.explicit_sort = true;
            let header = SendMessageW(from, LVM_GETHEADER, 0, 0) as HWND;
            InvalidateRect(header, std::ptr::null(), 0);
            a.fill();
            return 0;
        }
        if code == NM_DBLCLK {
            let nm = &*(lp as *const NMITEMACTIVATE);
            if nm.iItem >= 0 {
                if from == a.items {
                    let any_found = a
                        .selected_cat_packages()
                        .iter()
                        .any(|&i| a.state.packages[i].found.is_some());
                    if any_found {
                        a.show_selected();
                    } else {
                        a.source();
                    }
                } else if from == a.jobs {
                    a.open_job();
                }
            }
            return 0;
        }
        if code == NM_RCLICK {
            let nm = &*(lp as *const NMITEMACTIVATE);
            if nm.iItem >= 0 {
                let mut pt = POINT { x: nm.ptAction.x, y: nm.ptAction.y };
                ClientToScreen(from, &mut pt);
                if from == a.items {
                    // Right-clicking an unselected row must target that row.
                    // Preserve an existing selection for bulk file operations.
                    if !list_row_selected(from, nm.iItem) {
                        ctl::list_select_rows(from, &[nm.iItem as usize]);
                    }
                    a.catalog_context_menu(pt.x, pt.y);
                } else {
                    a.job_context_menu(pt.x, pt.y);
                }
            }
            return 0;
        }
        if code == LVN_GETINFOTIPW {
            let tip = &mut *(lp as *mut NMLVGETINFOTIPW);
            let text = if from == a.items {
                a.recording_tip(tip.iItem as usize)
            } else {
                a.job_rows.get(tip.iItem as usize).map(|r| r.tip.clone())
            };
            if let Some(t) = text {
                if !tip.pszText.is_null() && tip.cchTextMax > 0 {
                    let w: Vec<u16> = t.encode_utf16().take(tip.cchTextMax as usize - 1).collect();
                    std::ptr::copy_nonoverlapping(w.as_ptr(), tip.pszText, w.len());
                    *tip.pszText.add(w.len()) = 0;
                }
            }
            return 0;
        }
        0
    }
}

