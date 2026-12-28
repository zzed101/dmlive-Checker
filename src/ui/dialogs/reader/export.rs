//! Reader exports use cached encoded bytes, independent of the display zoom.
use super::*;
use crate::wiki::storage;
use std::fs::{self, File};
use std::io::{self,Seek,Write};
use std::path::Path;
use windows_sys::Win32::UI::Controls::Dialogs::*;

const IMAGE:u32=720;
const ZIP:u32=721;
const FILES:u32=722;
const MARKDOWN:u32=723;

fn safe(s:&str)->String {
    let name:String=s.chars().take(105).map(|c|if c.is_control() ||
        matches!(c,'<'|'>'|':'|'"'|'/'|'\\'|'|'|'?'|'*'|'\u{202a}'..='\u{202e}') {'-'} else {c}).collect();
    let name=name.trim_matches([' ','.']);
    if links::file_name_ok(name) {name.to_string()} else {"DM Live".into()}
}

fn filename(pic:&Picture)->String {
    let tail=pic.url.split('?').next().unwrap_or("").rsplit('/').next().unwrap_or("");
    let decoded=percent_encoding::percent_decode_str(tail).decode_utf8_lossy();
    let (base,ext)=decoded.rsplit_once('.').unwrap_or(("Image","jpg"));
    format!("{}.{}",safe(base),ext.to_ascii_lowercase())
}

unsafe fn save_as(owner:HWND,title:&str,name:&str,kind:&str)->Option<PathBuf> {
    let suffix=name.rsplit_once('.')?.1;
    let ext=util::wide(suffix);
    let filter=util::wide(&format!("{kind} (*.{suffix})\0*.{suffix}\0"));
    let caption=util::wide(title);
    let mut buffer=util::wide(name);
    buffer.resize(32768,0);
    let mut ofn:OPENFILENAMEW=std::mem::zeroed();
    ofn.lStructSize=std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner=owner;
    ofn.lpstrTitle=caption.as_ptr();
    ofn.lpstrFilter=filter.as_ptr();
    ofn.nFilterIndex=1;
    ofn.lpstrDefExt=ext.as_ptr();
    ofn.lpstrFile=buffer.as_mut_ptr();
    ofn.nMaxFile=buffer.len() as u32;
    ofn.Flags=OFN_EXPLORER|OFN_NOCHANGEDIR|OFN_PATHMUSTEXIST|OFN_OVERWRITEPROMPT|OFN_ENABLESIZING;
    let state = OwnerState::capture(owner);
    let ok = GetSaveFileNameW(&mut ofn);
    let err = if ok == 0 { CommDlgExtendedError() } else { 0 };
    state.restore(state.active());
    if ok==0 {
        if err!=0 {error_box(owner,&format!("Windows could not open Save As ({err})."));}
        return None;
    }
    Some(PathBuf::from(util::from_wide(&buffer)))
}

impl Reader {
    pub(super) fn save_state(&self) {
        let a=&self.articles[self.active];
        unsafe {ctl::set_enabled(self.control(SAVE),!self.saving && (!a.body.is_empty() || !a.photos.is_empty()));}
    }

    pub(super) unsafe fn save_menu(&mut self) {
        let mut rc=RECT::default();
        GetWindowRect(self.control(SAVE),&mut rc);
        let a=&self.articles[self.active];
        let images=!a.photos.is_empty();
        let mut pt=POINT::default();
        GetCursorPos(&mut pt);
        if WindowFromPoint(pt)!=self.control(PHOTO) { pt=POINT{x:rc.left,y:rc.bottom}; }
        let Some(action)=menu::show(self.hwnd,pt.x,pt.y,&[
            menu::item(IMAGE,"Save image…",images),
            menu::item(ZIP,"Save all images as ZIP…",images),
            menu::item(FILES,"Save all images to folder…",images),
            menu::sep(),
            menu::item(MARKDOWN,"Save Markdown…",!a.body.is_empty()),
        ]) else {return;};
        let Some(page)=&self.pages[self.active] else {return;};
        let base=safe(&page.title);
        let mut photos=a.photos.clone();
        let mut text=String::new();
        let target=match action {
            MARKDOWN=>{
                text=page.markdown(&a.body).replace('\n',"\r\n");
                save_as(self.hwnd,"Save Markdown",&format!("{base}.md"),"Markdown document")
            }
            IMAGE=>{
                let Some(pic)=a.photos.get(a.index) else {return;};
                photos=vec![pic.clone()];
                save_as(self.hwnd,"Save image",&filename(pic),"Image")
            }
            ZIP=>save_as(self.hwnd,"Save all images as ZIP",&format!("{base} - images.zip"),"ZIP archive"),
            FILES=>folder_browse(self.hwnd,"","Save all images in this folder").map(PathBuf::from),
            _=>return,
        };
        let Some(path)=target else {return;};
        self.saving=true;
        self.save_state();
        ctl::label_set_text(self.status,"Saving…");
        let dir=self.dir.clone();
        let tx=self.tx.clone();
        let hwnd=self.hwnd as isize;
        std::thread::spawn(move || {
            let result=run(action,&path,&dir,&photos,&text).map_err(|e|format!("Could not finish saving to {}.\n\n{e}",path.display()));
            if tx.send(Reply::Saved(result)).is_ok() {PostMessageW(hwnd as HWND,READY,0,0);}
        });
    }
}

// Write beside the destination, then publish only a completed file.
fn atomic(path:&Path,write:impl FnOnce(&mut File)->io::Result<()>)->io::Result<()> {
    let tmp=path.with_file_name(format!(".dmlive-{}.tmp",util::guid_hex()));
    let mut f=File::create_new(&tmp)?;
    let result=write(&mut f).and_then(|_|f.sync_all());
    drop(f);
    let result=result.and_then(|_|fs::rename(&tmp,path));
    if result.is_err() {let _=fs::remove_file(tmp);}
    result
}

