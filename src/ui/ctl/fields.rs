//! Keep native input, accessibility and notifications while painting the
//! control surfaces that ignore WM_CTLCOLOR under Windows visual styles.
use super::*;

pub(super) const COMBO: usize = 1;
pub(super) const SPIN: usize = 2;
const PROGRESS: usize = 3;

pub unsafe fn theme_tooltip(h: HWND) {
    if !h.is_null() {
        let none = [0u16];
        SetWindowTheme(h, none.as_ptr(), none.as_ptr());
        SendMessageW(h, TTM_SETTIPBKCOLOR, pal().paper as usize, 0);
        SendMessageW(h, TTM_SETTIPTEXTCOLOR, pal().ink as usize, 0);
    }
}

pub unsafe fn place_spin(edit: HWND, spin: HWND, x: i32, y: i32, width: i32, layout: &mut Vec<LayoutItem>) {
    // Adjacent rectangles avoid both buddy auto-sizing and overlapping paints.
    place(edit, x, y, width - 18, 24, A_DEFAULT, layout);
    place(spin, x + width - 18, y, 18, 24, A_DEFAULT, layout);
}

pub unsafe fn skin_progress(h: HWND) {
    SetWindowSubclass(h, Some(field_sub), PROGRESS, 0);
}

pub fn check_mark(dc: HDC, x: i32, y: i32, size: i32, checked: bool, hot: bool) {
    let p = pal();
    let border = if hot || checked { p.blue } else { p.edge };
    let face = if checked { p.primary } else if hot { p.hover } else { p.paper };
    fill_xy(dc, x, y, size, size, border);
    fill_xy(dc, x+1, y+1, size-2, size-2, face);
    if checked {
        let stroke = d(2).max(1);
        for k in 0..d(9) {
            let py = y + d(8) - (k - d(3)).abs();
            fill_xy(dc, x + d(2) + k, py, 1, stroke, p.white);
        }
    }
}

pub unsafe fn draw_check(nm: &NMCUSTOMDRAW) -> LRESULT {
    if nm.dwDrawStage != CDDS_PREPAINT { return CDRF_DODEFAULT as LRESULT; }
    let h = nm.hdr.hwndFrom;
    let p = pal();
    let mut rc = box_of(h);
    let sz = d(14);
    let mut buf = [0u16; 256];
    let len = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    let caption = util::from_wide(&buf[..len]);
    fill_rect(nm.hdc, &rc, p.surface);
    check_mark(nm.hdc, 0, (rc.bottom - sz)/2, sz, check_get(h), nm.uItemState & (CDIS_HOT | CDIS_SELECTED) != 0);
    rc.left += sz + d(6);
    let color = if IsWindowEnabled(h) != 0 { p.ink } else { p.disabled_text };
    draw_text(nm.hdc, &caption, rc, color, false, Align::Left, true);
    if GetFocus() == h && SendMessageW(h, WM_QUERYUISTATE, 0, 0) & UISF_HIDEFOCUS as isize == 0 {
        rc.right = rc.right.min(rc.left + text_width(nm.hdc, &caption, false) + d(3));
        DrawFocusRect(nm.hdc, &rc);
    }
    CDRF_SKIPDEFAULT as LRESULT
}

fn arrow(dc: HDC, x: i32, y: i32, up: bool) {
    let r = d(3);
    for i in -r..=r {
        let offset = i.abs() - r/2;
        fill_xy(dc, x+i, y + if up { offset } else { -offset }, 1, d(2), pal().ink);
    }
}

pub(super) unsafe fn paint_field(hwnd: HWND, dc: HDC, kind: usize) {
    let p = pal();
    let rc = box_of(hwnd);
    let (w,h) = (rc.right,rc.bottom);
    let focused = GetFocus() == hwnd;
    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    ScreenToClient(hwnd, &mut pt);
    let hot = PtInRect(&rc, pt) != 0;
    match kind {
        COMBO => {
            let index = SendMessageW(hwnd, CB_GETCURSEL, 0, 0) as usize;
            let open = SendMessageW(hwnd, CB_GETDROPPEDSTATE, 0, 0) != 0;
            let caption = combo_text(hwnd, index);
            fill_rect(dc, &rc, if open || hot { p.hover } else { p.paper });
            let mut tr = rc;
            tr.left += d(6);
            tr.right -= d(21);
            draw_text(dc, &caption, tr, p.ink, false, Align::Left, true);
            arrow(dc, w - d(11), h/2 - 1, open);
        }
        SPIN => {
            fill_rect(dc, &rc, p.button_face);
            if hot {
                let y = if pt.y < h / 2 { 0 } else { h / 2 };
                fill_xy(dc, 0, y, w, h - h/2, if GetCapture() == hwnd { p.select } else { p.hover });
            }
            fill_xy(dc, 0, h/2, w, 1, p.edge);
            arrow(dc, w/2, h/4 - 1, true);
            arrow(dc, w/2, h*3/4 - 1, false);
        }
        PROGRESS => {
            let pos = SendMessageW(hwnd, PBM_GETPOS, 0, 0).clamp(0,1000) as i32;
            fill_rect(dc, &rc, p.line);
            fill_xy(dc, 0, 0, w * pos / 1000, h, p.blue);
            return;
        }
        _ => return,
    }
    FrameRect(dc, &rc, brush(if focused || hot { p.blue } else { p.edge }));
}

pub(super) unsafe extern "system" fn field_sub(
    hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, kind: usize, _: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_null() {
                if kind == COMBO { super::paint_combo(hwnd, dc); }
                else { paint_field(hwnd, dc, kind); }
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_PRINTCLIENT if wp != 0 => {
            paint_field(hwnd, wp as HDC, kind);
            0
        }
        WM_NCDESTROY => {
            if kind == COMBO { CTL.with(|c| { c.borrow_mut().combos.remove(&key(hwnd)); }); }
            RemoveWindowSubclass(hwnd, Some(field_sub), kind);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            if msg == WM_MOUSEMOVE {
                let mut track: TRACKMOUSEEVENT = std::mem::zeroed();
                track.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
                track.dwFlags = TME_LEAVE;
                track.hwndTrack = hwnd;
                TrackMouseEvent(&mut track);
            }
            if matches!(msg, WM_MOUSEMOVE | WM_MOUSELEAVE | WM_SETFOCUS | WM_KILLFOCUS |
                WM_LBUTTONUP | WM_LBUTTONDOWN | WM_CAPTURECHANGED | WM_KEYDOWN | WM_MOUSEWHEEL)
                || (kind == COMBO && matches!(msg, CB_SETCURSEL | CB_SHOWDROPDOWN))
                || (kind == PROGRESS && msg == PBM_SETPOS) {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            result
        }
    }
}
