//! The Reader owns one database. Collection settings and active downloads
//! remain independently recoverable even if the Reader store is unavailable.
mod sql;
mod legacy;
use sql::{Arg::*,Db,Result};
use super::{parse_article,Picture};
use std::{fs,path::{Path,PathBuf},sync::Mutex,io::{Read,Write}};
use std::{cell::RefCell,rc::Rc};
use flate2::{read::ZlibDecoder,write::ZlibEncoder,Compression};

const FILE:&str="reader.sqlite3";
static READY:Mutex<Vec<PathBuf>>=Mutex::new(Vec::new());

thread_local! {
    static SESSION: RefCell<Option<(PathBuf,Rc<Db>)>> = const { RefCell::new(None) };
}

// Reuse the connection and page cache during a scan. Never hold a transaction
// while awaiting a network response, or share a SQLite handle between threads.
pub fn session<T>(dir:&Path,work:impl FnOnce()->T)->Result<T> {
    let db=connect(dir)?;
    let previous=SESSION.with(|slot|slot.replace(Some((dir.into(),db))));
    let value=work();
    SESSION.with(|slot|slot.replace(previous));
    Ok(value)
}

fn connect(dir:&Path)->Result<Rc<Db>> {
    if let Some(db)=SESSION.with(|slot|slot.borrow().as_ref()
        .filter(|(path,_)|path==dir).map(|(_,db)|db.clone())) {return Ok(db);}
    open_store(dir).map(Rc::new)
}

fn open_store(dir:&Path)->Result<Db> {
    let path=dir.join(FILE);
    let mut ready=READY.lock().map_err(|_|"Reader lock unavailable")?;
    if ready.iter().any(|d|d==dir) && path.is_file() {
        drop(ready);
        return Db::open(&path);
    }
    fs::create_dir_all(dir).map_err(|e|e.to_string())?;
    let db=Db::open(&path)?;
    match db.number("PRAGMA user_version",&[])? {
        Some(0)=>db.transaction(||{
            for sql in [
                "CREATE TABLE pages(url TEXT PRIMARY KEY, rev INTEGER NOT NULL, xml BLOB NOT NULL) WITHOUT ROWID",
                "CREATE TABLE notes(url TEXT PRIMARY KEY, body BLOB NOT NULL) WITHOUT ROWID",
                "CREATE TABLE pictures(id INTEGER PRIMARY KEY, crc INTEGER NOT NULL, size INTEGER NOT NULL, data BLOB NOT NULL)",
                "CREATE INDEX by_content ON pictures(crc,size)",
                "CREATE TABLE aliases(url TEXT PRIMARY KEY, picture INTEGER NOT NULL) WITHOUT ROWID",
                "CREATE INDEX by_picture ON aliases(picture)",
                "CREATE TABLE refs(page TEXT NOT NULL, image TEXT NOT NULL, preview TEXT NOT NULL, PRIMARY KEY(page,image)) WITHOUT ROWID",
                "CREATE INDEX by_image ON refs(image)",
                "CREATE INDEX by_preview ON refs(preview)",
                "PRAGMA user_version=1",
            ] {db.exec(sql,&[])?;}
            Ok(())
        })?,
        Some(1)=>{},
        _=>return Err("Unsupported Reader database version".into()),
    }
    legacy::migrate(dir,&db)?;
    // Older versions sometimes kept only a MediaWiki thumbnail. Attach it
    // to the canonical gallery URL as well, without duplicating its data.
    db.exec("INSERT OR IGNORE INTO aliases(url,picture)
        SELECT r.image,a.picture FROM refs r JOIN aliases a ON a.url=r.preview
        JOIN pictures b ON a.picture=b.id
        WHERE r.preview<>r.image AND NOT EXISTS (SELECT 1 FROM aliases WHERE url=r.image)
        ORDER BY b.size DESC",&[])?;
    ready.push(dir.into());
    Ok(db)
}

pub fn prepare(dir:&Path)->Result<()> {connect(dir).map(drop)}

fn compress(s:&str)->Result<Vec<u8>> {
    let mut encoder=ZlibEncoder::new(Vec::new(),Compression::fast());
    encoder.write_all(s.as_bytes()).map_err(|e|e.to_string())?;
    encoder.finish().map_err(|e|e.to_string())
}

fn unpack(bytes:Vec<u8>)->Result<String> {
    let mut s=String::new();
    let limit=crate::links::MAX_INDEX_DOCUMENT;
    ZlibDecoder::new(bytes.as_slice()).take(limit as u64+1).read_to_string(&mut s).map_err(|e|e.to_string())?;
    if s.len()>limit {return Err("Stored page is too large".into());}
    Ok(s)
}

fn read(db:&Db,url:&str,plain:bool)->Result<Option<String>> {
    let sql=if plain {"SELECT body FROM notes WHERE url=?"} else {"SELECT xml FROM pages WHERE url=?"};
    db.bytes(sql,&[Text(url)])?.map(unpack).transpose()
}

pub fn page(dir:&Path,url:&str,plain:bool)->Result<Option<String>> {read(connect(dir)?.as_ref(),url,plain)}

fn insert_page(db:&Db,url:&str,data:&[u8],images:&[Picture],revision:i64)->Result<()> {
    db.exec("INSERT OR REPLACE INTO pages VALUES(?,?,?)",&[Text(url),Num(revision),Bytes(data)])?;
    db.exec("DELETE FROM refs WHERE page=?",&[Text(url)])?;
    for p in images {
        db.exec("INSERT OR IGNORE INTO refs VALUES(?,?,?)",&[Text(url),Text(&p.url),Text(&p.preview)])?;
    }
    Ok(())
}

#[cfg(test)]
pub fn save_page(dir:&Path,url:&str,raw:&str,images:&[Picture])->Result<()> {
    let (_, rev) = super::parse_article(raw)?;
    save_revision(dir,url,raw,images,rev)
}

pub(super) fn save_revision(dir:&Path,url:&str,raw:&str,images:&[Picture],rev:i64)->Result<()> {
    let db=connect(dir)?;
    let data=compress(raw)?;
    db.transaction(||insert_page(&db,url,&data,images,rev))
}

pub fn revision(dir:&Path,url:&str)->Option<u64> {
    connect(dir).ok()?.number("SELECT rev FROM pages WHERE url=?",&[Text(url)]).ok()??.try_into().ok()
}

// A catalogue scan needs revision IDs only, never the pictures. Offline
// sync also needs the set of pages whose image references are complete.
pub fn revisions(dir: &Path) -> Result<std::collections::HashMap<String,u64>> {
    connect(dir)?.revisions("SELECT url,rev FROM pages")
}

pub(super) fn ready_revisions(dir: &Path) -> Result<std::collections::HashMap<String,u64>> {
    connect(dir)?.revisions("SELECT url,rev FROM pages p WHERE rev>0 AND NOT EXISTS (
        SELECT 1 FROM refs r WHERE r.page=p.url AND NOT EXISTS (
            SELECT 1 FROM aliases a JOIN pictures b ON b.id=a.picture
            WHERE a.url=r.image AND length(b.data)=b.size))")
}

// The join tests completeness without reading or inflating any payloads.
const READY_SQL:&str="SELECT 1 FROM pages p WHERE p.url=? AND p.rev=? AND NOT EXISTS (
    SELECT 1 FROM refs r WHERE r.page=p.url AND NOT EXISTS (
        SELECT 1 FROM aliases a JOIN pictures b ON b.id=a.picture
        WHERE a.url=r.image AND length(b.data)=b.size))";

