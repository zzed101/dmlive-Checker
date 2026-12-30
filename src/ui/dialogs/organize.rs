//! Review existing packages using the same routing and naming as new downloads.
use super::*;
use crate::state::{self,Job};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::{Arc, Mutex};
use crate::cancel::Cancel;
use std::os::windows::fs::MetadataExt;
use std::path::{Path,PathBuf};
use std::sync::mpsc::{self,Receiver};

pub const TIMER:usize = 952;
const MOVE:u32=953;
const SELECTED:u32=959;
const CLOSE:u32=954;
const HEAD:i32=955;
const NOTE:i32=956;
pub const LIST:u32=957;
const CONFIRM:i32=958;

pub unsafe fn notify(list:HWND,code:u32,lp:LPARAM)->LRESULT {
    if code==LVN_ITEMCHANGED {
        let n=&*(lp as *const NMLISTVIEW);
        let parent=GetParent(list);
        let button=GetDlgItem(parent,SELECTED as i32);
        if !button.is_null() && IsWindowEnabled(list)!=0 {
            let first=GetPropW(list,util::wide("FirstMove").as_ptr()) as usize;
            let any=SendMessageW(list,LVM_GETNEXTITEM,first.wrapping_sub(1),LVNI_SELECTED as LPARAM)>=0;
            ctl::set_enabled(button,any);
        }
        if n.uNewState & LVIS_SELECTED != 0 && n.uOldState & LVIS_SELECTED==0 {
            let mut cells=Vec::new();
            for col in 1..4 {
                let mut buf=vec![0u16;32768];
                let mut cell=LVITEMW::default();
                cell.pszText=buf.as_mut_ptr();
                cell.cchTextMax=buf.len() as i32;
                cell.iSubItem=col;
                SendMessageW(list,LVM_GETITEMTEXTW,n.iItem as usize,&mut cell as *mut _ as LPARAM);
                cells.push(util::from_wide(&buf));
            }
            let detail=GetDlgItem(GetParent(list),report::BODY as i32);
            let text=if cells[1].is_empty() {
                format!("Skipped    {}\r\nReason     {}",cells[0],cells[2])
            } else {
                let current=if cells[1]=="Recording folder" {PathBuf::new()} else {PathBuf::from(&cells[1])};
                if !GetPropW(list,util::wide("ExtractReview").as_ptr()).is_null() {
                    let info=format!("ZIP       {}\r\nFolder   {}",current.join(&cells[0]).display(),current.join(&cells[2]).display());
                    SetWindowTextW(detail,util::wide(&info).as_ptr());
                    return 0;
                }
                let dest=match cells[2].strip_prefix("+  ") {
                    Some(child)=>current.join(child),None=>PathBuf::from(&cells[2])
                };
                format!("From     {}\r\nTo          {}",current.join(&cells[0]).display(),dest.join(&cells[0]).display())
            };
            SetWindowTextW(detail,util::wide(&text).as_ptr());
        }
    }
    if code==NM_CUSTOMDRAW {
        let nm=&mut *(lp as *mut NMLVCUSTOMDRAW);
        if nm.nmcd.dwDrawStage==CDDS_PREPAINT {
            ctl::begin_list_paint(list);
            return CDRF_NOTIFYITEMDRAW as LRESULT;
        }
        if nm.nmcd.dwDrawStage==CDDS_ITEMPREPAINT {
            let row=nm.nmcd.dwItemSpec;
            let selected=SendMessageW(list,LVM_GETITEMSTATE,row,LVIS_SELECTED as LPARAM)!=0;
            let p=pal();
            let bg=if selected {p.select} else if row%2==0 {p.paper} else {p.alternate};
            let mut rect=ctl::list_item_rect(list,row as i32);
            rect.left=0;
            rect.right=box_of(list).right;
            fill_rect(nm.nmcd.hdc,&rect,bg);
            let mut buf=[0u16;1024];
            for slot in 0..4 {
                let mut rc=ctl::list_cell_rect(list,rect,slot);
                rc.left+=d(5);rc.right-=d(5);
                if rc.left>=rc.right || rc.right<=0 || rc.left>=rect.right {continue;}
                let mut cell=LVITEMW::default();
                cell.pszText=buf.as_mut_ptr();
                cell.cchTextMax=buf.len() as i32;
                cell.iSubItem=slot as i32;
                let len=SendMessageW(list,LVM_GETITEMTEXTW,row,&mut cell as *mut _ as LPARAM);
                let text=String::from_utf16_lossy(&buf[..len.max(0) as usize]);
                let color=if selected {p.ink} else if slot==0 && text=="Skipped" {p.amber}
                    else if slot==2 {p.muted} else if slot==3 && text.starts_with("+  ") {p.green} else {p.ink};
                draw_text(nm.nmcd.hdc,&text,rc,color,false,Align::Left,true);
            }
            return CDRF_SKIPDEFAULT as LRESULT;
        }
    }
    0
}

