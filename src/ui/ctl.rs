//! Control metadata, custom-drawn labels/panels, subclass procedures and
//! creation helpers for native controls.

use super::base::*;
use crate::util;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BtnKind {
    Normal,
    Primary,
    Tab,
}

#[derive(Clone)]
pub struct BtnInfo {
    pub label: String,
    pub kind: BtnKind,
    pub active: bool,
    pub hover: bool,
}

#[derive(Clone)]
pub struct ComboInfo {
    pub items: Vec<String>,
    pub selected: i32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ListKind {
    Catalog,
    Jobs,
    Review,
}

pub struct EditInfo {
    pub cue: Option<String>,
    pub numeric: bool,
    pub min: i32,
    pub max: i32,
    pub spin: HWND,
}

#[derive(Default)]
pub struct Ctl {
    pub buttons: HashMap<isize, BtnInfo>,
    pub combos: HashMap<isize, ComboInfo>,
    pub edits: HashMap<isize, EditInfo>,
    pub lists: HashMap<isize, ListKind>,
    paint_columns: HashMap<isize, Vec<(i32,i32)>>,
    manual_columns: HashSet<isize>,
    fitting: HashSet<isize>,
}

thread_local! {
    pub static CTL: RefCell<Ctl> = RefCell::new(Ctl::default());
}

pub fn key(h: HWND) -> isize {
    h as isize
}

pub fn button_set(hwnd: HWND, label: &str, kind: BtnKind, active: bool) {
    CTL.with(|c| {
        c.borrow_mut().buttons.insert(
            key(hwnd),
            BtnInfo { label: label.to_string(), kind, active, hover: false },
        );
    });
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

pub fn button_label(hwnd: HWND, label: &str) {
    let changed = CTL.with(|c| {
        if let Some(b) = c.borrow_mut().buttons.get_mut(&key(hwnd)) {
            if b.label != label {
                b.label = label.to_string();
                return true;
            }
        }
        false
    });
    unsafe {
        if changed {
            // Keep the Win32 window text in sync for screen readers and UI
            // automation tools.
            let w = util::wide(label);
            SetWindowTextW(hwnd, w.as_ptr());
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
    }
}

pub fn button_active(hwnd: HWND, active: bool) {
    CTL.with(|c| {
        if let Some(b) = c.borrow_mut().buttons.get_mut(&key(hwnd)) {
            b.active = active;
        }
    });
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

pub fn button_info(hwnd: HWND) -> Option<BtnInfo> {
    CTL.with(|c| c.borrow().buttons.get(&key(hwnd)).cloned())
}

pub fn combo_text(hwnd: HWND, index: usize) -> String {
    CTL.with(|c| c.borrow().combos.get(&key(hwnd))
        .and_then(|ci| ci.items.get(index)).cloned().unwrap_or_default())
}

pub fn is_edit(hwnd: HWND) -> bool {
    CTL.with(|c| c.borrow().edits.contains_key(&key(hwnd)))
}

pub unsafe fn place(child: HWND, x: i32, y: i32, w: i32, h: i32, anchor: u32, layout: &mut Vec<LayoutItem>) {
    let mut it = put(std::ptr::null_mut(), child, x, y, w, h);
    it.anchor = anchor;
    layout.push(it);
}

pub fn set_enabled(hwnd: HWND, enabled: bool) {
    unsafe {
        let cur = IsWindowEnabled(hwnd) != 0;
        if cur != enabled {
            EnableWindow(hwnd, enabled as i32);
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
    }
}

// ------------------------------------------------------------- drawing

pub fn draw_button(hdc: HDC, rc: &RECT, info: &BtnInfo, disabled: bool, pressed: bool) {
    let p = pal();
    // Like WinForms, "&&" in a button caption shows a single ampersand.
    let caption = if info.label.contains("&&") {
        info.label.replace("&&", "&")
    } else {
        info.label.clone()
    };
    if info.kind == BtnKind::Tab {
        let base = if info.active { p.paper } else { p.surface };
        let bg = if disabled {
            p.button_face
        } else if pressed {
            p.select
        } else if info.hover {
            p.hover
        } else {
            base
        };
        fill_rect(hdc, rc, bg);
        if info.active {
            let u = RECT {
                left: rc.left + d(6),
                right: rc.right - d(6),
                top: rc.bottom - d(3),
                bottom: rc.bottom,
            };
            fill_rect(hdc, &u, p.blue);
        }
        let fg = if disabled {
            p.disabled_text
        } else if info.active {
            p.blue
        } else {
            p.muted
        };
        draw_text(hdc, &caption, *rc, fg, true, Align::Center, true);
        return;
    }
    let (base, border, text) = match info.kind {
        BtnKind::Primary => (p.primary, p.primary_border, p.white),
        _ => (p.button_face, p.edge, p.ink),
    };
    let bg = if disabled {
        p.button_face
    } else if pressed {
        p.select
    } else if info.hover {
        if info.kind == BtnKind::Primary {
            p.primary_hover
        } else {
            p.hover
        }
    } else {
        base
    };
    fill_rect(hdc, rc, bg);
    let bcol = if disabled { p.edge } else { border };
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    fill_xy(hdc, rc.left, rc.top, w, 1, bcol);
    fill_xy(hdc, rc.left, rc.bottom - 1, w, 1, bcol);
    fill_xy(hdc, rc.left, rc.top, 1, h, bcol);
    fill_xy(hdc, rc.right - 1, rc.top, 1, h, bcol);
    let fg = if disabled {
        p.disabled_text
    } else if info.kind == BtnKind::Primary && !pressed {
        text
    } else {
        p.ink
    };
    draw_text(hdc, &caption, *rc, fg, false, Align::Center, true);
}

pub fn draw_combo_item(hdc: HDC, rc: &RECT, text: &str, selected: bool) {
    let p = pal();
    let bg = if selected { p.select } else { p.paper };
    fill_rect(hdc, rc, bg);
    let mut r = *rc;
    r.left += d(4);
    draw_text(hdc, text, r, p.ink, false, Align::Left, true);
}

pub unsafe fn paint_combo(hwnd: HWND, dc: HDC) {
    let rc = box_of(hwnd);
    let buffer = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, rc.right, rc.bottom);
    if !buffer.is_null() && !bitmap.is_null() {
        let old = SelectObject(buffer, bitmap);
        fields::paint_field(hwnd, buffer, COMBO);
        BitBlt(dc, 0, 0, rc.right, rc.bottom, buffer, 0, 0, SRCCOPY);
        SelectObject(buffer, old);
    } else {
        let saved = SaveDC(dc);
        fields::paint_field(hwnd, dc, COMBO);
        if saved != 0 { RestoreDC(dc, saved); }
    }
    if !bitmap.is_null() { DeleteObject(bitmap); }
    if !buffer.is_null() { DeleteDC(buffer); }
}

mod fields;
pub use fields::{check_mark, draw_check, place_spin, skin_progress, theme_tooltip};
use fields::{field_sub, COMBO, SPIN};

// ------------------------------------------------------------- subclasses

unsafe extern "system" fn button_sub(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _uid: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let mut changed = false;
            CTL.with(|c| {
                if let Some(b) = c.borrow_mut().buttons.get_mut(&key(hwnd)) {
                    if !b.hover {
                        b.hover = true;
                        changed = true;
                    }
                }
            });
            if changed {
                InvalidateRect(hwnd, std::ptr::null(), 0);
                let mut tme: TRACKMOUSEEVENT = std::mem::zeroed();
                tme.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
                tme.dwFlags = TME_LEAVE;
                tme.hwndTrack = hwnd;
                TrackMouseEvent(&mut tme);
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_MOUSELEAVE => {
            CTL.with(|c| {
                if let Some(b) = c.borrow_mut().buttons.get_mut(&key(hwnd)) {
                    b.hover = false;
                }
            });
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_NCDESTROY => {
            CTL.with(|c| { c.borrow_mut().buttons.remove(&key(hwnd)); });
            RemoveWindowSubclass(hwnd, Some(button_sub), 1);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => 1,
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

unsafe fn edit_info(hwnd: HWND) -> Option<(Option<String>, bool, i32, i32, HWND)> {
    CTL.with(|c| {
        c.borrow()
            .edits
            .get(&key(hwnd))
            .map(|e| (e.cue.clone(), e.numeric, e.min, e.max, e.spin))
    })
}

unsafe extern "system" fn edit_sub(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _uid: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_NCPAINT => {
            let dc = GetWindowDC(hwnd);
            if !dc.is_null() {
                let mut rc: RECT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut rc);
                OffsetRect(&mut rc, -rc.left, -rc.top);
                FrameRect(dc, &rc, brush(if GetFocus() == hwnd { pal().blue } else { pal().edge }));
                ReleaseDC(hwnd, dc);
            }
            0
        }
        WM_PAINT => {
            let r = DefSubclassProc(hwnd, msg, wp, lp);
            if let Some((Some(cue), _, _, _, _)) = edit_info(hwnd) {
                let len = GetWindowTextLengthW(hwnd);
                if len == 0 && GetFocus() != hwnd {
                    let rc = box_of(hwnd);
                    let mut r2 = rc;
                    r2.left += d(2);
                    r2.right -= d(2);
                    let hdc = GetDC(hwnd);
                    if !hdc.is_null() {
                        draw_text(hdc, &cue, r2, pal().muted, false, Align::Left, true);
                        ReleaseDC(hwnd, hdc);
                    }
                }
            }
            r
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let r = DefSubclassProc(hwnd, msg, wp, lp);
            RedrawWindow(hwnd, std::ptr::null(), std::ptr::null_mut(), RDW_FRAME | RDW_INVALIDATE);
            r
        }
        WM_KEYDOWN => {
            if let Some((_, true, min, max, spin)) = edit_info(hwnd) {
                if (wp == VK_UP as usize || wp == VK_DOWN as usize) && !spin.is_null() {
                    let mut buf = [0u16; 32];
                    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                    let mut v = util::from_wide(&buf[..n]).trim().parse::<i32>().unwrap_or(min);
                    if wp == VK_UP as usize {
                        v = v.saturating_add(1);
                    } else {
                        v = v.saturating_sub(1);
                    }
                    let v = v.clamp(min, max);
                    SendMessageW(spin, UDM_SETPOS32, 0, v as isize);
                    let w = util::wide(&v.to_string());
                    SetWindowTextW(hwnd, w.as_ptr());
                    SendMessageW(hwnd, EM_SETSEL, 0, -1);
                    return 0;
                }
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_CHAR => {
            if let Some((_, true, _, _, _)) = edit_info(hwnd) {
                let ch = wp as u32;
                if !(ch == 8 || ch == 127 || (ch >= 48 && ch <= 57) || ch < 32) {
                    return 0;
                }
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_NCDESTROY => {
            CTL.with(|c| {
                c.borrow_mut().edits.remove(&key(hwnd));
            });
            RemoveWindowSubclass(hwnd, Some(edit_sub), 1);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn list_sub(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _uid: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_HSCROLL | WM_MOUSEHWHEEL | LVM_SCROLL => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            // The native list blits old pixels before moving the header. Replace
            // the entire viewport once the header has reached the new origin.
            if msg != LVM_SCROLL || wp != 0 {
                redraw_columns(hwnd);
            }
            result
        }
        WM_PAINT => {
            // A partial horizontal update can splice glyphs from two offsets
            // into one row. Expand it before the native double buffer is made.
            let mut dirty = RECT::default();
            if GetUpdateRect(hwnd, &mut dirty, 0) != 0 {
                let client = box_of(hwnd);
                if dirty.left != 0 || dirty.right != client.right {
                    dirty.left = 0;
                    dirty.right = client.right;
                    InvalidateRect(hwnd, &dirty, 0);
                }
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_NOTIFY if lp != 0 => {
            let hdr = &*(lp as *const NMHDR);
            if hdr.hwndFrom == SendMessageW(hwnd, LVM_GETHEADER, 0, 0) as HWND {
                match hdr.code {
                    NM_CUSTOMDRAW => return header_draw(&*(lp as *const NMCUSTOMDRAW)),
                    HDN_ITEMCHANGEDW | HDN_ITEMCHANGEDA => {
                        let change = &*(lp as *const NMHEADERW);
                        if !change.pitem.is_null() && (*change.pitem).mask & HDI_WIDTH != 0 {
                            // A manual width change can cause WM_SIZE when the
                            // horizontal scrollbar appears. Preserve it before
                            // letting the list process that notification.
                            CTL.with(|c| {
                                let mut c = c.borrow_mut();
                                if !c.fitting.contains(&key(hwnd)) {
                                    c.manual_columns.insert(key(hwnd));
                                }
                            });
                            PostMessageW(hwnd, WM_APP + 6, 0, 0);
                        }
                    }
                    HDN_ENDDRAG | HDN_ENDTRACKW | HDN_ENDTRACKA => {
                        PostMessageW(hwnd, WM_APP + 6, 0, 0);
                    }
                    _ => {}
                }
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_SIZE => {
            let r = DefSubclassProc(hwnd, msg, wp, lp);
            // Defer until comctl32 has committed the vertical scrollbar.
            // Changing widths inside WM_SIZE leaves a stale horizontal range.
            PostMessageW(hwnd, WM_APP + 5, 0, 0);
            r
        }
        m if m == WM_APP + 6 => {
            // ScrollWindow can copy stale owner-drawn cells while the header
            // commits a new width or order. Redraw after it settles.
            redraw_columns(hwnd);
            0
        }
        m if m == WM_APP + 5 => {
            let kind = CTL.with(|c| c.borrow().lists.get(&key(hwnd)).copied());
            if kind==Some(ListKind::Review) {
                let w=box_of(hwnd).right.max(d(820));
                list_set_columns(hwnd,&[d(86),w*32/100,w*24/100,w-w*32/100-w*24/100-d(86)]);
            } else {super::app::on_list_resized(kind);}
            0
        }
        WM_KEYDOWN => {
            let kind = CTL.with(|c| c.borrow().lists.get(&key(hwnd)).copied());
            let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
            if wp == VK_RETURN as usize {
                match kind {
                    Some(ListKind::Catalog) => {
                        super::app::catalog_enter();
                        return 0;
                    }
                    _ => {}
                }
            }
            if wp == VK_DELETE as usize {
                if kind == Some(ListKind::Jobs) {
                    super::app::remove_jobs();
                    return 0;
                }
            }
            if ctrl && wp == VK_A as usize {
                if kind==Some(ListKind::Review) {
                    list_select_all(hwnd);
                } else {
                    super::app::select_all_list(kind);
                }
                return 0;
            }
            if ctrl && wp == VK_C as usize && kind == Some(ListKind::Catalog) {
                super::app::copy_selected_links();
                return 0;
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_GETDLGCODE => (DefSubclassProc(hwnd, msg, wp, lp) as u32 | DLGC_WANTARROWS | DLGC_WANTCHARS) as isize,
        WM_NCDESTROY => {
            CTL.with(|c| {
                let mut c = c.borrow_mut();
                c.lists.remove(&key(hwnd));
                c.paint_columns.remove(&key(hwnd));
                c.manual_columns.remove(&key(hwnd));
                c.fitting.remove(&key(hwnd));
            });
            RemoveWindowSubclass(hwnd, Some(list_sub), 2);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

// ------------------------------------------------------------- label

#[derive(Clone, Copy, PartialEq)]
pub enum Fg {
    Muted,
    Ink,
    Blue,
    Amber,
    Green,
    White,
}

#[derive(Clone, Copy, PartialEq)]
pub enum LabelBg {
    Surface,
    Paper,
}

pub struct LabelData {
    pub text: String,
    pub bold: bool,
    pub fg: Fg,
    pub bg: LabelBg,
    pub align: Align,
    pub hand: bool,
    pub ellipsis: bool,
    pub command: u32,
}

pub fn fg_color(fg: Fg) -> COLORREF {
    let p = pal();
    match fg {
        Fg::Muted => p.muted,
        Fg::Ink => p.ink,
        Fg::Blue => p.blue,
        Fg::Amber => p.amber,
        Fg::Green => p.green,
        Fg::White => p.white,
    }
}

pub fn label_bg_color(bg: LabelBg) -> COLORREF {
    match bg {
        LabelBg::Surface => pal().surface,
        LabelBg::Paper => pal().paper,
    }
}

pub unsafe extern "system" fn label_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LabelData;
    match msg {
        WM_NCCREATE => {
            let cs = lp as *const CREATESTRUCTW;
            let data = (*cs).lpCreateParams as *mut LabelData;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, data as _);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            if ptr.is_null() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let data = &*ptr;
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let rc = box_of(hwnd);
            fill_rect(hdc, &rc, label_bg_color(data.bg));
            draw_text(
                hdc,
                &data.text,
                rc,
                fg_color(data.fg),
                data.bold,
                data.align,
                data.ellipsis,
            );
            EndPaint(hwnd, &ps);
            0
        }
        WM_SETCURSOR => {
            if !ptr.is_null() && (*ptr).hand && ((lp as u32) & 0xffff) == HTCLIENT {
                let cur = LoadCursorW(std::ptr::null_mut(), IDC_HAND);
                SetCursor(cur);
                return 1;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() && (*ptr).hand {
                SetCapture(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONUP => {
            if !ptr.is_null() && (*ptr).hand {
                ReleaseCapture();
                let x = (lp & 0xffff) as i16 as i32;
                let y = ((lp >> 16) & 0xffff) as i16 as i32;
                let rc = box_of(hwnd);
                if x >= 0 && y >= 0 && x < rc.right && y < rc.bottom {
                    let cmd = (*ptr).command;
                    if cmd != 0 {
                        let parent = GetParent(hwnd);
                        PostMessageW(parent, WM_COMMAND, cmd as usize, hwnd as LPARAM);
                    }
                }
                return 0;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCDESTROY => {
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub unsafe fn new_label(
    parent: HWND,
    inst: HINSTANCE,
    id: usize,
    text: &str,
    bold: bool,
    fg: Fg,
    bg: LabelBg,
    align: Align,
    hand: bool,
    command: u32,
) -> HWND {
    let data = Box::new(LabelData {
        text: text.to_string(),
        bold,
        fg,
        bg,
        align,
        hand,
        ellipsis: true,
        command,
    });
    let class = util::wide("DmLiveLabel");
    let name = util::wide(text);
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        name.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        inst,
        Box::into_raw(data) as *const core::ffi::c_void,
    );
    SendMessageW(h, WM_SETFONT, font(bold) as usize, 1);
    h
}

pub unsafe fn label_set_text(hwnd: HWND, text: &str) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LabelData;
    if ptr.is_null() {
        return;
    }
    let same = (*ptr).text == text;
    if !same {
        (*ptr).text = text.to_string();
        // Keep the Win32 window text in sync so screen readers and UI
        // automation tools can read the label.
        let w = util::wide(text);
        SetWindowTextW(hwnd, w.as_ptr());
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

pub unsafe fn label_set_fg(hwnd: HWND, fg: Fg) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LabelData;
    if ptr.is_null() {
        return;
    }
    if (*ptr).fg != fg {
        (*ptr).fg = fg;
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

pub unsafe fn label_show(hwnd: HWND, show: bool) {
    // A hidden parent makes IsWindowVisible false even when the child still
    // has WS_VISIBLE. Test the child's own flag while preparing a hidden page.
    if show {
        SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    } else if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
        ShowWindow(hwnd, SW_HIDE);
    }
}

// ------------------------------------------------------------- creation helpers

pub unsafe fn new_button(
    parent: HWND,
    inst: HINSTANCE,
    id: usize,
    label: &str,
    kind: BtnKind,
    active: bool,
) -> HWND {
    let class = util::wide("BUTTON");
    let text = util::wide(label);
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        text.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        inst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, font(false) as usize, 1);
    button_set(h, label, kind, active);
    SetWindowSubclass(h, Some(button_sub), 1, 0);
    h
}

pub unsafe fn new_edit(
    parent: HWND,
    inst: HINSTANCE,
    id: usize,
    style_extra: u32,
    cue: Option<&str>,
    numeric: bool,
) -> HWND {
    let class = util::wide("EDIT");
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        std::ptr::null(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32 | style_extra,
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        inst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, font(false) as usize, 1);
    CTL.with(|c| {
        c.borrow_mut().edits.insert(
            key(h),
            EditInfo { cue: cue.map(|s| s.to_string()), numeric, min: 0, max: 0, spin: std::ptr::null_mut() },
        );
    });
    SetWindowSubclass(h, Some(edit_sub), 1, 0);
    apply_era_theme(h);
    h
}

pub unsafe fn new_combo(parent: HWND, inst: HINSTANCE, id: usize, items: &[&str]) -> HWND {
    let class = util::wide("COMBOBOX");
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        std::ptr::null(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32 | CBS_OWNERDRAWFIXED as u32 | CBS_HASSTRINGS as u32,
        0,
        0,
        10,
        d(19) * items.len() as i32 + d(8),
        parent,
        id as usize as HMENU,
        inst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, font(false) as usize, 1);
    for it in items {
        let w = util::wide(it);
        SendMessageW(h, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    SendMessageW(h, CB_SETCURSEL, 0, 0);
    CTL.with(|c| {
        c.borrow_mut().combos.insert(
            key(h),
            ComboInfo { items: items.iter().map(|s| s.to_string()).collect(), selected: 0 },
        );
    });
    apply_era_theme(h);
    SetWindowSubclass(h, Some(field_sub), COMBO, 0);
    h
}

pub unsafe fn reset_combo(h: HWND, values: &[&str], current: usize) {
    SendMessageW(h, CB_RESETCONTENT, 0, 0);
    CTL.with(|c| {
        if let Some(ci) = c.borrow_mut().combos.get_mut(&key(h)) {
            ci.items = values.iter().map(|s| s.to_string()).collect();
        }
    });
    let dc = GetDC(h);
    let mut width = 0;
    for s in values {
        width = width.max(text_width(dc, s, false));
        let w = util::wide(s);
        SendMessageW(h, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    ReleaseDC(h, dc);
    SendMessageW(h, CB_SETDROPPEDWIDTH, (width + d(32)) as usize, 0);
    combo_select(h, current as i32);
}

pub unsafe fn combo_select(h: HWND, index: i32) {
    SendMessageW(h, CB_SETCURSEL, index as usize, 0);
    CTL.with(|c| {
        if let Some(ci) = c.borrow_mut().combos.get_mut(&key(h)) {
            ci.selected = index;
        }
    });
    InvalidateRect(h, std::ptr::null(), 0);
}

pub unsafe fn new_check(parent: HWND, inst: HINSTANCE, id: usize, label: &str, checked: bool) -> HWND {
    let class = util::wide("BUTTON");
    let text = util::wide(label);
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        text.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        inst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, font(false) as usize, 1);
    SendMessageW(h, BM_SETCHECK, if checked { BST_CHECKED as usize } else { 0 }, 0);
    h
}

pub unsafe fn check_get(h: HWND) -> bool {
    SendMessageW(h, BM_GETCHECK, 0, 0) == BST_CHECKED as isize
}

pub unsafe fn new_spin(
    parent: HWND,
    inst: HINSTANCE,
    edit_id: usize,
    spin_id: usize,
    min: i32,
    max: i32,
    value: i32,
) -> (HWND, HWND) {
    let edit = new_edit(parent, inst, edit_id, ES_CENTER as u32, None, true);
    let up = util::wide("msctls_updown32");
    let v = value.clamp(min, max);
    let spin = CreateWindowExW(
        0,
        up.as_ptr(),
        std::ptr::null(),
        WS_CHILD | WS_VISIBLE | UDS_SETBUDDYINT as u32 | UDS_HOTTRACK as u32 | UDS_NOTHOUSANDS as u32,
        0,
        0,
        10,
        10,
        parent,
        spin_id as usize as HMENU,
        inst,
        std::ptr::null(),
    );
    SetWindowSubclass(spin, Some(field_sub), SPIN, 0);
    SendMessageW(spin, UDM_SETBUDDY, edit as usize, 0);
    SendMessageW(spin, UDM_SETRANGE32, min as usize, max as isize);
    SendMessageW(spin, UDM_SETPOS32, 0, v as isize);
    CTL.with(|c| {
        if let Some(e) = c.borrow_mut().edits.get_mut(&key(edit)) {
            e.numeric = true;
            e.min = min;
            e.max = max;
            e.spin = spin;
        }
    });
    (edit, spin)
}

/// Reconciles a numeric edit's text with its spin range (called on kill focus).
pub unsafe fn numeric_clamp(edit: HWND, spin: HWND) -> i32 {
    let mut buf = [0u16; 32];
    let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    let text = util::from_wide(&buf[..n]);
    let (min, max) = CTL.with(|c| {
        c.borrow()
            .edits
            .get(&key(edit))
            .map(|e| (e.min, e.max))
            .unwrap_or((0, i32::MAX))
    });
    let v = text.trim().parse::<i32>().unwrap_or(min).clamp(min, max);
    let pos = SendMessageW(spin, UDM_GETPOS32, 0, 0) as i32;
    if pos != v || text.trim() != v.to_string() {
        SendMessageW(spin, UDM_SETPOS32, 0, v as isize);
        let w = util::wide(&v.to_string());
        SetWindowTextW(edit, w.as_ptr());
    }
    v
}

pub fn is_manual(h: HWND) -> bool {
    CTL.with(|c| c.borrow().manual_columns.contains(&key(h)))
}

pub fn set_manual(h: HWND, manual: bool) {
    CTL.with(|c| {
        let mut state = c.borrow_mut();
        if manual { state.manual_columns.insert(key(h)); }
        else { state.manual_columns.remove(&key(h)); }
    });
}

pub unsafe fn replace_columns(h: HWND, columns: &[(&str, i32)]) {
    let hdr = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
    for i in (0..SendMessageW(hdr, HDM_GETITEMCOUNT, 0, 0)).rev() {
        SendMessageW(h, LVM_DELETECOLUMN, i as usize, 0);
    }
    insert_columns(h, columns);
    PostMessageW(h, WM_APP + 6, 0, 0);
}

unsafe fn insert_columns(h: HWND, columns: &[(&str, i32)]) {
    let mut lv: LVCOLUMNW = std::mem::zeroed();
    lv.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM | LVCF_MINWIDTH;
    lv.cxMin = d(36);
    for (i, (name, width)) in columns.iter().enumerate() {
        let w = util::wide(name);
        lv.pszText = w.as_ptr() as *mut u16;
        lv.cchTextMax = w.len() as i32;
        lv.cx = d(*width);
        lv.iSubItem = i as i32;
        SendMessageW(h, LVM_INSERTCOLUMNW, i, &lv as *const LVCOLUMNW as isize);
    }
}

unsafe extern "system" fn header_sub(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize) -> LRESULT {
    if msg == WM_RBUTTONUP {
        let mut pt = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
        ClientToScreen(h, &mut pt);
        if let Some(a) = super::app_opt() { a.column_menu(GetParent(h), pt); }
        return 0;
    }
    if msg == WM_NCDESTROY { RemoveWindowSubclass(h, Some(header_sub), id); }
    DefSubclassProc(h, msg, wp, lp)
}

pub unsafe fn new_fastlist(
    parent: HWND,
    inst: HINSTANCE,
    id: usize,
    kind: ListKind,
    columns: &[(&str, i32)],
) -> HWND {
    let class = util::wide("SysListView32");
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        std::ptr::null(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | LVS_REPORT as u32 | LVS_SHOWSELALWAYS as u32
            | if kind == ListKind::Catalog { LVS_OWNERDATA as u32 } else { 0 },
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        inst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, font(false) as usize, 1);
    SendMessageW(h, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_INFOTIP | LVS_EX_HEADERDRAGDROP) as isize);
    insert_columns(h, columns);
    // A 1-pixel-wide image list sets the row height, like the reference.
    let il = ImageList_Create(1, d(21), ILC_COLOR32, 1, 1);
    SendMessageW(h, LVM_SETIMAGELIST, LVSIL_SMALL as usize, il);
    let hdr = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
    if !hdr.is_null() {
        SendMessageW(hdr, WM_SETFONT, font(true) as usize, 1);
        if kind!=ListKind::Review {SetWindowSubclass(hdr, Some(header_sub), 3, 0);}
        SetWindowLongW(hdr, GWL_STYLE, GetWindowLongW(hdr, GWL_STYLE) | HDS_FULLDRAG as i32);
    }
    CTL.with(|c| {
        c.borrow_mut().lists.insert(key(h), kind);
    });
    SetWindowSubclass(h, Some(list_sub), 2, 0);
    apply_era_theme(h);
    apply_list_colors(h);
    h
}

pub unsafe fn apply_list_colors(h: HWND) {
    let p = pal();
    SendMessageW(h, LVM_SETBKCOLOR, 0, p.paper as isize);
    SendMessageW(h, LVM_SETTEXTCOLOR, 0, p.ink as isize);
    SendMessageW(h, LVM_SETTEXTBKCOLOR, 0, p.paper as isize);
}

pub unsafe fn list_clear(h: HWND) {
    SendMessageW(h, LVM_DELETEALLITEMS, 0, 0);
}

pub unsafe fn list_set_columns(h: HWND, widths: &[i32]) {
    let fit = CTL.with(|c| {
        let mut c = c.borrow_mut();
        !c.manual_columns.contains(&key(h)) && c.fitting.insert(key(h))
    });
    if !fit { return; }
    let mut changed = false;
    for (i, &width) in widths.iter().enumerate() {
        let width = width.max(1);
        if SendMessageW(h, LVM_GETCOLUMNWIDTH, i, 0) as i32 != width {
            SendMessageW(h, LVM_SETCOLUMNWIDTH, i, width as isize);
            changed = true;
        }
    }
    CTL.with(|c| { c.borrow_mut().fitting.remove(&key(h)); });
    if !changed { return; }
    let hdr = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
    if !hdr.is_null() {
        InvalidateRect(hdr, std::ptr::null(), 0);
    }
}

pub unsafe fn list_add_row(h: HWND, texts: &[&str]) -> i32 {
    let first = util::wide(texts.first().copied().unwrap_or(""));
    let mut lv: LVITEMW = std::mem::zeroed();
    lv.mask = LVIF_TEXT;
    lv.iItem = 0x7fff_ffff;
    lv.pszText = first.as_ptr() as *mut u16;
    lv.cchTextMax = first.len() as i32;
    let idx = SendMessageW(h, LVM_INSERTITEMW, 0, &lv as *const LVITEMW as isize) as i32;
    for (i, text) in texts.iter().enumerate().skip(1) {
        let w = util::wide(text);
        let mut sub: LVITEMW = std::mem::zeroed();
        sub.iSubItem = i as i32;
        sub.pszText = w.as_ptr() as *mut u16;
        SendMessageW(h, LVM_SETITEMTEXTW, idx as usize, &sub as *const LVITEMW as isize);
    }
    idx
}

pub unsafe fn list_set_sub(h: HWND, row: i32, col: i32, text: &str) {
    let w = util::wide(text);
    let mut sub: LVITEMW = std::mem::zeroed();
    sub.iSubItem = col;
    sub.pszText = w.as_ptr() as *mut u16;
    SendMessageW(h, LVM_SETITEMTEXTW, row as usize, &sub as *const LVITEMW as isize);
}

pub unsafe fn list_selected(h: HWND) -> Vec<usize> {
    let mut out = Vec::new();
    let mut idx = SendMessageW(h, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize) as i32;
    while idx >= 0 {
        out.push(idx as usize);
        idx = SendMessageW(h, LVM_GETNEXTITEM, idx as usize, LVNI_SELECTED as isize) as i32;
    }
    out
}

pub unsafe fn list_select_all(h: HWND) {
    let mut lv: LVITEMW = std::mem::zeroed();
    lv.state = LVIS_SELECTED | LVIS_FOCUSED;
    lv.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
    SendMessageW(h, LVM_SETITEMSTATE, usize::MAX, &lv as *const LVITEMW as isize);
}

pub unsafe fn list_select_only(h: HWND, row: i32) {
    let mut clr: LVITEMW = std::mem::zeroed();
    clr.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
    SendMessageW(h, LVM_SETITEMSTATE, usize::MAX, &clr as *const LVITEMW as isize);
    let mut lv: LVITEMW = std::mem::zeroed();
    lv.state = LVIS_SELECTED | LVIS_FOCUSED;
    lv.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
    SendMessageW(h, LVM_SETITEMSTATE, row as usize, &lv as *const LVITEMW as isize);
}

pub unsafe fn list_select_rows(h: HWND, rows: &[usize]) {
    let mut clr: LVITEMW = std::mem::zeroed();
    clr.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
    SendMessageW(h, LVM_SETITEMSTATE, usize::MAX, &clr as *const LVITEMW as isize);
    for &r in rows {
        let mut st: LVITEMW = std::mem::zeroed();
        st.state = LVIS_SELECTED;
        st.stateMask = LVIS_SELECTED;
        SendMessageW(h, LVM_SETITEMSTATE, r, &st as *const LVITEMW as isize);
    }
}

pub unsafe fn list_top_index(h: HWND) -> i32 {
    SendMessageW(h, LVM_GETTOPINDEX, 0, 0) as i32
}

pub unsafe fn list_ensure_visible(h: HWND, row: i32) {
    SendMessageW(h, LVM_ENSUREVISIBLE, row as usize, 0);
}

pub unsafe fn list_set_focus_row(h: HWND, row: i32) {
    let mut lv: LVITEMW = std::mem::zeroed();
    lv.state = LVIS_FOCUSED;
    lv.stateMask = LVIS_FOCUSED;
    SendMessageW(h, LVM_SETITEMSTATE, row as usize, &lv as *const LVITEMW as isize);
    SendMessageW(h, LVM_ENSUREVISIBLE, row as usize, 0);
}

pub unsafe fn list_item_rect(h: HWND, row: i32) -> RECT {
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    SendMessageW(h, LVM_GETITEMRECT, row as usize, &mut rc as *mut RECT as isize);
    rc
}

pub unsafe fn redraw_columns(list: HWND) {
    RedrawWindow(list, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
}

// Snapshot native geometry once per paint, including drag order and scroll.
// Every row in this frame uses the same horizontal origin and boundaries.
pub unsafe fn begin_list_paint(h: HWND) {
    let hdr = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
    if hdr.is_null() { return; }
    let count = SendMessageW(hdr, HDM_GETITEMCOUNT, 0, 0).max(0) as usize;
    let mut origin = POINT::default();
    MapWindowPoints(hdr, h, &mut origin, 1);
    let mut bounds = Vec::with_capacity(count);
    for slot in 0..count {
        let mut cell = RECT::default();
        SendMessageW(hdr, HDM_GETITEMRECT, slot, &mut cell as *mut RECT as LPARAM);
        bounds.push((origin.x + cell.left, origin.x + cell.right));
    }
    CTL.with(|c| c.borrow_mut().paint_columns.insert(key(h), bounds));
}

pub fn list_cell_rect(h: HWND, row: RECT, slot: usize) -> RECT {
    let (left,right) = CTL.with(|c| c.borrow().paint_columns.get(&key(h))
        .and_then(|bounds| bounds.get(slot)).copied().unwrap_or_default());
    RECT {left, right, top:row.top, bottom:row.bottom}
}

// Let the native header own capture, insertion markers and drag images.
unsafe fn header_draw(nm: &NMCUSTOMDRAW) -> LRESULT {
    let p = pal();
    if nm.dwDrawStage == CDDS_PREPAINT {
        fill_rect(nm.hdc, &nm.rc, p.header);
        return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT;
    }
    if nm.dwDrawStage == CDDS_POSTPAINT {
        // Windows paints the space beyond the last divider in system white.
        let header = nm.hdr.hwndFrom;
        let mut tail = box_of(header);
        let count = SendMessageW(header, HDM_GETITEMCOUNT, 0, 0);
        if count > 0 {
            let last = SendMessageW(header, HDM_ORDERTOINDEX, count as usize - 1, 0);
            let mut cell = RECT::default();
            if last >= 0 && SendMessageW(header, HDM_GETITEMRECT, last as usize,
                    &mut cell as *mut _ as LPARAM) != 0 && cell.right < tail.right {
                tail.left = cell.right;
                fill_rect(nm.hdc, &tail, p.header);
                fill_xy(nm.hdc, tail.left, tail.bottom - 1, tail.right - tail.left, 1, p.line);
            }
        }
        return CDRF_DODEFAULT as LRESULT;
    }
    if nm.dwDrawStage != CDDS_ITEMPREPAINT { return CDRF_DODEFAULT as LRESULT; }
    let mut buf = [0u16; 128];
    let mut item: HDITEMW = std::mem::zeroed();
    item.mask = HDI_TEXT;
    item.pszText = buf.as_mut_ptr();
    item.cchTextMax = buf.len() as i32;
    if SendMessageW(nm.hdr.hwndFrom, HDM_GETITEMW, nm.dwItemSpec, &mut item as *mut _ as isize) == 0 {
        return CDRF_DODEFAULT as LRESULT;
    }
    let rc = nm.rc;
    let bg = if nm.uItemState & CDIS_SELECTED != 0 { p.select }
        else if nm.uItemState & CDIS_HOT != 0 { p.hover } else { p.header };
    fill_rect(nm.hdc, &rc, bg);
    let mut tr = rc;
    tr.left += d(5);
    tr.right -= d(5);
    if let Some(a) = super::app_opt() {
        if a.explicit_sort && GetParent(nm.hdr.hwndFrom) == a.items &&
            a.record_cols.fields.get(nm.dwItemSpec).copied() == Some(a.order as usize) {
            let arrow = if a.ascending { "▲" } else { "▼" };
            let mut glyph = tr;
            glyph.left = glyph.right - d(13);
            draw_text(nm.hdc, arrow, glyph, p.blue, false, Align::Center, false);
            tr.right -= d(15);
        }
    }
    if tr.right > tr.left {
        let len = buf.iter().position(|&x| x == 0).unwrap_or(buf.len());
        draw_text(nm.hdc, &util::from_wide(&buf[..len]), tr, p.ink, true, Align::Left, true);
    }
    fill_xy(nm.hdc, rc.right - 1, rc.top, 1, rc.bottom - rc.top, p.line);
    fill_xy(nm.hdc, rc.left, rc.bottom - 1, rc.right - rc.left, 1, p.line);
    CDRF_SKIPDEFAULT as LRESULT
}
