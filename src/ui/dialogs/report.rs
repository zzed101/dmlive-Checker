//! The same live report is used for online, local-only and failed checks.
use super::*;

pub const TIMER: usize = 840;
pub const BODY: u32 = 841;
const CHECK: u32 = 842;
const COPY: u32 = 843;
const CLOSE: u32 = 844;
const HEAD: u32 = 845;
const LOCAL: u32 = 846;
const LAST: u32 = 847;
const READER: u32 = 848;
const NOTE: u32 = 849;

struct Snapshot {
    heading: String,
    local: String,
    last: String,
    reader: String,
    body: String,
    trouble: bool,
}

impl Snapshot {
    fn new(a: &App) -> Self {
        let total = a.state.packages.len();
        let disk = a.state.packages.iter().filter(|p|p.found.is_some()).count();
        let local = if a.reliable() {
            format!("{total} indexed    ·    {disk} on disk    ·    {} missing",total-disk)
        } else {
            format!("{total} indexed    ·    Local scan incomplete")
        };
        let last = if a.state.checked == 0 { "No successful wiki check yet".into() }
            else {format!("Last successful check    {}",util::format_local_long(a.state.checked))};
        let last = format!("{last}    ·    Every {} min",a.state.settings.interval);
        let mut notes = Vec::new();
        for (area, error) in [
            ("Wiki index",&a.index_error), ("Recording folder",&a.disk.problem),
            ("Reader storage",&a.store_error), ("Saving settings",&a.save_error)
        ] {
            if let Some(reason) = error { notes.push(format!("{area} — {reason}")); }
        }
        let mut trouble = !notes.is_empty();
        let mut syncing = false;
        let reader = if let Some(r) = &a.reader_progress {
            syncing = r.running();
            trouble |= r.pending + r.unavailable > 0;
            if r.pending != 0 {notes.push("Pending pages will be retried on the next online check.".into());}
            if r.unavailable != 0 {notes.push("Unavailable pages have no matching wiki article.".into());}
            notes.extend(r.issues.iter().cloned());
            let mut line = format!("{} of {} ready",r.ready(),r.total);
            if syncing {line.push_str(&format!("    ·    {} checked",r.done));}
            if r.pending>0 {line.push_str(&format!("    ·    {} pending",r.pending));}
            if r.unavailable>0 {line.push_str(&format!("    ·    {} unavailable",r.unavailable));}
            line
        } else { "Waiting for a successful online check".to_string() };
        let heading = if a.scanning { "Checking the collection…" }
            else if syncing { "Updating the offline reader…" }
            else if trouble { "Some checks need attention" }
            else if a.state.checked==0 { "Waiting for the first check" }
            else { "Checks complete" }.to_owned();
        if notes.is_empty() {
            notes.push(if a.scanning || syncing { "Checking for changes…" }
                else if a.state.checked==0 { "No check results yet." }
                else { "No problems reported." }.into());
        }
        let body = format!("{}\r\n\r\nRecording folder\r\n{}\r\n\r\nSettings and queue\r\n{}",
            notes.join("\r\n"), a.state.settings.folder, a.file);
        Self {heading,local,last,reader,body,trouble}
    }

    fn text(&self) -> String {
        format!("{}\r\n{}\r\n{}\r\n{}\r\nOffline reader    {}\r\n\r\n{}",
            crate::state::VERSION_LINE,self.heading,self.local,self.last,self.reader,self.body)
    }
}