fn separate(dir:&Path,name:&str,bytes:&[u8])->io::Result<()> {
    let (stem,ext)=name.rsplit_once('.').unwrap();
    for i in 1..=10000 {
        let path=dir.join(if i==1 {name.into()} else {format!("{stem} ({i}).{ext}")});
        match File::create_new(&path) {
            Ok(mut file)=>{
                let result=file.write_all(bytes).and_then(|_|file.sync_all());
                drop(file);
                if result.is_err() {let _=fs::remove_file(path);}
                return result;
            }
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>continue,
            Err(e)=>return Err(e),
        }
    }
    Err(io::Error::other("Too many duplicate filenames"))
}

fn run(action:u32,path:&Path,dir:&Path,photos:&[Picture],text:&str)->io::Result<String> {
    if action==MARKDOWN {
        atomic(path,|f|f.write_all(text.as_bytes()))?;
        return Ok("Markdown saved".into());
    }
    storage::session(dir,||save_images(action,path,dir,photos)).map_err(io::Error::other)?
}

fn save_images(action:u32,path:&Path,dir:&Path,photos:&[Picture])->io::Result<String> {
    let mut files=Vec::new();
    for (i,p) in photos.iter().enumerate() {
        let name=filename(p);
        if storage::image_size(dir,&p.url).is_none() {
            if photos.len()>1 {std::thread::sleep(std::time::Duration::from_millis(300));}
            gallery::load(dir,p,false);
        }
        if storage::image_size(dir,&p.url).is_none() {
            return Err(io::Error::other(format!("{name} is unavailable. Retry when connected.")));
        }
        files.push((format!("{:03} - {name}",i+1),p.url.clone()));
    }
    match action {
        IMAGE=>atomic(path,|f|f.write_all(&encoded(dir,&files[0].1)?))?,
        ZIP=>atomic(path,|f|zip(f,dir,&files))?,
        FILES=>for (name,file) in &files {separate(path,name,&encoded(dir,file)?)?;},
        _=>unreachable!(),
    }
    Ok(if files.len()==1 {"Image saved".into()} else {format!("Saved {} images",files.len())})
}

// Stored ZIP entries preserve already-compressed photos. Keep only the directory in memory.
fn encoded(dir:&Path,url:&str)->io::Result<Vec<u8>> {
    storage::image(dir,url).ok_or_else(||io::Error::other("Image unavailable in the Reader database"))
}

fn zip(f:&mut File,dir:&Path,files:&[(String,String)])->io::Result<()> {
    fn size(n:u64)->io::Result<u32> {
        u32::try_from(n).map_err(|_|io::Error::other("ZIP exceeds 4 GiB. Save to a folder instead."))
    }
    let count=u16::try_from(files.len()).map_err(|_|io::Error::other("Too many images"))?;
    let mut entries=Vec::new();
    for (name,path) in files {
        let bytes=encoded(dir,path)?;
        let len=size(bytes.len() as u64)?;
        let start=size(f.stream_position()?)?;
        // Version 2.0, UTF-8 filenames, store, DOS epoch.
        let mut header=vec![20,0,0,8,0,0,0,0,33,0];
        for v in [crc32fast::hash(&bytes),len,len] {header.extend(v.to_le_bytes());}
        header.extend((name.len() as u16).to_le_bytes());
        header.extend([0,0]);
        f.write_all(b"PK\x03\x04")?;
        f.write_all(&header)?;
        f.write_all(name.as_bytes())?;
        f.write_all(&bytes)?;
        entries.extend(b"PK\x01\x02\x14\x00");
        entries.extend(header);
        entries.extend([0;10]);
        entries.extend(start.to_le_bytes());
        entries.extend(name.as_bytes());
    }
    let offset=size(f.stream_position()?)?;
    size(offset as u64+entries.len() as u64+22)?;
    f.write_all(&entries)?;
    f.write_all(b"PK\x05\x06\0\0\0\0")?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&(entries.len() as u32).to_le_bytes())?;
    f.write_all(&offset.to_le_bytes())?;
    f.write_all(&[0,0])
}

#[cfg(test)]
mod tests {
    use super::*;
use crate::wiki::storage;
    #[test]
    fn exports_are_lossless_and_never_clobber_folder_entries() {
        let dir=std::env::temp_dir().join(util::guid_hex());
        fs::create_dir(&dir).unwrap();
        let p=Picture{url:"https://dmlive.wiki/images/K%C3%B6ln.jpg".into(),preview:String::new(),caption:String::new()};
        assert_eq!(filename(&p),"Köln.jpg");
        storage::save_image(&dir,&p.url,b"encoded photo").unwrap();
        let files=[p.clone(),p];
        let dest=dir.join("Gallery.zip");
        run(ZIP,&dest,&dir,&files,"").unwrap();
        crate::archive::check(&dest).unwrap();
        run(FILES,&dir,&dir,&files,"").unwrap();
        run(FILES,&dir,&dir,&files,"").unwrap();
        assert_eq!(fs::read(dir.join("001 - Köln (2).jpg")).unwrap(),b"encoded photo");
        let md=dir.join("page.md");
        run(MARKDOWN,&md,&dir,&[],"# Test").unwrap();
        assert_eq!(fs::read(&md).unwrap(),b"# Test");
        let single=dir.join("one.jpg");
        run(IMAGE,&single,&dir,&files[..1],"").unwrap();
        assert_eq!(fs::read(&single).unwrap(),b"encoded photo");
        fs::remove_dir_all(dir).unwrap();
    }
}
