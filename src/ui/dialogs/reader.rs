//! Native text reader. Each dialog owns the receiver so late results from
//! a closed window cannot overwrite another recording, even on HWND reuse.
use super::*;
pub(crate) mod gallery;
mod viewport;
mod export;
const SAVE:u32=712;
use crate::wiki::{LoadedPage, Page, PageOrigin, pictures::Picture};
use std::path::PathBuf;
use std::sync::{mpsc, OnceLock};
use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

pub const READY: u32 = WM_APP + 31;
pub const BODY: i32 = 705;
const RECORDING: u32 = 701;
const CONCERT: u32 = 702;
const BROWSER: u32 = 703;
const COPY: u32 = 704;
const REFRESH: u32 = 706;
const CLOSE: u32 = 707;
pub const PHOTO: u32 = 708;
const PREV: u32 = 709;
const NEXT: u32 = 710;
pub const SECTION: u32 = 711;

#[derive(Default)]
struct Article {
    body: String,
    status: String,
    pending: bool,
    scroll: i32,
    photos: Vec<Picture>,
    index: usize,
    bitmap: Option<gallery::Bitmap>,
    loading: bool,
    serial: u64,
}
enum Reply {
    Saved(Result<String,String>),
    Page(usize, LoadedPage),
    Photo(usize, u64, Option<gallery::Bitmap>),
}

pub struct Reader {
    hwnd: HWND,
    body: HWND,
    status: HWND,
    rich: bool,
    dir: PathBuf,
    pages: [Option<Page>; 2],
    articles: [Article; 2],
    active: usize,
    expanded: bool,
    saving: bool,
    view: viewport::View,
    sections: Vec<usize>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
}

impl Reader {
    unsafe fn control(&self, id: u32) -> HWND { GetDlgItem(self.hwnd, id as i32) }

    pub unsafe fn command(&mut self, id: u32) {
        let Some(page) = &self.pages[self.active] else { return; };
        match id {
            RECORDING | CONCERT => {
                let target = usize::from(id == CONCERT);
                if target == self.active || self.pages[target].is_none() { return; }
                self.remember_scroll();
                self.expanded = false;
                self.view = Default::default();
                self.active = target;
                if self.articles[target].status.is_empty() { self.load(false); }
                else { self.render(); }
                SetFocus(self.body);
            }
            SECTION => {
                let item = SendMessageW(self.control(SECTION), CB_GETCURSEL, 0, 0);
                if let Some(&offset) = self.sections.get(item as usize) {
                    let line = SendMessageW(self.body, EM_LINEFROMCHAR, offset, 0);
                    let top = SendMessageW(self.body, EM_GETFIRSTVISIBLELINE, 0, 0);
                    SendMessageW(self.body, EM_LINESCROLL, 0, line-top);
                }
            }
            PREV | NEXT => {
                let a = &mut self.articles[self.active];
                let n = a.photos.len();
                if n < 2 || a.loading { return; }
                a.index = (a.index + if id == NEXT { 1 } else { n-1 }) % n;
                self.load_photo(self.active);
            }
            PHOTO => {
                if self.articles[self.active].photos.is_empty() { return; }
                self.expanded = !self.expanded;
                self.layout();
            }
            SAVE if !self.saving => self.save_menu(),
            REFRESH => { self.remember_scroll(); self.load(true); }
            BROWSER => app().open_url(&page.url),
            COPY if !self.articles[self.active].body.is_empty() => {
                let md = page.markdown(&self.articles[self.active].body);
                let copied = util::copy_to_clipboard(self.hwnd, &md.replace('\n', "\r\n"));
                ctl::label_set_text(self.status, if copied { "Markdown copied" } else { "Clipboard unavailable. Try again." });
            }
            CLOSE => { close_dialog(self.hwnd); }
            _ => {}
        }
    }

    unsafe fn remember_scroll(&mut self) {
        self.articles[self.active].scroll = SendMessageW(self.body, EM_GETFIRSTVISIBLELINE, 0, 0) as i32;
    }

    unsafe fn load(&mut self, refresh: bool) {
        self.fetch_page(self.active, refresh);
    }

