//! A draft of the assignments. Apply returns to Settings, where Save commits
//! both the assignments and the automatic routing preference.
use super::*;
use super::super::tours::{self,Detection,TOURS};
use crate::state::TourFolders;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const TIMER: usize = 850;
pub const LIST: u32 = 851;
pub const CHOOSE: u32 = 852;
const CLEAR: u32 = 853;
const DETECT: u32 = 854;
const APPLY: u32 = 855;
const CANCEL: u32 = 856;
const STATUS: u32 = 857;
const PATH: u32 = 858;
const RESET: u32 = 859;

pub struct Manager {
    root: String,
    paths: TourFolders,
    proposed: BTreeSet<String>,
    touched: BTreeSet<String>,
    detection: Detection,
    scan: Option<Receiver<Result<Detection,String>>>,
    fill: bool,
    notice: String,
    accepted: bool,
}

impl Manager {
    unsafe fn start(&mut self, hwnd: HWND, fill: bool) {
        let root=self.root.clone();
        let assigned=self.paths.clone();
        let (tx,rx)=mpsc::channel();
        self.scan=Some(rx);
        self.fill=fill;
        self.touched.clear();
        self.notice="Looking for tour folders…".into();
        self.update(hwnd);
        SetTimer(hwnd,TIMER,120,None);
        std::thread::spawn(move || {let _=tx.send(tours::detect(&root,&assigned));});
    }

    fn finish(&mut self, result:Result<Detection,String>) {
        self.scan=None;
        self.notice.clear();
        match result {
            Err(error)=>self.notice=error,
            Ok(mut detection)=>{
                for tour in &self.touched {detection.missing.remove(tour);}
                if self.fill {
                    for (tour,path) in &detection.matches {
                        if !self.paths.contains_key(tour) && !self.touched.contains(tour) {
                            self.paths.insert(tour.clone(),path.clone());
                            self.proposed.insert(tour.clone());
                        }
                    }
                }
                self.detection=detection;
            }
        }
    }

    unsafe fn update(&self, hwnd:HWND) {
        let get=|id|GetDlgItem(hwnd,id as i32);
        let selected=selection(hwnd);
        let path=selected.and_then(|tour| self.paths.get(tour));
        let full=path.map(|s|Path::new(&self.root).join(s).display().to_string())
            .unwrap_or_else(|| format!("Recording folder    {}",self.root));
        ctl::label_set_text(get(PATH),&full);
        let mut status=if self.notice.is_empty() {
            format!("{} assigned    ·    {} suggested",self.paths.len()-self.proposed.len(),self.proposed.len())
        } else {self.notice.clone()};
        if self.detection.skipped>0 {status.push_str(&format!("    ·    {} folders skipped",self.detection.skipped));}
        ctl::label_set_text(get(STATUS),&status);
        ctl::set_enabled(get(CLEAR),path.is_some());
        ctl::set_enabled(get(RESET),!self.paths.is_empty() || self.scan.is_some());
        ctl::set_enabled(get(CHOOSE),selected.is_some());
        ctl::set_enabled(get(DETECT),self.scan.is_none());
        ctl::set_enabled(get(APPLY),self.scan.is_none());
        InvalidateRect(get(LIST),std::ptr::null(),0);
    }

    pub unsafe fn draw(&self, item:&DRAWITEMSTRUCT) -> bool {
        let Some(&tour)=TOURS.get(item.itemID as usize) else {return false;};
        let p=pal();
        let rc=item.rcItem;
        let selected=item.itemState & ODS_SELECTED != 0;
        fill_rect(item.hDC,&rc,if selected {p.select} else if item.itemID%2==0 {p.paper} else {p.alternate});
        let path=self.paths.get(tour);
        let (state,tone)=if self.detection.missing.contains(tour) {("Missing",p.amber)}
            else if self.proposed.contains(tour) {("Suggested",p.blue)}
            else if path.is_some() {("Assigned",p.green)}
            else if self.detection.ambiguous.contains(tour) {("Ambiguous",p.amber)}
            else {("Unassigned",p.muted)};
        let cell=|text:&str,x:i32,end:i32,color| {
            let rect=RECT {left:rc.left+d(x),right:end, ..rc};
            draw_text(item.hDC,text,rect,if selected {p.ink} else {color},false,Align::Left,true);
        };
        cell(tour,8,rc.left+d(270),p.ink);
        cell(state,278,rc.left+d(372),tone);
        cell(path.map_or("—",String::as_str),380,rc.right-d(6),p.ink);
        true
    }
}