pub unsafe fn refresh(hwnd: HWND) {
    let ptr = GetWindowLongPtrW(hwnd,GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() {return;}
    let DialogKind::Report(previous) = &mut (*ptr).kind else {return};
    let a = app();
    let snapshot = Snapshot::new(a);
    let child = |id| GetDlgItem(hwnd,id as i32);
    ctl::set_enabled(child(CHECK), !a.scanning && !a.quitting && a.state.configured &&
        !a.reader_progress.as_ref().is_some_and(|r| r.running()));
    for (id,text) in [(HEAD,&snapshot.heading),(LOCAL,&snapshot.local),(LAST,&snapshot.last),(READER,&snapshot.reader)] {
        ctl::label_set_text(child(id),text);
    }
    ctl::label_set_fg(child(HEAD), if snapshot.trouble {Fg::Amber} else {Fg::Ink});
    if *previous != snapshot.body {
        SetWindowTextW(child(BODY),util::wide(&snapshot.body).as_ptr());
        *previous = snapshot.body;
    }
}

pub unsafe fn command(hwnd: HWND, id: u32) {
    match id {
        CHECK => {app().scan(true); refresh(hwnd);}
        COPY => {
            let copied = util::copy_to_clipboard(hwnd, &Snapshot::new(app()).text());
            ctl::label_set_text(GetDlgItem(hwnd,NOTE as i32),
                if copied {"Report copied. Check paths before sharing."} else {"Clipboard unavailable."});
        }
        CLOSE => {close_dialog(hwnd);}
        _ => {}
    }
}

pub unsafe fn show(owner: HWND) {
    let (w,h) = (d(742),d(452));
    let mut data = Box::new(DialogData::new(w,h));
    data.kind = DialogKind::Report(String::new());
    let dlg = match create_dialog(owner,"Collection status  ·  dmlive Checker",w,h,data) {
        Ok(dlg) => dlg, Err(e) => {error_box(owner,&e);return;}
    };
    let hwnd = dlg.hwnd;
    let inst = app().inst;
    resizable(hwnd,owner,w,h);
    let mut layout = Vec::new();
    for (id,text,y,bold) in [(HEAD,"",13,true),(LOCAL,"",39,false),(LAST,"",63,false),
        (0,"Offline reader",107,true),(READER,"",132,false),(0,"Details",169,true)] {
        let label=ctl::new_label(hwnd,inst,id as usize,text,bold,if bold {Fg::Ink} else {Fg::Muted},
            LabelBg::Surface,Align::Left,false,0);
        ctl::place(label,20,y,702,22,A_ACROSS,&mut layout);
    }
    let rule=proc::create_panel(hwnd,inst,PanelKind::Line,d(702),d(1));
    ctl::place(rule,20,95,702,1,A_ACROSS,&mut layout);
    let body=CreateWindowExW(0,util::wide("EDIT").as_ptr(),std::ptr::null(),
        WS_CHILD|WS_VISIBLE|WS_TABSTOP|WS_VSCROLL|WS_BORDER|(ES_READONLY|ES_MULTILINE|ES_AUTOVSCROLL) as u32,
        0,0,0,0,hwnd,BODY as usize as HMENU,inst,std::ptr::null());
    SendMessageW(body,WM_SETFONT,font(false) as usize,0);
    SendMessageW(body,EM_SETMARGINS,3,(d(10)|(d(10)<<16)) as LPARAM);
    apply_era_theme(body);
    ctl::place(body,20,196,702,197,A_FULL,&mut layout);
    let note=ctl::new_label(hwnd,inst,NOTE as usize,"",false,Fg::Muted,LabelBg::Surface,Align::Left,false,0);
    ctl::place(note,20,408,340,28,A_BOTTOM|AR,&mut layout);
    (*dlg.data).tab_order.push(body);
    let mut close=std::ptr::null_mut();
    for (id,label,x,width) in [(COPY,"Copy report",370,112),(CHECK,"Check now",490,112),(CLOSE,"Close",610,112)] {
        let b=ctl::new_button(hwnd,inst,id as usize,label,if id==CLOSE {BtnKind::Primary} else {BtnKind::Normal},false);
        ctl::place(b,x,408,width,28,A_BOTTOMRIGHT,&mut layout);
        (*dlg.data).tab_order.push(b);
        if id==CLOSE { close=b; }
    }
    proc::set_dialog_layout(hwnd,layout);
    apply_title_theme(hwnd);
    refresh(hwnd);
    SetTimer(hwnd,TIMER,600,None);
    run_modal(&dlg,close,false);
}