    unsafe fn fetch_page(&mut self, index: usize, refresh: bool) {
        let Some(page) = self.pages[index].clone() else { return; };
        let a = &mut self.articles[index];
        if a.pending { return; }
        a.pending = true;
        a.status = if a.body.is_empty() { "Loading…" } else { "Checking for updates…" }.into();
        if self.active == index { self.render(); }
        let hwnd = self.hwnd as isize;
        let dir = self.dir.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = page.load(&dir, refresh);
            if index==0 && matches!(&result, Ok((_, PageOrigin::Updated))) {
                post_event(UiEvent::RecordingSaved);
            }
            if tx.send(Reply::Page(index, result)).is_ok() {
                PostMessageW(hwnd as HWND, READY, 0, 0);
            }
        });
    }

    unsafe fn load_photo(&mut self, index: usize) {
        let a = &mut self.articles[index];
        let Some(pic) = a.photos.get(a.index).cloned() else { return; };
        a.serial += 1;
        a.loading = true;
        a.bitmap = None;
        let serial = a.serial;
        let dir = self.dir.clone();
        let tx = self.tx.clone();
        let hwnd = self.hwnd as isize;
        std::thread::spawn(move || {
            let bitmap = gallery::load(&dir, &pic, false);
            if tx.send(Reply::Photo(index, serial, bitmap)).is_ok() {
                PostMessageW(hwnd as HWND, READY, 0, 0);
            }
        });
        if index == self.active { self.view = Default::default(); self.photo_state(); }
    }

    unsafe fn photo_state(&self) {
        let idle = !self.articles[self.active].loading;
        for id in [PREV,NEXT] { ctl::set_enabled(self.control(id), idle); }
        InvalidateRect(self.control(PHOTO), std::ptr::null(), 0);
    }

    unsafe fn receive(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            let (index, result) = match reply {
                Reply::Saved(result) => {
                    self.saving=false;
                    self.save_state();
                    match result {
                        Ok(message)=>ctl::label_set_text(self.status,&message),
                        Err(reason)=>{
                            ctl::label_set_text(self.status,"Save failed");
                            error_box(self.hwnd,&reason);
                        }
                    }
                    continue;
                }
                Reply::Photo(index, serial, bitmap) => {
                    let a = &mut self.articles[index];
                    if a.serial == serial {
                        a.bitmap = bitmap;
                        a.loading = false;
                        if index == self.active { self.photo_state(); }
                    }
                    continue;
                }
                Reply::Page(index, result) => (index, result),
            };
            if index == self.active { self.remember_scroll(); }
            let a = &mut self.articles[index];
            a.pending = false;
            match result {
                Ok((doc, state)) => {
                    let previous = a.photos.get(a.index);
                    a.index = doc.images.iter().position(|p| previous.is_some_and(|q| p.url == q.url)).unwrap_or(0);
                    a.serial += 1;
                    a.loading = false;
                    a.bitmap = None;
                    a.body = doc.text;
                    a.photos = doc.images;
                    a.status = match state {
                        PageOrigin::Cached => "Saved copy",
                        PageOrigin::Legacy => "Saved text",
                        PageOrigin::Updated => "Page saved",
                        PageOrigin::OnlineOnly => "Page could not be saved",
                    }.into();
                    if state == PageOrigin::Legacy {
                        // Upgrade the pre-gallery cache without blocking offline access.
                        self.fetch_page(index, true);
                        continue;
                    }
                    self.load_photo(index);
                }
                Err(reason) => {
                    a.status = if a.body.is_empty() { format!("Could not load page. {reason}") }
                        else { "Couldn’t refresh. Showing the saved copy.".into() };
                }
            }
            if self.active == index { self.render(); }
        }
    }

    pub unsafe fn reduce_photo(&mut self) -> bool {
        if !self.expanded { return false; }
        self.expanded = false;
        self.layout();
        SetFocus(self.control(PHOTO));
        true
    }

    pub unsafe fn draw_photo(&self, dis: &DRAWITEMSTRUCT) {
        viewport::buffered(self, dis);
    }

    pub unsafe fn layout(&self) {
        let rc = box_of(self.hwnd);
        let width = rc.right-d(24);
        let height = rc.bottom-d(100);
        if width <= 0 || height <= 0 { return; }
        let count = self.articles[self.active].photos.len();
        let rail = if self.expanded { width } else { (width*34/100).clamp(d(210),d(450)) };
        let left = rc.right-d(12)-rail;
        let text_width = if count == 0 { width } else { width-rail-d(10) };
        let place = |hwnd, x,y,w,h,visible| {
            SetWindowPos(hwnd,std::ptr::null_mut(),x,y,w,h, SWP_NOZORDER | SWP_NOACTIVATE |
                if visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW });
        };
        if self.expanded { ShowWindow(self.body, SW_HIDE); }
        else { place(self.body,d(12),d(50),text_width,height,true); }
        ShowWindow(self.control(SECTION), if !self.expanded && self.sections.len()>1 { SW_SHOWNA } else { SW_HIDE });
        place(self.control(PHOTO),left,d(50),rail,height-if count>1 {d(36)} else {0},count>0);
        let half = (rail-d(8))/2;
        place(self.control(PREV),left,rc.bottom-d(78),half,d(28),count>1);
        place(self.control(NEXT),left+half+d(8),rc.bottom-d(78),rail-half-d(8),d(28),count>1);
        self.photo_state();
    }

    unsafe fn render(&mut self) {
        let Some(page) = &self.pages[self.active] else { return; };
        let article = &self.articles[self.active];
        ctl::button_active(self.control(RECORDING), self.active == 0);
        ctl::button_active(self.control(CONCERT), self.active == 1);
        self.save_state();
        ctl::set_enabled(self.control(COPY), !article.body.is_empty());
        ctl::set_enabled(self.control(REFRESH), !article.pending);
        ctl::label_set_text(self.status, &format!("DM Live   ·   {}", article.status));
        let content = if !article.body.is_empty() { &article.body }
            else if !article.photos.is_empty() { "" }
            else if article.pending { "Loading page from DM Live…" }
            else { "This page is unavailable. Try Refresh when you’re online or open it in your browser." };
        if article.photos.is_empty() { self.expanded = false; }
        let mut choices = vec!["On this page"];
        choices.extend(content.lines().filter_map(|line| line.strip_prefix("## ")).take(512));
        ctl::reset_combo(self.control(SECTION), &choices, 0);
        self.sections = paint_document(self.body, self.rich, &page.title, content);
        self.layout();
        // Restore the line after the reading column has its final width.
        SendMessageW(self.body, WM_VSCROLL, SB_TOP as usize, 0);
        if article.scroll > 0 { SendMessageW(self.body, EM_LINESCROLL, 0, article.scroll as LPARAM); }
    }
}

