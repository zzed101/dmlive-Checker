//! Review existing packages using the same routing and naming as new downloads.
use super::*;
use crate::state::{self,Job};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path,PathBuf};
use std::sync::mpsc::{self,Receiver};

pub const TIMER:usize = 952;
const MOVE:u32=953;
const CLOSE:u32=954;
const HEAD:i32=955;

#[derive(Debug)]
struct Item {
    source:PathBuf,
    target:PathBuf,
    name:String,
    concert:bool,
    stamp:(u64,u64,u64),
    folder:bool,
}

fn stamp(meta:&fs::Metadata)->(u64,u64,u64) {
    (meta.creation_time(),meta.last_write_time(),meta.file_size())
}

#[derive(Default)]
struct Plan {
    items:Vec<Item>,
    notes:Vec<String>,
}

fn key(p:&Path)->String {p.to_string_lossy().to_lowercase()}

fn plan(o:Options,packages:Vec<(Package,String)>,busy:HashSet<String>)->Plan {
    let mut plan=Plan::default();
    let mut wanted=HashMap::new();
    let root=PathBuf::from(&o.folder);
    for (p,tour) in packages {
        if !links::file_name_ok(&p.name) || !p.name.to_lowercase().ends_with(".zip") {continue;}
        let stem=links::stem_of(&p.name);
        let event=if o.concert_folders {tours::concert_folder(&p)} else {None};
        let spec=(p.name.clone(),tour,event);
        wanted.insert((p.name.to_lowercase(),false),spec.clone());
        wanted.insert((stem.to_lowercase(),true),spec);
    }
    let mut stack=vec![root.clone()];
    let mut seen=HashSet::new();
    let mut ambiguous=HashSet::new();
    while let Some(dir)=stack.pop() {
        let entries=match fs::read_dir(&dir) {
            Ok(it)=>it,Err(e)=>{plan.notes.push(format!("{} — {e}",dir.display()));continue;}
        };
        for row in entries {
            let entry=match row {Ok(e)=>e,Err(e)=>{plan.notes.push(e.to_string());continue;}};
            let source=entry.path();
            let Some(file)=entry.file_name().to_str().map(str::to_owned) else {continue;};
            let lower=file.to_lowercase();
            if lower.starts_with(".dmlive-") && lower.ends_with(".work") {continue;}
            let Ok(meta)=entry.metadata() else {plan.notes.push(format!("Cannot inspect {}",source.display()));continue;};
            if util::is_reparse(meta.file_attributes()) {continue;}
            let folder=meta.is_dir();
            let Some((name,tour,event))=wanted.get(&(lower,folder)) else {
                if folder {stack.push(source);}
                continue;
            };
            if !seen.insert((name.clone(),folder)) {
                if ambiguous.insert(name.clone()) {plan.notes.push(format!("{name} — multiple copies"));}
                continue;
            }
            if busy.contains(&name.to_lowercase()) {plan.notes.push(format!("{file} — in queue"));continue;}
            let mut dest=match tours::destination(&o,tour) {
                Ok(s)=>PathBuf::from(s),
                Err(e)=>{plan.notes.push(format!("{file} — {e}"));continue;}
            };
            if let Some(event)=event {
                match naming::render(&o.concert_pattern,event) {
                    Ok(s)=>dest.push(s),
                    Err(e)=>{plan.notes.push(format!("{file} — {e}"));continue;}
                }
            } else if dest==root {continue;}
            if key(&dir)==key(&dest) {continue;}
            let target=dest.join(&file);
            let safe_parent=if dest.exists() {
                dest.strip_prefix(&root).ok().is_some_and(|rel|state::tour_destination(&o.folder,rel).is_ok())
            } else {event.is_some()};
            if !safe_parent || target.try_exists().unwrap_or(true) || key(&dest).starts_with(&(key(&source)+"\\")) {
                plan.notes.push(format!("{} — destination unavailable or in use",target.display()));
                ambiguous.insert(name.clone());
                continue;
            }
            plan.items.push(Item{source,target,name:name.clone(),concert:event.is_some(),stamp:stamp(&meta),folder});
        }
    }
    plan.items.retain(|i|!ambiguous.contains(&i.name));
    plan.items.sort_by(|a,b|a.target.cmp(&b.target));
    plan.notes.sort();
    plan
}

