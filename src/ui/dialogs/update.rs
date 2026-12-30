//! Stable GitHub releases. No download until the user chooses Update.
use super::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const REPO: &str = "https://github.com/zzed101/dmlive-Checker";
const DAY: u32 = 86_400_000;
const UPDATE: u32 = 960;
const SKIP: u32 = 961;
const LATER: u32 = 962;
static BUSY: AtomicBool = AtomicBool::new(false);
thread_local! {
    static PENDING: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

fn version(s: &str) -> Option<[u32;3]> {
    let parts = s.split('.').map(|s| {
        if s.is_empty() || (s.starts_with('0') && s.len() > 1) || !s.bytes().all(|b| b.is_ascii_digit()) { None }
        else { s.parse().ok() }
    }).collect::<Option<Vec<_>>>()?;
    parts.try_into().ok()
}

fn newer(location: &str, current: &str) -> Result<Option<String>,String> {
    let tag = location.strip_prefix(&format!("{REPO}/releases/tag/v")).ok_or("Unexpected release address.")?;
    Ok((version(tag).ok_or("Unexpected release tag.")? > version(current).ok_or("Invalid installed version.")?).then(||tag.to_owned()))
}

async fn latest() -> Result<Option<String>,String> {
    let reply = net::wiki_client().get(format!("{REPO}/releases/latest"))
        .timeout(Duration::from_secs(20)).send().await.map_err(|e|e.to_string())?;
    if !reply.status().is_redirection() {
        return Err(format!("GitHub did not return a stable release ({}).",reply.status()));
    }
    let url = reply.headers().get("location").and_then(|v|v.to_str().ok()).ok_or("Missing release address.")?;
    newer(url,crate::state::VERSION)
}

async fn asset(v:&str, name:&str, limit:usize) -> Result<Vec<u8>,String> {
    let url = format!("{REPO}/releases/download/v{v}/{name}");
    let mut res = net::download_client().get(url).send().await.map_err(|e|e.to_string())?;
    if res.status().is_redirection() {
        let link = res.headers().get("location").and_then(|v|v.to_str().ok())
            .and_then(|s|url::Url::parse(s).ok()).ok_or("Invalid download address.")?;
        if link.scheme()!="https" || link.host_str()!=Some("release-assets.githubusercontent.com") ||
            link.port().is_some() || !link.username().is_empty() || link.password().is_some() {
            return Err("Unexpected GitHub download host.".into());
        }
        res = net::download_client().get(link).send().await.map_err(|_|"Cannot reach the GitHub download server.")?;
    }
    if res.status()!=reqwest::StatusCode::OK {return Err(format!("Cannot download {name} ({}).",res.status()));}
    let mut bytes=Vec::new();
    while let Some(chunk)=res.chunk().await.map_err(|_|"Download interrupted.")? {
        if bytes.len()+chunk.len()>limit {return Err("Unexpected download size.".into());}
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn verified(sums:&[u8],name:&str,bytes:&[u8])->bool {
    use ring::digest::{digest,SHA256};
    let hash:String=digest(&SHA256,bytes).as_ref().iter().map(|b|format!("{b:02x}")).collect();
    let expected=format!("{hash}  {name}");
    !bytes.is_empty() && std::str::from_utf8(sums).is_ok_and(|s|s.lines().any(|line|line==expected))
}

async fn download(v:&str)->Result<PathBuf,String> {
    use std::io::Write;
    let arch = if cfg!(target_arch="x86") {"x86"} else if cfg!(target_arch="aarch64") {"arm64"} else {"x64"};
    let name=format!("dmlive-Checker-{v}-Windows-{arch}.msi");
    let sums=asset(v,"SHA256SUMS.txt",16*1024).await?;
    let bytes=asset(v,&name,100*1024*1024).await?;
    if !verified(&sums,&name,&bytes) {return Err("The installer checksum does not match the release.".into());}
    let dir=std::env::temp_dir().join(format!("dmlive-{}",util::guid_hex()));
    std::fs::create_dir(&dir).map_err(|e|e.to_string())?;
    let path=dir.join(name);
    let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&path).map_err(|e|e.to_string())?;
    f.write_all(&bytes).and_then(|_|f.sync_all()).map_err(|e|e.to_string())?;
    Ok(path)
}

pub unsafe fn automatic(hwnd:HWND) {
    if app().editing || modal_active() { SetTimer(hwnd,TIMER_UPDATE,60_000,None); return; }
    SetTimer(hwnd,TIMER_UPDATE,DAY,None);
    if app().state.settings.auto_update && !app().quitting {check(false);}
}

pub fn check(manual:bool) {
    if BUSY.swap(true,Ordering::SeqCst) {
        if manual {info_box(app().hwnd,"An update check or download is already in progress.");}
        return;
    }
    if manual {unsafe {
        let b=GetDlgItem(CURRENT.with(Cell::get),ID_UPDATE as i32);
        ctl::button_label(b,"Checking…");
        ctl::set_enabled(b,false);
    }}
    std::thread::spawn(move ||post_event(UiEvent::Update(manual,net::block_on(latest()))));
}

pub unsafe fn choose(ptr:*mut DialogData,id:u32) {
    if matches!(id,UPDATE|SKIP|LATER) {
        (*ptr).pattern=Some(id.to_string());
        close_dialog((*ptr).hwnd);
    }
}

unsafe fn prompt(owner:HWND,v:&str)->u32 {
    let (w,h)=(d(468),d(166));
    let dlg=match create_dialog(owner,"Software update",w,h,Box::new(DialogData::new(w,h))) {
        Ok(d)=>d,Err(e)=>{error_box(owner,&e);return LATER;}
    };
    let hwnd=dlg.hwnd;
    (*dlg.data).kind=DialogKind::Update;
    let mut layout=Vec::new();
    let head=format!("dmlive Checker {v} is available");
    for (text,y,bold) in [(head.as_str(),14,true),("Download the installer from GitHub and check its checksum.",45,false),
        ("You’ll be asked before the app closes for installation.",67,false)] {
        let l=ctl::new_label(hwnd,app().inst,0,text,bold,Fg::Ink,LabelBg::Surface,Align::Left,false,0);
        ctl::place(l,20,y,428,22,A_DEFAULT,&mut layout);
    }
    let mut focus=std::ptr::null_mut();
    for (id,text,x) in [(UPDATE,"Update",20),(SKIP,"Skip this version",165),(LATER,"Later",310)] {
        let b=ctl::new_button(hwnd,app().inst,id as usize,text,if id==UPDATE {BtnKind::Primary} else {BtnKind::Normal},false);
        if id==LATER {focus=b;}
        ctl::place(b,x,116,137,28,A_DEFAULT,&mut layout);
        (*dlg.data).tab_order.push(b);
    }
    proc::set_dialog_layout(hwnd,layout);
    apply_title_theme(hwnd);
    proc::position_dialog(hwnd,owner,w,h);
    run_modal(&dlg,focus,false);
    (*dlg.data).pattern.as_ref().and_then(|s|s.parse().ok()).unwrap_or(LATER)
}

pub fn result(manual:bool,result:Result<Option<String>,String>) {
    BUSY.store(false,Ordering::SeqCst);
    if app().quitting {return;}
    let hwnd=app().hwnd;
    if manual {unsafe {
        let mut h=CURRENT.with(Cell::get);
        while !h.is_null() && h!=hwnd {
            let b=GetDlgItem(h,ID_UPDATE as i32);
            if !b.is_null() {ctl::button_label(b,"Check for updates");ctl::set_enabled(b,true);break;}
            h=GetWindow(h,GW_OWNER);
        }
    }}
    let v=match result {
        Err(e)=>{if manual {error_box(hwnd,&e);}return;}
        Ok(None)=>{if manual {info_box(hwnd,"You have the latest version of dmlive Checker.");}return;}
        Ok(Some(v))=>v
    };
    if !manual {
        if !app().state.settings.auto_update || v==app().state.settings.skipped_version {return;}
        if modal_active() || app().editing {unsafe {SetTimer(hwnd,TIMER_UPDATE,60_000,None);}return;}
    }
    let answer=unsafe {prompt(message_owner(hwnd),&v)};
    if answer==SKIP {
        app().state.settings.skipped_version=v;
        if app().state.configured {app().save();}
    } else if answer==UPDATE {
        BUSY.store(true,Ordering::SeqCst);
        std::thread::spawn(move ||post_event(UiEvent::Installer(net::block_on(download(&v)))));
    }
}

pub fn ready(result:Result<PathBuf,String>) {
    BUSY.store(false,Ordering::SeqCst);
    match result {
        Ok(path)=>{
            PENDING.with(|p|p.replace(Some(path)));
            if modal_active() {info_box(app().hwnd,"Installer verified. Close Settings to continue with the update.");}
            unsafe {SetTimer(app().hwnd,TIMER_INSTALL,500,None);}
        }
        Err(e)=>error_box(app().hwnd,&format!("Update failed. {e}\nYou can also download the installer from GitHub."))
    }
}

pub unsafe fn install(hwnd:HWND) {
    if modal_active() || organize::busy() || app().editing || app().quitting {return;}
    KillTimer(hwnd,TIMER_INSTALL);
    let Some(path)=PENDING.with(|p|p.take()) else {return;};
    if !confirm(hwnd,"Close dmlive Checker and start the verified installer? Active downloads will pause.") {
        let _=std::fs::remove_file(&path);
        if let Some(dir)=path.parent() {let _=std::fs::remove_dir(dir);}
        return;
    }
    let w=util::wide(&path.to_string_lossy());
    if ShellExecuteW(hwnd,std::ptr::null(),w.as_ptr(),std::ptr::null(),std::ptr::null(),SW_SHOWNORMAL) as isize <=32 {
        error_box(hwnd,&format!("Open the installer manually:\n{}",path.display()));
    } else {app().start_quit();}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_tags_only() {
        for (v,want) in [("2.11.0",true),("2.9.9",false),("2.10.1",false)] {
            assert_eq!(newer(&format!("{REPO}/releases/tag/v{v}"),"2.10.1").unwrap().is_some(),want);
        }
        for v in ["2.0","v2.11.0","3.0.0-beta","4.1.1/","0.1.0.1","3.00.1"] {assert!(version(v).is_none());}
        assert!(newer("https://example.net/releases/tag/v9.0.0","1.0.0").is_err());
    }
    #[test]
    fn exact_asset_and_checksum() {
        let sums=b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  setup.msi\n";
        assert!(verified(sums,"setup.msi",b"abc"));
        assert!(!verified(sums,"setup.msi",b"abd"));
        assert!(!verified(sums,"other.msi",b"abc"));
    }
}