// CHARFORMATW and messages from the Windows SDK's richedit.h.
// Send plain Unicode text only. Apply formatting to local UTF-16 ranges.
#[repr(C)]
struct CharFormat {
    size: u32, mask: u32, effects: u32, height: i32, offset: i32,
    color: u32, charset: u8, pitch: u8, face: [u16; 32],
}

unsafe fn format_text(body: HWND, scope: usize, color: u32, points: i32, bold: bool) {
    let f = CharFormat {
        size: std::mem::size_of::<CharFormat>() as u32, mask: 0xc0000001,
        effects: u32::from(bold), height: points * 20, offset: 0, color,
        charset: 0, pitch: 0, face: [0; 32],
    };
    SendMessageW(body, WM_USER + 68, scope, &f as *const _ as LPARAM);
}

unsafe fn paint_document(body: HWND, rich: bool, title: &str, content: &str) -> Vec<usize> {
    let p = pal();
    let mut text = if rich { vec![13u16] } else { vec![13u16,10] };
    let mut headings = Vec::new();
    let mut sections = vec![0];
    let (title, byline) = match title.split_once(' ') {
        Some((date, venue)) if date.len() == 10 && date.as_bytes().get(4) == Some(&b'-') => {
            let (name, source) = venue.rsplit_once('/').filter(|(_, s)| s.to_lowercase().contains("source "))
                .unwrap_or((venue,"Concert"));
            (name, format!("{}    ·    {}", date, source))
        }
        _ => (title, String::new()),
    };
    if !byline.is_empty() {
        let start = text.len();
        text.extend(byline.encode_utf16());
        headings.push((start,text.len(),10));
        text.push(13);
        if !rich { text.push(10); }
    }
    for (i, line) in std::iter::once(title).chain(std::iter::once("")).chain(content.lines()).enumerate() {
        let start = text.len();
        let heading = line.strip_prefix("## ");
        let line = heading.unwrap_or(line);
        if let Some(item) = line.strip_prefix("- ") {
            text.extend("•  ".encode_utf16());
            text.extend(item.encode_utf16());
        } else { text.extend(line.encode_utf16()); }
        if i == 0 || (heading.is_some() && sections.len() <= 512) {
            if i != 0 { sections.push(start); }
            headings.push((start, text.len(), if i == 0 { 18 } else { 13 }));
        }
        text.push(13);
        if !rich { text.push(10); }
    }
    text.push(0);
    SendMessageW(body, WM_SETREDRAW, 0, 0);
    if rich { SendMessageW(body, WM_USER + 67, 0, p.paper as LPARAM); }
    SetWindowTextW(body, text.as_ptr());
    if rich {
        format_text(body, 4, p.ink, 11, false);
        for (start, end, points) in headings {
            SendMessageW(body, EM_SETSEL, start, end as LPARAM);
            format_text(body, 1, if points == 18 { p.ink } else { p.blue }, points, true);
        }
    }
    SendMessageW(body, EM_SETSEL, 0, 0);
    SendMessageW(body, WM_SETREDRAW, 1, 0);
    InvalidateRect(body, std::ptr::null(), 0);
    sections
}

