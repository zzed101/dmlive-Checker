//! Palette, DPI scaling, fonts, brushes and GDI drawing helpers for the
//! native Win32 user interface.

use crate::state::Appearance;
use crate::util;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::Win32::Graphics::Dwm::*;

pub const fn rgb(hex: u32) -> COLORREF {
    ((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub paper: COLORREF,
    pub surface: COLORREF,
    pub ink: COLORREF,
    pub muted: COLORREF,
    pub line: COLORREF,
    pub blue: COLORREF,
    pub green: COLORREF,
    pub amber: COLORREF,
    pub header: COLORREF,
    pub alternate: COLORREF,
    pub select: COLORREF,
    pub edge: COLORREF,
    pub button_face: COLORREF,
    pub hover: COLORREF,
    pub primary: COLORREF,
    pub primary_border: COLORREF,
    pub primary_hover: COLORREF,
    pub disabled_text: COLORREF,
    pub white: COLORREF,
}

const LIGHT: Palette = Palette {
    paper: rgb(0xffffff),
    surface: rgb(0xecebed),
    ink: rgb(0x19181b),
    muted: rgb(0x45424a),
    line: rgb(0xc3bfc9),
    blue: rgb(0x6935a2),
    green: rgb(0x156c38),
    amber: rgb(0x913b17),
    header: rgb(0xe0dee4),
    alternate: rgb(0xf6f5f8),
    select: rgb(0xdeccef),
    edge: rgb(0xa6a3ab),
    button_face: rgb(0xf8f8f8),
    hover: rgb(0xe8def4),
    primary: rgb(0x683c94),
    primary_border: rgb(0x562b88),
    primary_hover: rgb(0x804eae),
    disabled_text: rgb(0x737077),
    white: rgb(0xffffff),
};

const DARK: Palette = Palette {
    paper: rgb(0x19181c),
    surface: rgb(0x27262b),
    ink: rgb(0xeeeeef),
    muted: rgb(0xc0bcc7),
    line: rgb(0x46444c),
    blue: rgb(0xc39af7),
    green: rgb(0x73d994),
    amber: rgb(0xe7a37c),
    header: rgb(0x35333c),
    alternate: rgb(0x211f25),
    select: rgb(0x533b71),
    edge: rgb(0x65626c),
    button_face: rgb(0x36353a),
    hover: rgb(0x494052),
    primary: rgb(0x70429e),
    primary_border: rgb(0x9670bd),
    primary_hover: rgb(0x804eae),
    disabled_text: rgb(0x9a97a1),
    white: rgb(0xffffff),
};

thread_local! {
    static PAL: Cell<Palette> = Cell::new(LIGHT);
    static DARK_MODE: Cell<bool> = const { Cell::new(false) };
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
    static FONTS: Cell<(HFONT, HFONT)> = Cell::new((std::ptr::null_mut(), std::ptr::null_mut()));
    static BRUSHES: RefCell<Option<HashMap<u32, HBRUSH>>> = const { RefCell::new(None) };
}

pub fn init_scale(dpi: i32) {
    let s = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
    SCALE.with(|c| c.set(s));
}

pub fn scale() -> f64 {
    SCALE.with(|c| c.get())
}

/// Scales a design pixel value (96 DPI base) like `Ui.D` in the reference.
pub fn d(v: i32) -> i32 {
    (v as f64 * scale()).round() as i32
}

pub fn system_dark() -> bool {
    unsafe {
        let mut light: u32 = 1;
        let mut size: u32 = 4;
        let sub = util::wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let value = util::wide("AppsUseLightTheme");
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut light as *mut u32 as *mut core::ffi::c_void,
            &mut size,
        );
        st == 0 && light == 0
    }
}

pub fn resolve_dark(mode: Appearance) -> bool {
    match mode {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::System => system_dark(),
    }
}

pub fn palette_for(dark: bool) -> Palette {
    if dark { DARK } else { LIGHT }
}

pub fn set_dark(dark: bool) {
    DARK_MODE.with(|c| c.set(dark));
    PAL.with(|c| c.set(palette_for(dark)));
}

pub fn set_theme(mode: Appearance) {
    set_dark(resolve_dark(mode));
}

pub fn is_dark() -> bool {
    DARK_MODE.with(|c| c.get())
}

pub fn pal() -> Palette {
    PAL.with(|c| c.get())
}

pub fn init_fonts() {
    unsafe {
        let dpi = (scale() * 96.0).round() as i32;
        let h = -((9 * dpi + 36) / 72);
        let face = util::wide("Segoe UI");
        let mk = |weight: i32| -> HFONT {
            CreateFontW(
                h,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                face.as_ptr(),
            )
        };
        let regular = mk(FW_NORMAL as i32);
        let strong = mk(FW_BOLD as i32);
        FONTS.with(|f| f.set((regular, strong)));
    }
}

pub fn font(bold: bool) -> HFONT {
    FONTS.with(|f| {
        let (r, b) = f.get();
        if bold {
            b
        } else {
            r
        }
    })
}

pub fn brush(color: COLORREF) -> HBRUSH {
    BRUSHES.with(|m| {
        let mut m = m.borrow_mut();
        if m.is_none() {
            *m = Some(HashMap::new());
        }
        let map = m.as_mut().unwrap();
        if let Some(h) = map.get(&color) {
            return *h;
        }
        let h = unsafe { CreateSolidBrush(color) };
        map.insert(color, h);
        h
    })
}

pub fn fill_rect(hdc: HDC, rc: &RECT, color: COLORREF) {
    unsafe {
        FillRect(hdc, rc, brush(color));
    }
}

pub fn fill_xy(hdc: HDC, x: i32, y: i32, w: i32, h: i32, color: COLORREF) {
    if w <= 0 || h <= 0 {
        return;
    }
    let rc = RECT { left: x, top: y, right: x + w, bottom: y + h };
    fill_rect(hdc, &rc, color);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub fn text_width(hdc: HDC, text: &str, bold: bool) -> i32 {
    if text.is_empty() {
        return 0;
    }
    unsafe {
        let old = SelectObject(hdc, font(bold) as HGDIOBJ);
        let w = util::wide(text);
        let mut size = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(hdc, w.as_ptr(), text.encode_utf16().count() as i32, &mut size);
        SelectObject(hdc, old);
        size.cx
    }
}

/// Draws single-line vertically centred text, optionally with end ellipsis.
pub fn draw_text(
    hdc: HDC,
    text: &str,
    mut rc: RECT,
    color: COLORREF,
    bold: bool,
    align: Align,
    ellipsis: bool,
) {
    if text.is_empty() {
        return;
    }
    unsafe {
        let old = SelectObject(hdc, font(bold) as HGDIOBJ);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, color);
        let mut flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
        flags |= match align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        if ellipsis {
            flags |= DT_END_ELLIPSIS;
        }
        let w = util::wide(text);
        DrawTextW(hdc, w.as_ptr(), (w.len() - 1) as i32, &mut rc, flags);
        SelectObject(hdc, old);
    }
}

pub fn apply_era_theme(hwnd: HWND) {
    unsafe {
        let name = util::wide(if is_dark() { "DarkMode_Explorer" } else { "Explorer" });
        SetWindowTheme(hwnd, name.as_ptr(), std::ptr::null());
    }
}

pub fn apply_title_theme(hwnd: HWND) {
    unsafe {
        let value: i32 = if is_dark() { 1 } else { 0 };
        let p = &value as *const i32 as *const core::ffi::c_void;
        if DwmSetWindowAttribute(hwnd, 20, p, 4) != 0 {
            DwmSetWindowAttribute(hwnd, 19, p, 4);
        }
    }
}

// ---------------------------------------------------------------- layout

pub const AL: u32 = 1;
pub const AT: u32 = 2;
pub const AR: u32 = 4;
pub const AB: u32 = 8;
pub const A_ACROSS: u32 = AL | AT | AR;
pub const A_RIGHT: u32 = AT | AR;
pub const A_FULL: u32 = AL | AT | AR | AB;
pub const A_BOTTOM: u32 = AB | AL;
pub const A_BOTTOMRIGHT: u32 = AB | AR;
pub const A_DEFAULT: u32 = AL | AT;

#[derive(Clone, Copy)]
pub struct LayoutItem {
    pub hwnd: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub anchor: u32,
}

pub unsafe fn layout_children(items: &[LayoutItem], base_w: i32, base_h: i32, new_w: i32, new_h: i32) {
    let dx = new_w - base_w;
    let dy = new_h - base_h;
    for it in items {
        if it.hwnd.is_null() {
            continue;
        }
        let l = it.anchor & AL != 0;
        let r = it.anchor & AR != 0;
        let t = it.anchor & AT != 0;
        let b = it.anchor & AB != 0;
        let (mut x, mut w) = (it.x, it.w);
        if l && r {
            w += dx;
        } else if r {
            x += dx;
        } else if !l {
            x += dx / 2;
        }
        let (mut y, mut h) = (it.y, it.h);
        if t && b {
            h += dy;
        } else if b {
            y += dy;
        } else if !t {
            y += dy / 2;
        }
        let w = if it.anchor & (AL | AR) != 0 && w < 1 { 1 } else { w };
        let h = if it.anchor & (AT | AB) != 0 && h < 1 { 1 } else { h };
        SetWindowPos(it.hwnd, std::ptr::null_mut(), x, y, w, h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS);
    }
}

/// Places a child window and records its anchor for later resizing.
pub unsafe fn put(_parent: HWND, child: HWND, x: i32, y: i32, w: i32, h: i32) -> LayoutItem {
    MoveWindow(child, d(x), d(y), d(w), d(h), 0);
    LayoutItem { hwnd: child, x: d(x), y: d(y), w: d(w), h: d(h), anchor: A_DEFAULT }
}

pub fn box_of(hwnd: HWND) -> RECT {
    unsafe {
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(hwnd, &mut rc);
        rc
    }
}