#[derive(Debug)]
struct Item {
    source:PathBuf,
    target:PathBuf,
    name:String,
    concert:bool,
    stamp:(u64,u64,u64),
    folder:bool,
    inferred:bool,
}

fn stamp(meta:&fs::Metadata)->(u64,u64,u64) {
    // Enumeration can report 0 for a directory whose direct query returns
    // an allocation size (e.g. 4096 on a network share).
    (meta.creation_time(),meta.last_write_time(),if meta.is_dir(){0}else{meta.file_size()})
}

#[derive(Default)]
struct Plan {
    items:Vec<Item>,
    deferred:Vec<Item>,
    notes:Vec<String>,
}

fn key(p:&Path)->String {p.to_string_lossy().to_lowercase()}

// Only package-like names qualify. A bare date or a concert folder is never a release.
fn show_key(stem:&str)->Option<&str> {
    let n=stem.bytes().take_while(u8::is_ascii_alphabetic).count();
    if !(2..=10).contains(&n) || !links::wiki_date(stem.as_bytes().get(n..n+10)?) {return None;}
    let rest=stem.get(n+10..)?.strip_prefix('.')?;
    (rest.split('.').filter(|s|!s.is_empty()).count()>=2).then_some(&stem[..n+10])
}

fn plan(o:Options,packages:Vec<(Package,String)>,busy:HashSet<String>)->Plan {
    let mut plan=Plan::default();
    let mut wanted=HashMap::new();
    let root=PathBuf::from(&o.folder);
    let mut shows:HashMap<String,HashSet<(String,String)>>=HashMap::new();
    for (p,tour) in packages {
        if !links::file_name_ok(&p.name) || !p.name.to_lowercase().ends_with(".zip") {continue;}
        let stem=links::stem_of(&p.name);
        let event=tours::concert_folder(&p);
        if let (Some(k),Some(title))=(show_key(&stem.to_lowercase()),event.as_ref()) {
            if !k[k.len()-10..].contains('x') && title.starts_with(&k[k.len()-10..]) {
                shows.entry(k.into()).or_default().insert((tour.clone(),title.clone()));
            }
        }
        let event=event.filter(|_|o.concert_folders);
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
            let fallback;
            let exact=wanted.get(&(lower.clone(),folder));
            let (name,tour,event)=if let Some(spec)=exact {spec} else {
                let stem=if folder {Some(lower.as_str())} else {lower.strip_suffix(".zip")};
                let Some(k)=stem.and_then(show_key) else {
                    if folder {stack.push(source);}
                    continue;
                };
                let Some(matches)=shows.get(k) else {
                    let reason=if k[k.len()-10..].contains('x') {"Incomplete date. Check the concert manually."}
                        else {"No matching artist and date in the catalog."};
                    plan.notes.push(format!("{} - {reason}",source.display()));
                    continue;
                };
                if matches.len()!=1 {
                    plan.notes.push(format!("{file} - Several concerts or tours match {k}"));
                    continue;
                }
                let (tour,title)=matches.iter().next().unwrap();
                fallback=(if folder {format!("{lower}.zip")} else {lower.clone()},tour.clone(),o.concert_folders.then(||title.clone()));
                &fallback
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
            if o.auto_tour && dest==root && dir!=root {
                if o.concert_folders && event.is_some() {
                    let rendered=naming::render(&o.concert_pattern,event.as_ref().unwrap()).ok();
                    if rendered.as_deref()==dir.file_name().and_then(|v|v.to_str()) {continue;}
                }
                plan.notes.push(format!("{file} - Assign a folder for {tour} first"));
                continue;
            }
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
            plan.items.push(Item{source,target,name:name.clone(),concert:event.is_some(),stamp:stamp(&meta),folder,inferred:exact.is_none()});
        }
    }
    plan.items.retain(|i|!ambiguous.contains(&i.name));
    plan.items.sort_by(|a,b|a.target.cmp(&b.target));
    plan.notes.sort();
    plan
}