pub unsafe fn theme_changed(hwnd: HWND) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() { return; }
    if let DialogKind::Reader(r) = &mut (*ptr).kind {
        r.remember_scroll();
        apply_era_theme(r.body);
        r.render();
    }
}

pub unsafe fn ready(hwnd: HWND) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() { return; }
    if let DialogKind::Reader(r) = &mut (*ptr).kind { r.receive(); }
}

pub fn show(owner: HWND, pages: [Option<Page>; 2], active: usize, dir: PathBuf) {
    unsafe {
        let (w,h) = (d(1000), d(650));
        let dlg = match create_dialog(owner, "DM Live reader", w, h, Box::new(DialogData::new(w,h))) {
            Ok(d) => d,
            Err(e) => { error_box(owner, &e); return; }
        };
        let hwnd = dlg.hwnd;
        let inst = app().inst;
        resizable(hwnd, owner, w, h);
        let mut l = Vec::new();
        let mut button = |id: u32, caption: &str, x,y,w,h,anchor,kind| {
            let b = ctl::new_button(hwnd, inst, id as usize, caption, kind, false);
            ctl::place(b,x,y,w,h,anchor,&mut l);
            b
        };
        let source = button(RECORDING, "Recording", 12,0,124,44,A_DEFAULT,BtnKind::Tab);
        let concert = button(CONCERT, if pages[1].as_ref().is_some_and(Page::artist_overview) { "Artist" } else { "Concert" }, 136,0,124,44,A_DEFAULT,BtnKind::Tab);
        let browser = button(BROWSER, "Open in browser", 842,8,144,28,A_RIGHT,BtnKind::Normal);
        let copy = button(COPY, "Copy Markdown", 514,611,112,28,A_BOTTOMRIGHT,BtnKind::Normal);
        let save = button(SAVE, "Save  ▾", 634,611,112,28,A_BOTTOMRIGHT,BtnKind::Normal);
        let refresh = button(REFRESH, "Refresh", 754,611,112,28,A_BOTTOMRIGHT,BtnKind::Normal);
        let close = button(CLOSE, "Close", 874,611,112,28,A_BOTTOMRIGHT,BtnKind::Normal);
        ctl::set_enabled(source, pages[0].is_some());
        ctl::set_enabled(concert, pages[1].is_some());
        static RICH: OnceLock<bool> = OnceLock::new();
        let rich = *RICH.get_or_init(|| !LoadLibraryExW(util::wide("Msftedit.dll").as_ptr(),
            std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32).is_null());
        let class = util::wide(if rich { "RICHEDIT50W" } else { "EDIT" });
        let body = CreateWindowExW(0, class.as_ptr(), std::ptr::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            0,0,0,0,hwnd,BODY as usize as HMENU,inst,std::ptr::null());
        if body.is_null() { error_box(owner, "Could not create the reading area."); return; }
        SendMessageW(body, WM_SETFONT, font(false) as usize, 0);
        SendMessageW(body, EM_SETLIMITTEXT, 3_000_000, 0);
        SendMessageW(body, EM_SETMARGINS, 3, (d(20) | (d(20) << 16)) as LPARAM);
        apply_era_theme(body);
        let section = ctl::new_combo(hwnd,inst,SECTION as usize,&["On this page"]);
        ctl::place(section,272,10,186,219,A_DEFAULT,&mut l);
        let photo = ctl::new_button(hwnd, inst, PHOTO as usize, "Toggle enlarged image", BtnKind::Normal, false);
        SetWindowSubclass(photo, Some(viewport::input), 240, 0);
        let prev = ctl::new_button(hwnd, inst, PREV as usize, "Previous", BtnKind::Normal, false);
        let next = ctl::new_button(hwnd, inst, NEXT as usize, "Next", BtnKind::Normal, false);
        let status = ctl::new_label(hwnd,inst,0,"",false,Fg::Muted,LabelBg::Surface,Align::Left,false,0);
        ctl::place(status,16,611,486,28,A_BOTTOM | AR,&mut l);
        let (tx,rx) = mpsc::channel();
        let mut reader = Box::new(Reader {
            hwnd, body, status, rich, dir, pages, active, tx, rx,
            articles: Default::default(), sections: vec![], expanded: false, saving: false, view: Default::default(),
        });
        (*dlg.data).tab_order = vec![source,concert,section,browser,body,photo,prev,next,copy,save,refresh,close];
        (*dlg.data).cancel_button = close;
        proc::set_dialog_layout(hwnd,l);
        apply_title_theme(hwnd);
        reader.load(false);
        (*dlg.data).kind = DialogKind::Reader(reader);
        run_modal(&dlg, body, false);
    }
}