unsafe fn root(data:*mut DialogData)->String {
    let path = recording_path((*data).path_edit);
    let value = path.as_str();
    if !Path::new(value).is_absolute() {return String::new();}
    util::normalize_full_path(value)
}

pub unsafe fn has_routes(data:*mut DialogData)->bool {
    !(*data).tour_paths.is_empty() && (*data).tour_root.eq_ignore_ascii_case(&root(data))
}

unsafe fn selection(hwnd: HWND) -> Option<&'static str> {
    let index=SendMessageW(GetDlgItem(hwnd,LIST as i32),LB_GETCURSEL,0,0);
    TOURS.get(index as usize).copied()
}

pub unsafe fn poll(hwnd: HWND) {
    let ptr=GetWindowLongPtrW(hwnd,GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() {return;}
    let DialogKind::Tours(m)=&mut (*ptr).kind else {return;};
    let Some(rx)=&m.scan else {return;};
    let response=match rx.try_recv() {
        Ok(result)=>result,
        Err(TryRecvError::Empty)=>return,
        Err(_)=>Err("Folder search stopped. Try again.".to_string()),
    };
    KillTimer(hwnd,TIMER);
    m.finish(response);
    m.update(hwnd);
}

pub unsafe fn command(hwnd: HWND,id:u32,code:u32) {
    let data=GetWindowLongPtrW(hwnd,GWLP_USERDATA) as *mut DialogData;
    if data.is_null() {return;}
    if id==CANCEL {close_dialog(hwnd);return;}
    let DialogKind::Tours(m)=&mut (*data).kind else {return;};
    match id {
        DETECT if m.scan.is_none()=>{m.start(hwnd,true);return;}
        APPLY if m.scan.is_none()=>{
            m.accepted=true;
            close_dialog(hwnd);
            return;
        }
        RESET=>{
            // A manual start is immediate even if the scan is still running.
            m.scan=None;
            KillTimer(hwnd,TIMER);
            m.paths.clear();
            m.proposed.clear();
            m.detection=Detection::default();
            m.notice.clear();
        }
        CLEAR=>{
            let Some(tour)=selection(hwnd) else {return;};
            m.paths.remove(tour);
            m.proposed.remove(tour);
            m.touched.insert(tour.to_owned());
            m.detection.missing.remove(tour);
        }
        CHOOSE|LIST if id==CHOOSE || code==LBN_DBLCLK as u32=>{
            let Some(tour)=selection(hwnd) else {return;};
            let initial = m.paths.get(tour)
                .and_then(|p| crate::state::tour_destination(&m.root, Path::new(p)).ok())
                .unwrap_or_else(|| Path::new(&m.root).to_owned());
            let prompt=format!("Choose a subfolder for {tour}");
            let Some(path)=folder_browse(hwnd,&initial.to_string_lossy(),&prompt) else {return;};
            // The folder picker can pump a pending scan completion.
            let DialogKind::Tours(m)=&mut (*data).kind else {return;};
            match tours::relative(&m.root,&path) {
                Ok(relative)=>{
                    m.paths.insert(tour.to_owned(),relative);
                    m.proposed.remove(tour);
                    m.touched.insert(tour.to_owned());
                    m.detection.missing.remove(tour);
                }
                Err(e)=>{error_box(hwnd,&e);return;}
            }
        }
        LIST=>{}
        _=>return,
    }
    if let DialogKind::Tours(m)=&(*data).kind {m.update(hwnd);}
}

pub unsafe fn edit(parent:*mut DialogData) {
    let owner=(*parent).hwnd;
    let root=root(parent);
    if root.is_empty() || !Path::new(&root).is_dir() {
        error_box(owner,"Choose an existing recording folder first.");
        return;
    }
    let paths=if root.eq_ignore_ascii_case(&(*parent).tour_root) {
        (*parent).tour_paths.clone()
    } else {TourFolders::new()};
    let fill=paths.is_empty();
    let (w,h)=(d(808),d(564));
    let mut data=Box::new(DialogData::new(w,h));
    data.kind=DialogKind::Tours(Box::new(Manager {
        root,paths,proposed:Default::default(),touched:Default::default(),
        detection:Default::default(),scan:None,fill,notice:String::new(),accepted:false,
    }));
    let dlg=match create_dialog(owner,"Tour folders  ·  dmlive Checker",w,h,data) {
        Ok(dlg)=>dlg,Err(e)=>{error_box(owner,&e);return;}
    };
    let hwnd=dlg.hwnd;
    let inst=app().inst;
    resizable(hwnd,owner,w,h);
    let mut l=Vec::new();
    for (id,text,x,y,width,bold,anchor) in [
        (0,"Tour folders",18,11,460,true,A_ACROSS),
        (0,"Review the suggestions or double-click a tour to choose its folder.",18,37,770,false,A_ACROSS),
        (0,"Tour",26,70,260,true,A_DEFAULT),(0,"Status",296,70,94,true,A_DEFAULT),
        (0,"Recording subfolder",398,70,390,true,A_ACROSS),
        (PATH,"",18,417,772,false,A_BOTTOM|AR),(STATUS,"",18,452,380,false,A_BOTTOM|AR),
        (0,"Unassigned tours use the recording folder. Use Review moves for existing recordings.",18,487,772,false,A_BOTTOM|AR),
    ] {
        let ctrl=ctl::new_label(hwnd,inst,id as usize,text,bold,if bold {Fg::Ink} else {Fg::Muted},
            LabelBg::Surface,Align::Left,false,0);
        ctl::place(ctrl,x,y,width,23,anchor,&mut l);
    }
    let list=CreateWindowExW(0,util::wide("LISTBOX").as_ptr(),std::ptr::null(),
        WS_CHILD|WS_VISIBLE|WS_TABSTOP|WS_VSCROLL|WS_BORDER|
        (LBS_NOTIFY|LBS_NOINTEGRALHEIGHT|LBS_OWNERDRAWFIXED|LBS_HASSTRINGS) as u32,
        0,0,1,1,hwnd,LIST as usize as HMENU,inst,std::ptr::null());
    apply_era_theme(list);
    SendMessageW(list,WM_SETFONT,font(false) as usize,0);
    SendMessageW(list,LB_SETITEMHEIGHT,0,d(24) as isize);
    for tour in TOURS.iter() {SendMessageW(list,LB_ADDSTRING,0,util::wide(tour).as_ptr() as isize);}
    ctl::place(list,18,96,772,314,A_FULL,&mut l);
    (*dlg.data).tab_order.push(list);
    for (id,label,x,y,width,anchor) in [
        (DETECT,"Find folders",650,12,140,A_RIGHT),
        (CHOOSE,"Choose folder…",408,449,122,A_BOTTOMRIGHT),
        (CLEAR,"Clear",538,449,122,A_BOTTOMRIGHT),
        (RESET,"Clear all",668,449,122,A_BOTTOMRIGHT),
        (APPLY,"Apply",586,520,98,A_BOTTOMRIGHT),
        (CANCEL,"Cancel",692,520,98,A_BOTTOMRIGHT),
    ] {
        let b=ctl::new_button(hwnd,inst,id as usize,label,if id==APPLY {BtnKind::Primary} else {BtnKind::Normal},false);
        ctl::place(b,x,y,width,28,anchor,&mut l);
        (*dlg.data).tab_order.push(b);
    }
    proc::set_dialog_layout(hwnd,l);
    SendMessageW(list,LB_SETCURSEL,0,0);
    SendMessageW(list,LB_SETTOPINDEX,0,0);
    apply_title_theme(hwnd);
    if let DialogKind::Tours(m)=&mut (*dlg.data).kind {m.start(hwnd,fill);}
    run_modal(&dlg,list,false);
    if let DialogKind::Tours(m)=&(*dlg.data).kind {
        if m.accepted {
            (*parent).tour_root=m.root.clone();
            (*parent).tour_paths=m.paths.clone();
            if m.paths.is_empty() {
                SendMessageW(GetDlgItem(owner,ID_AUTO_TOUR as i32),BM_SETCHECK,0,0);
            }
        }
    }
}