pub fn current(dir:&Path,url:&str,rev:u64)->bool {
    connect(dir).and_then(|db|db.number(READY_SQL,&[Text(url),Num(rev as i64)])).ok().flatten().is_some()
}

pub fn complete(dir:&Path,url:&str,rev:u64)->bool {
    let Ok(db)=connect(dir) else {return false;};
    if db.exec("UPDATE pages SET rev=? WHERE url=? AND rev=0",&[Num(rev as i64),Text(url)]).is_err(){return false;}
    db.number(READY_SQL,&[Text(url),Num(rev as i64)]).ok().flatten().is_some()
}

fn get_image(db:&Db,url:&str)->Result<Option<Vec<u8>>> {
    db.bytes("SELECT data FROM pictures JOIN aliases ON picture=id WHERE url=? AND length(data)=size",&[Text(url)])
}

fn insert_image(db:&Db,url:&str,data:&[u8])->Result<()> {
    let crc=crc32fast::hash(data) as i64;
    let args=[Num(crc),Num(data.len() as i64),Bytes(data)];
    // Only byte-for-byte identical files may share a record.
    let id=match db.number("SELECT id FROM pictures WHERE crc=? AND size=? AND data=?",&args)? {
        Some(id)=>id,
        None=>{
            db.exec("INSERT INTO pictures(crc,size,data) VALUES(?,?,?)",&args)?;
            db.number("SELECT last_insert_rowid()",&[])?.ok_or("Missing image id")?
        }
    };
    db.exec("INSERT OR REPLACE INTO aliases VALUES(?,?)",&[Text(url),Num(id)])
}

pub fn save_image(dir:&Path,url:&str,data:&[u8])->Result<()> {
    let db=connect(dir)?;
    db.transaction(||insert_image(&db,url,data))
}

pub fn image(dir:&Path,url:&str)->Option<Vec<u8>> {
    get_image(connect(dir).ok()?.as_ref(),url).ok().flatten()
}

pub fn image_size(dir:&Path,url:&str)->Option<u64> {
    connect(dir).ok()?.number("SELECT size FROM pictures JOIN aliases ON picture=id WHERE url=? AND length(data)=size",
        &[Text(url)]).ok()??.try_into().ok()
}

