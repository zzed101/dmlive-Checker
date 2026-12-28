//! Import 2.2–2.4 cache entries in bounded transactions. Never remove an
//! unmatched, unreadable or conflicting file. Reopening after an interrupted
//! migration verifies already committed rows before retiring old copies.
use super::*;

enum Entry {
    Image { marker: PathBuf, binary: PathBuf, url: String },
    Page { path: PathBuf, url: String, plain: bool },
}

fn ordinary(path:&Path)->bool {
    use std::os::windows::fs::MetadataExt;
    fs::symlink_metadata(path).is_ok_and(|m|m.is_file() && m.file_attributes()&0x400==0
        && m.len()<=8_100_000)
}

fn trusted(url:&str)->bool {
    url::Url::parse(url).is_ok_and(|u|crate::links::on_wiki(&u))
}

fn entry(path:PathBuf)->Option<Entry> {
    let name=path.file_name()?.to_str()?;
    if !ordinary(&path) {return None;}
    if name.ends_with(".url") && name.starts_with("photo-") {
        let url=fs::read_to_string(&path).ok()?;
        let binary=path.with_extension("bin");
        if !trusted(&url) || name!=format!("photo-{:08x}.url",crc32fast::hash(url.as_bytes()))
            || !ordinary(&binary) {return None;}
        return Some(Entry::Image{marker:path,binary,url});
    }
    let plain=name.ends_with(".txt");
    if !plain && !name.ends_with(".xml") {return None;}
    let data=fs::read_to_string(&path).ok()?;
    let (url,raw)=data.split_once('\n')?;
    if !trusted(url) || path.file_stem()?.to_str()?!=format!("{:08x}",crc32fast::hash(url.as_bytes()))
        || raw.trim().is_empty() {return None;}
    Some(Entry::Page{path,url:url.into(),plain})
}

fn sync_revision(path:&Path,url:&str,size:usize)->Option<i64> {
    let manifest=path.with_extension("sync");
    if !ordinary(&manifest) {return None;}
    let data=fs::read_to_string(manifest).ok()?;
    let mut lines=data.lines();
    if lines.next()?!=url {return None;}
    let rev=lines.next()?.parse::<i64>().ok()?;
    if rev<=0 || lines.next()?.parse::<usize>().ok()?!=size {return None;}
    let count=lines.next()?.parse::<usize>().ok()?;
    if lines.clone().count()!=count || !lines.all(|l|l.split_once('\t').is_some_and(|(len,u)|
        len.parse::<u64>().is_ok() && trusted(u))) {return None;}
    Some(rev)
}

impl Entry {
    fn import(&self,db:&Db)->Result<()> {
        match self {
            Self::Image{binary,url,..}=>{
                if get_image(db,url)?.is_none() {
                    let bytes=fs::read(binary).map_err(|e|e.to_string())?;
                    if !bytes.is_empty() {insert_image(db,url,&bytes)?;}
                }
            }
            Self::Page{path,url,plain}=>{
                if read(db,url,*plain)?.is_some() {return Ok(());}
                let data=fs::read_to_string(path).map_err(|e|e.to_string())?;
                let Some(raw)=data.strip_prefix(&format!("{url}\n")) else {return Ok(());};
                if *plain {
                    db.exec("INSERT INTO notes VALUES(?,?)",&[Text(url),Bytes(&compress(raw)?)])?;
                } else if let Ok((doc,rev))=parse_article(raw) {
                    let rev=if rev>0 {rev} else {sync_revision(path,url,data.len()).unwrap_or(0)};
                    insert_page(db,url,&compress(raw)?,&doc.images,rev)?;
                }
            }
        }
        Ok(())
    }

    fn retire(&self,db:&Db)->Result<()> {
        match self {
            Self::Image{marker,binary,url}=>{
                let Some(stored)=get_image(db,url)? else {return Ok(());};
                if fs::read_to_string(marker).ok().as_ref()==Some(url)
                    && fs::read(binary).ok().as_ref()==Some(&stored) {
                    fs::remove_file(binary).map_err(|e|e.to_string())?;
                    fs::remove_file(marker).map_err(|e|e.to_string())?;
                }
            }
            Self::Page{path,url,plain}=>{
                let Some(raw)=read(db,url,*plain)? else {return Ok(());};
                let full=format!("{url}\n{raw}");
                if fs::read_to_string(path).ok().as_ref()!=Some(&full) {return Ok(());}
                if !plain && sync_revision(path,url,full.len()).is_some() {
                    fs::remove_file(path.with_extension("sync")).map_err(|e|e.to_string())?;
                }
                fs::remove_file(path).map_err(|e|e.to_string())?;
            }
        }
        Ok(())
    }
}

pub(super) fn migrate(dir:&Path,db:&Db)->Result<()> {
    let files=fs::read_dir(dir).map_err(|e|e.to_string())?
        .filter_map(|f|entry(f.ok()?.path())).collect::<Vec<_>>();
    for batch in files.chunks(64) {
        db.transaction(||{
            for e in batch {e.import(db)?;}
            Ok(())
        })?;
        for e in batch {
            if let Err(error)=e.retire(db) {
                crate::net::log_diagnostics("Reader cache cleanup postponed",&error);
            }
        }
    }
    Ok(())
}
