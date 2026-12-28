//! Owner-drawn native popup menus matching the reference palette.

use super::base::*;
use std::cell::RefCell;
use std::collections::HashMap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct MenuDef {
    label: String,
    bold: bool,
    checked: bool,
}

thread_local! {
    static MENU_DEFS: RefCell<HashMap<u32, MenuDef>> = RefCell::new(HashMap::new());
}

pub struct Entry {
    pub id: u32,
    pub label: &'static str,
    pub enabled: bool,
    pub bold: bool,
    pub checked: bool,
    pub sep: bool,
}

pub fn item(id: u32, label: &'static str, enabled: bool) -> Entry {
    Entry { id, label, checked: false, enabled, bold: false, sep: false }
}

pub fn item_bold(id: u32, label: &'static str) -> Entry {
    Entry { id, label, checked: false, enabled: true, bold: true, sep: false }
}

pub fn sep() -> Entry {
    Entry { checked: false, id: 0, label: "", enabled: false, bold: false, sep: true }
}

/// Shows a popup menu at screen coordinates and returns the chosen command.
pub fn show(owner: HWND, x: i32, y: i32, entries: &[Entry]) -> Option<u32> {
    unsafe {
        let hmenu = CreatePopupMenu();
        if hmenu.is_null() {
            return None;
        }
        MENU_DEFS.with(|m| {
            let mut m = m.borrow_mut();
            for e in entries {
                if e.sep {
                    AppendMenuW(hmenu, MF_OWNERDRAW | MF_DISABLED | MF_SEPARATOR, 0, std::ptr::null());
                } else {
                    m.insert(e.id, MenuDef { label: e.label.to_string(), bold: e.bold, checked: e.checked });
                    AppendMenuW(hmenu, MF_OWNERDRAW, e.id as usize, std::ptr::null());
                    if !e.enabled {
                        EnableMenuItem(hmenu, e.id, MF_BYCOMMAND | MF_GRAYED);
                    }
                }
            }
        });
        let p = pal();
        let mut mi: MENUINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MENUINFO>() as u32;
        mi.fMask = MIM_BACKGROUND | MIM_APPLYTOSUBMENUS;
        mi.hbrBack = brush(p.surface);
        SetMenuInfo(hmenu, &mi);
        SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(
            hmenu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN,
            x,
            y,
            0,
            owner,
            std::ptr::null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(hmenu);
        if cmd != 0 {
            Some(cmd as u32)
        } else {
            None
        }
    }
}

pub fn measure(owner: HWND, mis: *mut MEASUREITEMSTRUCT) {
    unsafe {
        let m = &mut *mis;
        let id = m.itemID;
        let is_sep = MENU_DEFS.with(|d| !d.borrow().contains_key(&(id as u32)));
        if is_sep {
            m.itemWidth = d(40) as u32;
            m.itemHeight = d(9) as u32;
            return;
        }
        let (label, bold) = MENU_DEFS.with(|d| {
            let d = d.borrow();
            let def = d.get(&(id as u32));
            (def.map(|x| x.label.clone()).unwrap_or_default(), def.map(|x| x.bold).unwrap_or(false))
        });
        let hdc = GetDC(owner);
        let w = text_width(hdc, &label, bold);
        ReleaseDC(owner, hdc);
        m.itemWidth = (w + d(42)).max(d(90)) as u32;
        m.itemHeight = d(23) as u32;
    }
}

/// Draws one owner-drawn menu item; returns true if the item was a menu.
pub fn draw(dis: *const DRAWITEMSTRUCT) -> bool {
    unsafe {
        let it = &*dis;
        if it.CtlType != ODT_MENU {
            return false;
        }
        let id = it.itemID as u32;
        let p = pal();
        let rc = it.rcItem;
        let def = MENU_DEFS.with(|m| {
            let b = m.borrow();
            b.get(&id).map(|x| (x.label.clone(), x.bold, x.checked))
        });
        let (label, bold, checked) = match def {
            Some(v) => v,
            None => {
                // Separator.
                fill_rect(it.hDC, &rc, p.surface);
                let y = (rc.top + rc.bottom) / 2;
                fill_xy(it.hDC, rc.left + d(4), y, (rc.right - rc.left) - d(8), d(1).max(1), p.edge);
                return true;
            }
        };
        let enabled = (it.itemState & (ODS_GRAYED | ODS_DISABLED)) == 0;
        let selected = (it.itemState & ODS_SELECTED) != 0;
        fill_rect(it.hDC, &rc, if selected && enabled { p.select } else { p.surface });
        let mut r = rc;
        if checked {
            super::ctl::check_mark(it.hDC, rc.left + d(6), (rc.top + rc.bottom - d(13))/2, d(13), true, selected);
        }
        r.left += d(26);
        r.right -= d(10);
        draw_text(
            it.hDC,
            &label,
            r,
            if enabled { p.ink } else { p.muted },
            bold,
            Align::Left,
            true,
        );
        true
    }
}