#[cfg(test)]
pub fn remove_alias(dir:&Path,url:&str) {
    connect(dir).unwrap().exec("DELETE FROM aliases WHERE url=?",&[Text(url)]).unwrap();
}

const UNUSED:&str="SELECT count(*) FROM pictures b WHERE NOT EXISTS (
    SELECT 1 FROM aliases a WHERE a.picture=b.id AND (
        EXISTS (SELECT 1 FROM refs r WHERE r.image=a.url) OR
        EXISTS (SELECT 1 FROM refs r WHERE r.preview=a.url)))";

pub struct Stats {
    pub pages:i64,
    pub images:i64,
    pub bytes:i64,
    pub unused:i64,
    pub reusable:i64,
    pub ready:i64,
}

pub fn stats(dir:&Path,compact:bool)->Result<Stats> {
    let db=connect(dir)?;
    if compact {
        if db.bytes("PRAGMA quick_check",&[])?.as_deref()!=Some(b"ok") {
            return Err("The database check failed. Cleanup cancelled.".into());
        }
        db.transaction(||{
            db.exec("DELETE FROM aliases WHERE NOT EXISTS (SELECT 1 FROM refs WHERE image=aliases.url)
                AND NOT EXISTS (SELECT 1 FROM refs WHERE preview=aliases.url)",&[])?;
            db.exec("DELETE FROM pictures WHERE NOT EXISTS (SELECT 1 FROM aliases WHERE picture=pictures.id)",&[])
        })?;
        db.exec("VACUUM",&[])?;
    }
    let count=|sql:&str|db.number(sql,&[])?.ok_or_else(||"Missing storage count".to_string());
    let pages=count("SELECT count(*) FROM pages")?;
    let incomplete=count("SELECT count(DISTINCT page) FROM refs r WHERE NOT EXISTS (
        SELECT 1 FROM aliases a JOIN pictures b ON b.id=a.picture WHERE a.url=r.image AND length(b.data)=b.size)")?;
    Ok(Stats{
        pages:pages+count("SELECT count(*) FROM notes n WHERE NOT EXISTS (SELECT 1 FROM pages p WHERE p.url=n.url)")?,
        images:count("SELECT count(*) FROM pictures")?,
        bytes:fs::metadata(dir.join(FILE)).map_err(|e|e.to_string())?.len() as i64,
        unused:count(UNUSED)?,
        reusable:count("PRAGMA freelist_count")?*count("PRAGMA page_size")?,
        ready:pages-incomplete,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_keeps_unknown_files_and_verifies_shared_content() {
        let dir=std::env::temp_dir().join(crate::util::guid_hex());
        fs::create_dir(&dir).unwrap();
        let url="https://dmlive.wiki/w/index.php?curid=7";
        let key=format!("{:08x}",crc32fast::hash(url.as_bytes()));
        let raw=r#"<api><parse revid="43"><text>Notes&lt;img src="/images/one.jpg"&gt;</text></parse></api>"#;
        let old=format!("{url}\n{raw}");
        let photo="https://dmlive.wiki/images/one.jpg";
        fs::write(dir.join(format!("{key}.xml")),&old).unwrap();
        fs::write(dir.join(format!("{key}.sync")),format!("{url}\n43\n{}\n1\n7\t{photo}\n",old.len())).unwrap();
        fs::write(dir.join("unrelated.txt"),"untouched").unwrap();
        fs::write(dir.join("photo-00000000.bin"),b"unmatched").unwrap();
        for src in [photo,"https://dmlive.wiki/images/other.jpg"] {
            let k=format!("photo-{:08x}",crc32fast::hash(src.as_bytes()));
            fs::write(dir.join(format!("{k}.url")),src).unwrap();
            fs::write(dir.join(format!("{k}.bin")),b"encoded").unwrap();
        }
        prepare(&dir).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(),3);
        assert!(current(&dir,url,43));
        assert_eq!(ready_revisions(&dir).unwrap().get(url),Some(&43));
        assert_eq!(page(&dir,url,false).unwrap().unwrap(),raw);
        assert_eq!(image(&dir,photo).unwrap(),b"encoded");
        assert_eq!(stats(&dir,false).unwrap().images,1);
        save_image(&dir,"unused",b"other").unwrap();
        assert_eq!(stats(&dir,false).unwrap().unused,1);
        let s=stats(&dir,true).unwrap();
        assert_eq!((s.pages,s.ready,s.images,s.unused),(1,1,1,0));
        assert!(current(&dir,url,43));
        assert_eq!(image(&dir,photo).unwrap(),b"encoded");
        assert_eq!(fs::read(dir.join("photo-00000000.bin")).unwrap(),b"unmatched");
        assert_eq!(fs::read(dir.join("unrelated.txt")).unwrap(),b"untouched");
        fs::remove_dir_all(dir).unwrap();
    }
}