fn validate_source(root:&str,item:&Item)->Result<(),String> {
    let parent=item.source.parent().ok_or("Missing source parent")?;
    let rel=parent.strip_prefix(root).map_err(|_|"Outside collection")?;
    if !rel.as_os_str().is_empty() {state::tour_destination(root,rel)?;}
    let meta=fs::symlink_metadata(&item.source).map_err(|e|e.to_string())?;
    if util::is_reparse(meta.file_attributes()) || meta.is_dir()!=item.folder {
        return Err("The item is now a link or has changed type. Check it in Explorer.".into());
    }
    let current=stamp(&meta);
    if current!=item.stamp {
        let reason=if current.0!=item.stamp.0 {"Creation time changed"}
            else if current.2!=item.stamp.2 {"ZIP size changed"} else {"Last modified time changed"};
        return Err(format!("{reason}. Close any apps editing this item and review again."));
    }
    Ok(())
}

fn move_one(root:&str,item:&Item)->Result<(),String> {
    validate_source(root,item)?;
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

fn zip_plan(root:&str,busy:HashSet<String>) -> Plan {
    let mut result=Plan::default();
    let mut dirs=vec![PathBuf::from(root)];
    while let Some(dir)=dirs.pop() {
        let entries=match fs::read_dir(&dir) {
            Ok(it)=>it,
            Err(e)=>{result.notes.push(format!("{} — {e}",dir.display()));continue;}
        };
        for entry in entries {
            let entry=match entry {Ok(e)=>e,Err(e)=>{result.notes.push(e.to_string());continue;}};
            let source=entry.path();
            let Some(name)=entry.file_name().to_str().map(str::to_owned) else {continue};
            let meta=match entry.metadata() {
                Ok(m)=>m,Err(e)=>{result.notes.push(format!("{} — {e}",source.display()));continue;}
            };
            if util::is_reparse(meta.file_attributes()) {continue;}
            let lower=name.to_lowercase();
            if meta.is_dir() {
                if !(lower.starts_with(".dmlive-") && lower.ends_with(".work")) {dirs.push(source);}
                continue;
            }
            if !meta.is_file() || !links::appears_zip(&name) {continue;}
            let stem=links::stem_of(&name);
            let target=dir.join(&stem);
            if !links::file_name_ok(&stem) || stem.is_empty() || meta.len()==0 {
                result.notes.push(format!("{} — Empty ZIP or invalid folder name",source.display()));
            } else if busy.contains(&key(&source)) {
                result.notes.push(format!("{} — Already in the download queue",source.display()));
            } else if !matches!(fs::symlink_metadata(&target),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
                continue;
            } else {
                result.items.push(Item{source,target,name,stamp:stamp(&meta),folder:false,concert:false,inferred:false});
            }
        }
    }
    result.items.sort_by(|a,b|a.source.cmp(&b.source));
    result
}

fn unpack_one(root:&str,item:&Item,delete:bool,progress:&mut dyn FnMut(&str,u32,u32))->Result<(),String> {
    validate_source(root,item)?;
    let work=item.source.parent().unwrap().join(format!(".dmlive-{}.work",util::guid_hex()));
    fs::create_dir(&work).map_err(|e|e.to_string())?;
    let result=crate::archive::extract_reviewed(&item.source,&item.target,&work,&Cancel::new(),
        progress,delete,Some(item.stamp)).map_err(|e|e.message());
    let _=fs::remove_dir(&work);
    result
}

pub struct Review {
    extract:bool,
    delete:bool,
    stop:Arc<Cancel>,
    progress:Arc<Mutex<String>>,
    root:String,
    receiver:Receiver<Plan>,
    items:Vec<Item>,
    pub moving:bool,
    notes:Vec<String>,
}

pub unsafe fn tick(hwnd:HWND) {
    let ptr=GetWindowLongPtrW(hwnd,GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() {return;}
    let DialogKind::Review(ref mut r)=(*ptr).kind else {return;};
    if r.extract && r.moving {
        if let Ok(mut text)=r.progress.try_lock() {
            if !text.is_empty() {
                ctl::label_set_text(GetDlgItem(hwnd,HEAD),&text);
                text.clear();
            }
        }
    }
    let mut plan=match r.receiver.try_recv() {
        Ok(p)=>p,
        Err(mpsc::TryRecvError::Empty)=>return,
        Err(_)=>Plan{deferred:vec![],items:vec![],notes:vec!["The worker stopped unexpectedly. Rescan the collection.".into()]},
    };
    KillTimer(hwnd,TIMER);
    let relative = |p:&Path| p.strip_prefix(&r.root).unwrap_or(p).display().to_string();
    let list=GetDlgItem(hwnd,LIST as i32);
    SendMessageW(list,WM_SETREDRAW,0,0);
    ctl::list_clear(list);
    let finished=r.moving;
    let issues=plan.notes.len();
    let stopped = !plan.deferred.is_empty();
    r.items.append(&mut plan.deferred);
    if r.extract {ctl::button_label((*ptr).cancel_button,"Close");}
    let pending=if finished {&r.items} else {&plan.items};
    SetPropW(list,util::wide("FirstMove").as_ptr(),issues as _);
    ctl::set_enabled(list,true);
    for note in &plan.notes {
        let (file,reason)=note.rsplit_once(" — ").unwrap_or(("",note));
        let short=relative(Path::new(file));
        ctl::list_add_row(list,&["Skipped",&short,"",reason]);
    }
    SetWindowTextW((*ptr).path_edit,util::wide("").as_ptr());
    for i in pending {
        let from=i.source.parent().unwrap();
        let to=i.target.parent().unwrap();
        let current=relative(from);
        let target=if r.extract {i.target.file_name().unwrap().to_string_lossy().into_owned()} else {match to.strip_prefix(from) {
            Ok(child) if from!=Path::new(&r.root)=>format!("+  {}",child.display()),
            _=>relative(to)
        }};
        let kind=if i.folder {"Folder"} else {"ZIP"};
        ctl::list_add_row(list,&[if i.inferred {"By date"} else {kind},&i.source.file_name().unwrap().to_string_lossy(),
            if current.is_empty() {"Recording folder"} else {&current},&target]);
    }
    SendMessageW(list,WM_SETREDRAW,1,0);
    ctl::redraw_columns(list);
    let remaining=pending.len();
    let selected=GetDlgItem(hwnd,SELECTED as i32);
    ctl::set_enabled(selected,false);
    if !finished && remaining>0 {ctl::list_select_only(list,issues as i32);}
    if finished && !r.extract && remaining==0 && issues==0 {
        SetWindowTextW((*ptr).path_edit,util::wide("All listed items moved successfully. No moves remaining.").as_ptr());
    }
    for button in [selected,(*ptr).ok_button] {
        ShowWindow(button,if remaining==0 {SW_HIDE} else {SW_SHOW});
    }
    let note=if r.extract {
        if remaining==0 {"No pending ZIPs. Existing destination folders are skipped."}
        else if r.delete {"All collection folders included. Originals will be deleted only after verification."}
        else {"All collection folders included. Originals will be kept. Use Ctrl or Shift to select rows."}
    } else if remaining>0 {
        if pending.iter().any(|i|i.inferred) {"Ctrl or Shift selects multiple rows. Check matches marked By date before moving."}
        else {"Use Ctrl or Shift to select multiple rows. A + marks a subfolder inside the current folder."}
    } else if issues>0 {"Only skipped items remain. Resolve the issues, then reopen Review moves."}
    else if finished {"All moves completed. Your collection is being rescanned."}
    else {"No eligible items to move. Check your folder assignments."};
    ctl::label_set_text(GetDlgItem(hwnd,NOTE),note);
    let count=plan.items.len();
    let noun=if count==1 {"item"} else {"items"};
    let issue=if issues==1 {"issue"} else {"issues"};
    r.notes=plan.notes;
    let heading=if r.moving {
        r.moving=false;
        for i in &plan.items {
            if r.extract {continue;}
            for j in &mut app().state.jobs {
                if j.finished() && j.name.eq_ignore_ascii_case(&i.name) && key(Path::new(&j.root))==key(i.source.parent().unwrap()) {
                    j.root=i.target.parent().unwrap().to_string_lossy().into_owned();
                    j.collection=Some(r.root.clone());
                    j.concert=i.concert;
                }
            }

        }
        if !r.extract {app().save();}
        app().scan(false);
        let action=if r.extract {"Extracted"} else {"Moved"};
        let done=if r.extract && !stopped {"Selection 100%    ·    "} else {""};
        format!("{done}{action} {count} {noun}   ·   {remaining} remaining   ·   {issues} {issue}")
    } else {
        r.items=plan.items;
        let action=if r.extract {"extract"} else {"move"};
        format!("{count} {noun} to {action}   ·   {issues} {issue}")
    };
    ctl::label_set_text(GetDlgItem(hwnd,HEAD),&format!("{heading}     ·     {}",r.root));
    ctl::set_enabled((*ptr).ok_button,!r.items.is_empty());
    ctl::set_enabled((*ptr).cancel_button,true);
    if finished {SetFocus((*ptr).cancel_button);}

}

pub unsafe fn command(ptr:*mut DialogData,id:u32) {
    let hwnd=(*ptr).hwnd;
    let DialogKind::Review(ref mut r)=(*ptr).kind else {return;};
    if r.moving {
        if r.extract && id==CLOSE {
            r.stop.cancel();
            ctl::button_label((*ptr).cancel_button,"Stopping…");
            ctl::set_enabled((*ptr).cancel_button,false);
        }
        return;
    }
    if id==CLOSE {close_dialog(hwnd);return;}
    if !matches!(id,MOVE|SELECTED) || r.items.is_empty() {return;}
    let list=GetDlgItem(hwnd,LIST as i32);
    let indices:HashSet<usize>=if id==MOVE {(0..r.items.len()).collect()} else {
        ctl::list_selected(list).into_iter().filter_map(|row|row.checked_sub(r.notes.len()))
            .filter(|&n|n<r.items.len()).collect()
    };
    let count=indices.len();
    if count==0 {return;}
    let inferred=indices.iter().filter(|&&n|r.items[n].inferred).count();
    let (w,h)=(d(460),d(170));
    let mut data=Box::new(DialogData::new(w,h));
    data.kind=DialogKind::ConfirmMove(false);
    let Ok(dlg)=create_dialog(hwnd,if r.extract {"Confirm extraction"} else {"Confirm move"},w,h,data) else {error_box(hwnd,"Could not open confirmation.");return;};
    let mut layout=Vec::new();
    let noun=if count==1 {"item"} else {"items"};
    let head=if id==SELECTED {format!("Move {count} selected {noun}?")} else {format!("Move all {count} listed {noun}?")};
    let detail=if inferred==0 {"Existing files will never be replaced.".into()} else {format!("Matched by artist and date only: {inferred}. No files will be replaced.")};
    let head=if r.extract {format!("Extract {count} {} {}?",if id==SELECTED {"selected"} else {"listed"}, if count==1 {"ZIP"} else {"ZIPs"})} else {head};
    let detail=if r.extract {"Each ZIP gets a folder beside it. Existing files are skipped.".into()} else {detail};
    let notice=if !r.extract {"Canceling Settings will not undo these moves."}
        else if r.delete {"Delete each ZIP after verifying every extracted file."}
        else {"The original ZIPs will be kept."};
    for (text,y,bold) in [(head.as_str(),16,true),(detail.as_str(),48,false),(notice,72,r.delete)] {
        let label=ctl::new_label(dlg.hwnd,app().inst,0,text,bold,Fg::Ink,LabelBg::Surface,Align::Left,false,0);
        ctl::place(label,20,y,420,22,A_DEFAULT,&mut layout);
    }
    for (id,text,x) in [(CONFIRM,if r.extract {"Extract"} else {"Move"},192),(CLOSE as i32,"Cancel",320)] {
        let b=ctl::new_button(dlg.hwnd,app().inst,id as usize,text,if id==CONFIRM {BtnKind::Primary} else {BtnKind::Normal},false);
        if id==CONFIRM {(*dlg.data).ok_button=b;} else {(*dlg.data).cancel_button=b;}
        ctl::place(b,x,122,120,28,A_DEFAULT,&mut layout);
        (*dlg.data).tab_order.push(b);
    }
    proc::set_dialog_layout(dlg.hwnd,layout);
    apply_title_theme(dlg.hwnd);
    proc::position_dialog(dlg.hwnd,hwnd,w,h);
    run_modal(&dlg,(*dlg.data).cancel_button,false);
    if !matches!((*dlg.data).kind,DialogKind::ConfirmMove(true)) {return;}
    drop(dlg);
    if !r.extract && app().state.jobs.iter().any(Job::running) {error_box(hwnd,"Pause downloads and try again.");return;}
    let notes=std::mem::take(&mut r.notes);
    let mut items=Vec::with_capacity(count);
    for (index,item) in std::mem::take(&mut r.items).into_iter().enumerate() {
        if indices.contains(&index) {items.push(item);} else {r.items.push(item);}
    }
    ctl::set_enabled(list,false);
    ctl::set_enabled(GetDlgItem(hwnd,SELECTED as i32),false);
    let root=r.root.clone();
    let (tx,rx)=mpsc::channel();
    r.receiver=rx;
    r.moving=true;
    ctl::label_set_text(GetDlgItem(hwnd,HEAD),"Moving recordings…");
    ctl::set_enabled((*ptr).ok_button,false);
    ctl::set_enabled((*ptr).cancel_button,r.extract);
    let extract=r.extract;
    let delete=r.delete;
    let progress=r.progress.clone();
    r.stop=Arc::new(Cancel::new());
    let stop=r.stop.clone();
    if extract {
        ctl::button_label((*ptr).cancel_button,"Stop after ZIP");
        ctl::label_set_text(GetDlgItem(hwnd,HEAD),"Extracting ZIPs…");
    }
    SetTimer(hwnd,TIMER,120,None);
    std::thread::spawn(move || {
        let mut result=Plan{notes,..Default::default()};
        for (index,i) in items.into_iter().enumerate() {
            if stop.is_cancelled() {result.deferred.push(i);continue;}
            let outcome=if extract {
                unpack_one(&root,&i,delete,&mut |msg,file,zip| {
                    let selection = ((index as u64 * 100 + zip as u64) / count as u64).min(99);
                    if let Ok(mut p)=progress.lock() {
                        *p=format!("Selection {selection}%    ·    ZIP {} of {count}  {zip}%    ·    File {file}%    ·    {msg}    ·    {}", index+1,i.name);
                    }
                })
            } else {move_one(&root,&i)};
            match outcome {
                Ok(())=>result.items.push(i),
                Err(e)=>result.notes.push(format!("{} — {e}",i.source.display())),
            }
        }
        let _=tx.send(result);
    });
}

pub unsafe fn show(owner:HWND,o:Options) { review(owner,o,false); }
thread_local! {
    static BULK: std::cell::RefCell<Option<NativeDialog>> = const { std::cell::RefCell::new(None) };
}

pub fn window() -> HWND {
    BULK.with(|b| b.borrow().as_ref().map_or(std::ptr::null_mut(), |d| d.hwnd))
}

pub unsafe fn release(hwnd: HWND) {
    if window() == hwnd {
        let dialog = BULK.with(|b| b.take());
        drop(dialog);
    }
}

pub unsafe fn busy() -> bool {
    let hwnd = window();
    if hwnd.is_null() { return false; }
    if IsWindowEnabled(hwnd)==0 { return true; }
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogData;
    !p.is_null() && matches!(&(*p).kind, DialogKind::Review(r) if r.moving)
}

pub unsafe fn extract(owner: HWND, o: Options) {
    let hwnd = window();
    if !hwnd.is_null() {
        if IsIconic(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); }
        SetForegroundWindow(hwnd);
        return;
    }
    if !Path::new(&o.folder).is_dir() {
        error_box(owner, "Check the recording folder in Settings. If it is on an external drive, connect the drive and try again.");
        return;
    }
    review(owner, o, true);
}

unsafe fn review(owner:HWND,o:Options,extract:bool) {
    if !extract && !o.auto_tour && !o.concert_folders {
        info_box(owner,"Enable tour or concert folders to preview a move. You can turn them off again afterwards.");
        return;
    }
    if !extract && app().state.jobs.iter().any(Job::running) {
        info_box(owner,"Pause downloads or wait for them to finish before organizing recordings.");
        return;
    }
    let a=app();
    let packages=a.state.packages.iter().filter(|_|!extract).map(|p|(p.clone(),a.sources.resolve(p).tour.to_owned())).collect();
    let busy=a.state.jobs.iter().filter(|j|!j.finished())
        .map(|j|if extract {key(&j.target())} else {j.name.to_lowercase()}).collect();
    let (tx,rx)=mpsc::channel();
    let (w,h)=(d(980),d(560));
    let mut data=Box::new(DialogData::new(w,h));
    data.kind=DialogKind::Review(Box::new(Review{extract,delete:extract && o.extract && o.delete_zip,stop:Arc::new(Cancel::new()),progress:Default::default(),root:o.folder.clone(),receiver:rx,items:vec![],moving:false,notes:vec![]}));
    let dlg=match create_dialog(owner,if extract {"Find and extract ZIPs  ·  dmlive Checker"} else {"Review moves  ·  dmlive Checker"},w,h,data) {
        Ok(d)=>d,Err(e)=>{error_box(owner,&e);return;}
    };
    let hwnd=dlg.hwnd;
    let inst=app().inst;
    resizable(hwnd,owner,w,h);
    let mut layout=Vec::new();
    for (id,text,y,bold) in [(HEAD,"Checking existing recordings…",13,true),
        (NOTE,"Looking for ZIPs and extracted folders…",40,false)] {
        let label=ctl::new_label(hwnd,inst,id as usize,text,bold,if bold {Fg::Ink} else {Fg::Muted},
            LabelBg::Surface,Align::Left,false,0);
        ctl::place(label,20,y,940,22,A_ACROSS,&mut layout);
    }
    let list=ctl::new_fastlist(hwnd,inst,LIST as usize,ctl::ListKind::Review,
        &[("Type",86),("Recording",300),("Current folder",220),(if extract {"Extracted folder / reason"} else {"Destination / reason"},310)]);
    if extract {SetPropW(list,util::wide("ExtractReview").as_ptr(),1usize as _);}
    ctl::place(list,20,73,940,345,A_FULL,&mut layout);
    (*dlg.data).tab_order.push(list);
    let body=CreateWindowExW(0,util::wide("EDIT").as_ptr(),std::ptr::null(),
        WS_CHILD|WS_VISIBLE|WS_TABSTOP|WS_VSCROLL|WS_BORDER|(ES_READONLY|ES_MULTILINE|ES_AUTOVSCROLL) as u32,
        0,0,0,0,hwnd,report::BODY as usize as HMENU,inst,std::ptr::null());
    SendMessageW(body,WM_SETFONT,font(false) as usize,0);
    SendMessageW(body,EM_SETMARGINS,3,(d(10)|(d(10)<<16)) as LPARAM);
    apply_era_theme(body);
    ctl::place(body,20,428,940,70,A_BOTTOM|AR,&mut layout);
    (*dlg.data).path_edit=body;
    (*dlg.data).tab_order.push(body);
    for (id,text,x) in [(SELECTED,if extract {"Extract selected…"} else {"Move selected…"},572),(MOVE,if extract {"Extract all…"} else {"Move all…"},704),(CLOSE,"Close",836)] {
        let b=ctl::new_button(hwnd,inst,id as usize,text,if id==SELECTED {BtnKind::Primary} else {BtnKind::Normal},false);
        if id==SELECTED {ctl::set_enabled(b,false);} else if id==MOVE {(*dlg.data).ok_button=b;ctl::set_enabled(b,false);} else {(*dlg.data).cancel_button=b;}
        ctl::place(b,x,512,124,28,A_BOTTOMRIGHT,&mut layout);
        (*dlg.data).tab_order.push(b);
    }
    proc::set_dialog_layout(hwnd,layout);
    apply_title_theme(hwnd);
    SetTimer(hwnd,TIMER,120,None);
    std::thread::spawn(move ||{let _=tx.send(if extract {zip_plan(&o.folder,busy)} else {plan(o,packages,busy)});});
    if extract {
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0);
        SetWindowLongW(hwnd, GWL_STYLE, GetWindowLongW(hwnd,GWL_STYLE) | WS_MINIMIZEBOX as i32);
        BULK.with(|b| b.replace(Some(dlg)));
        ShowWindow(hwnd, SW_SHOW);
        SetFocus(list);
    } else {
        run_modal(&dlg,list,false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directory_allocation_is_ignored_but_zip_length_is_checked() {
        let root=std::env::temp_dir().join(util::guid_hex());
        fs::create_dir(&root).unwrap();
        let file=root.join("one.zip");
        fs::write(&file,b"data").unwrap();
        assert_eq!(stamp(&fs::symlink_metadata(&root).unwrap()).2,0);
        assert_eq!(stamp(&fs::symlink_metadata(&file).unwrap()).2,4);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_names_require_a_unique_show() {
        let root=std::env::temp_dir().join(util::guid_hex());
        fs::create_dir(&root).unwrap();
        let o=Options{concert_folders:true,folder:root.to_string_lossy().into(),..Default::default()};
        let pkg=Package{name:"dm1993-07-31.aud.PhongNG.1.RevA.flac1644.zip".into(),title:"1993-07-31 Crystal Palace, London, UK/Source 3".into(),..Default::default()};
        for f in ["dm1993-07-31.aud.PhongNG.1.flac1644","dm1993-07-31.fm.rework.RevA.flac1644 (re-transfer)","1993-07-31 London"] {fs::create_dir(root.join(f)).unwrap();}
        let mut catalog=vec![(pkg.clone(),"Tour".into())];
        let first=plan(o.clone(),catalog.clone(),HashSet::new());
        assert_eq!(first.items.len(),2);
        assert!(first.items.iter().all(|i|i.inferred));
        catalog.push((Package{title:"1993-07-31 Elsewhere, UK/Source 1".into(),name:"dm1993-07-31.aud.other.zip".into(),..pkg},"Tour".into()));
        let ambiguous=plan(o,catalog,HashSet::new());
        assert!(ambiguous.items.is_empty());
        assert_eq!(ambiguous.notes.len(),2);
        fs::remove_dir_all(root).unwrap();
    }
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