fn move_one(root:&str,item:&Item)->Result<(),String> {
    let parent=item.source.parent().ok_or("Missing source parent")?;
    let rel=parent.strip_prefix(root).map_err(|_|"Outside collection")?;
    if !rel.as_os_str().is_empty() {state::tour_destination(root,rel)?;}
    let meta=fs::symlink_metadata(&item.source).map_err(|e|e.to_string())?;
    if meta.is_dir()!=item.folder || util::is_reparse(meta.file_attributes()) || stamp(&meta)!=item.stamp {
        return Err("Source changed during review".into());
    }
    let dir=item.target.parent().ok_or("Missing destination")?;
    let mut job=Job::new(String::new(),item.name.clone(),dir.to_string_lossy().into_owned(),false);
    job.collection=Some(root.into());
    job.concert=item.concert;
    job.prepare_destination()?;
    // No REPLACE_EXISTING and no cross-volume copy/delete fallback.
    let from=util::wide(&item.source.to_string_lossy());
    let to=util::wide(&item.target.to_string_lossy());
    if unsafe {windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(),to.as_ptr(),0)}==0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

pub struct Review {
    root:String,
    receiver:Receiver<Plan>,
    items:Vec<Item>,
    pub moving:bool,
}

pub unsafe fn tick(hwnd:HWND) {
    let ptr=GetWindowLongPtrW(hwnd,GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() {return;}
    let DialogKind::Review(ref mut r)=(*ptr).kind else {return;};
    let plan=match r.receiver.try_recv() {
        Ok(p)=>p,
        Err(mpsc::TryRecvError::Empty)=>return,
        Err(_)=>Plan{items:vec![],notes:vec!["The worker stopped unexpectedly. Rescan the collection.".into()]},
    };
    KillTimer(hwnd,TIMER);
    let relative = |p:&Path| p.strip_prefix(&r.root).unwrap_or(p).display().to_string();
    let mut body=format!("Recording folder   {}\r\n\r\n",r.root);
    let count=plan.items.len();
    let heading=if r.moving {
        r.moving=false;
        for i in &plan.items {
            for j in &mut app().state.jobs {
                if j.finished() && j.name.eq_ignore_ascii_case(&i.name) && key(Path::new(&j.root))==key(i.source.parent().unwrap()) {
                    j.root=i.target.parent().unwrap().to_string_lossy().into_owned();
                    j.collection=Some(r.root.clone());
                    j.concert=i.concert;
                }
            }
            body.push_str(&format!("Moved   {}\r\n",relative(&i.target)));
        }
        app().save();
        app().scan(false);
        format!("Moved {count} items   ·   {} issues",plan.notes.len())
    } else {
        for i in &plan.items {
            body.push_str(&format!("{}\r\n   →   {}\r\n\r\n",relative(&i.source),relative(&i.target)));
        }
        r.items=plan.items;
        if count==0 {body.push_str("No matching recordings need to move.\r\n");}
        format!("{count} items to move   ·   {} issues",plan.notes.len())
    };
    if !plan.notes.is_empty() {body.push_str("\r\nSkipped\r\n"); body.push_str(&plan.notes.join("\r\n"));}
    ctl::label_set_text(GetDlgItem(hwnd,HEAD),&heading);
    ctl::set_enabled((*ptr).ok_button,!r.items.is_empty());
    ctl::set_enabled((*ptr).cancel_button,true);
    SetWindowTextW((*ptr).path_edit,util::wide(&body).as_ptr());
}

pub unsafe fn command(ptr:*mut DialogData,id:u32) {
    let hwnd=(*ptr).hwnd;
    if id==CLOSE {close_dialog(hwnd);return;}
    if id!=MOVE {return;}
    let DialogKind::Review(ref mut r)=(*ptr).kind else {return;};
    if r.moving || r.items.is_empty() {return;}
    if !confirm(hwnd,&format!("Move all {} listed items now? These moves take effect even if you cancel Settings. Existing files will never be replaced.",r.items.len())) {return;}
    if app().state.jobs.iter().any(Job::running) {error_box(hwnd,"Pause downloads and try again.");return;}
    let items=std::mem::take(&mut r.items);
    let root=r.root.clone();
    let (tx,rx)=mpsc::channel();
    r.receiver=rx;
    r.moving=true;
    ctl::label_set_text(GetDlgItem(hwnd,HEAD),"Moving recordings…");
    ctl::set_enabled((*ptr).ok_button,false);
    ctl::set_enabled((*ptr).cancel_button,false);
    SetTimer(hwnd,TIMER,120,None);
    std::thread::spawn(move || {
        let mut result=Plan::default();
        for i in items {
            match move_one(&root,&i) {
                Ok(())=>result.items.push(i),
                Err(e)=>result.notes.push(format!("{} — {e}",i.source.display())),
            }
        }
        let _=tx.send(result);
    });
}

pub unsafe fn show(owner:HWND,o:Options) {
    if !o.auto_tour && !o.concert_folders {
        info_box(owner,"Enable tour or concert folders to preview a move. You can turn them off again afterwards.");
        return;
    }
    if app().state.jobs.iter().any(Job::running) {
        info_box(owner,"Pause downloads or wait for them to finish before organizing recordings.");
        return;
    }
    let a=app();
    let packages=a.state.packages.iter().map(|p|(p.clone(),a.sources.resolve(p).tour.to_owned())).collect();
    let busy=a.state.jobs.iter().filter(|j|!j.finished()).map(|j|j.name.to_lowercase()).collect();
    let (tx,rx)=mpsc::channel();
    let (w,h)=(d(760),d(460));
    let mut data=Box::new(DialogData::new(w,h));
    data.kind=DialogKind::Review(Box::new(Review{root:o.folder.clone(),receiver:rx,items:vec![],moving:false}));
    let dlg=match create_dialog(owner,"Review moves  ·  dmlive Checker",w,h,data) {
        Ok(d)=>d,Err(e)=>{error_box(owner,&e);return;}
    };
    let hwnd=dlg.hwnd;
    let inst=app().inst;
    resizable(hwnd,owner,w,h);
    let mut layout=Vec::new();
    for (id,text,y,bold) in [(HEAD,"Checking existing recordings…",13,true),
        (0,"Review the current and proposed paths below. ZIPs and extracted folders are counted separately.",40,false)] {
        let label=ctl::new_label(hwnd,inst,id as usize,text,bold,if bold {Fg::Ink} else {Fg::Muted},
            LabelBg::Surface,Align::Left,false,0);
        ctl::place(label,20,y,720,22,A_ACROSS,&mut layout);
    }
    let body=CreateWindowExW(0,util::wide("EDIT").as_ptr(),std::ptr::null(),
        WS_CHILD|WS_VISIBLE|WS_TABSTOP|WS_VSCROLL|WS_BORDER|(ES_READONLY|ES_MULTILINE|ES_AUTOVSCROLL) as u32,
        0,0,0,0,hwnd,report::BODY as usize as HMENU,inst,std::ptr::null());
    SendMessageW(body,WM_SETFONT,font(false) as usize,0);
    SendMessageW(body,EM_SETMARGINS,3,(d(10)|(d(10)<<16)) as LPARAM);
    apply_era_theme(body);
    ctl::place(body,20,77,720,319,A_FULL,&mut layout);
    (*dlg.data).path_edit=body;
    (*dlg.data).tab_order.push(body);
    for (id,text,x) in [(MOVE,"Move all…",484),(CLOSE,"Close",616)] {
        let b=ctl::new_button(hwnd,inst,id as usize,text,if id==MOVE {BtnKind::Primary} else {BtnKind::Normal},false);
        if id==MOVE {(*dlg.data).ok_button=b;ctl::set_enabled(b,false);} else {(*dlg.data).cancel_button=b;}
        ctl::place(b,x,412,124,28,A_BOTTOMRIGHT,&mut layout);
        (*dlg.data).tab_order.push(b);
    }
    proc::set_dialog_layout(hwnd,layout);
    apply_title_theme(hwnd);
    SetTimer(hwnd,TIMER,120,None);
    std::thread::spawn(move ||{let _=tx.send(plan(o,packages,busy));});
    run_modal(&dlg,(*dlg.data).cancel_button,false);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_is_read_only_and_moves_do_not_replace_files() {
        let root=std::env::temp_dir().join(util::guid_hex());
        let tour=root.join("01 Tour");
        fs::create_dir_all(&tour).unwrap();
        let mut o=Options{auto_tour:true,concert_folders:true,folder:root.to_string_lossy().into(),..Default::default()};
        o.tour_folders.insert("Tour".into(),"01 Tour".into());
        let pkg=Package{name:"test.zip".into(),title:format!("{}/Source 1",naming::EXAMPLES[0]),..Default::default()};
        let preview=||plan(o.clone(),vec![(pkg.clone(),"Tour".into())],HashSet::new());
        fs::write(root.join("test.zip"),b"zip").unwrap();
        fs::create_dir(root.join("test")).unwrap();
        let event=tour.join(naming::EXAMPLES[0]);
        let result=preview();
        assert_eq!(result.items.len(),2);
        assert!(!event.exists());
        fs::write(tour.join("test.zip"),b"other").unwrap();
        assert!(preview().items.is_empty());
        fs::remove_file(tour.join("test.zip")).unwrap();
        for item in &result.items {
            if item.folder {move_one(&o.folder,item).unwrap();continue;}
            fs::create_dir_all(&event).unwrap();
            fs::write(&item.target,b"existing").unwrap();
            assert!(move_one(&o.folder,item).is_err());
            assert_eq!(fs::read(&item.target).unwrap(),b"existing");
            fs::remove_file(&item.target).unwrap();
            move_one(&o.folder,item).unwrap();
        }
        assert!(event.join("test").is_dir());
        assert_eq!(fs::read(event.join("test.zip")).unwrap(),b"zip");
        assert!(preview().items.is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
