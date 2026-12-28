//! Small binding to the SQLite library included with Windows 10 and 11.
//! Each handle stays on its opening thread. All SQL is constant and all
//! dynamically supplied values are parameters, never SQL fragments.
use std::ffi::{c_char,c_int,c_void,CStr,CString};
use std::path::Path;
use std::ptr::{null, null_mut};

type Handle = *mut c_void;
pub type Result<T> = std::result::Result<T,String>;

// The Windows SDK declares these non-variadic functions SQLITE_APICALL
// (__stdcall on i686). Use the system ABI on every Windows architecture.
#[link(name="winsqlite3")]
extern "system" {
    fn sqlite3_open_v2(name:*const c_char,db:*mut Handle,flags:c_int,vfs:*const c_char)->c_int;
    fn sqlite3_close(db:Handle)->c_int;
    fn sqlite3_busy_timeout(db:Handle,ms:c_int)->c_int;
    fn sqlite3_errmsg(db:Handle)->*const c_char;
    fn sqlite3_prepare_v2(db:Handle,sql:*const c_char,len:c_int,stmt:*mut Handle,tail:*mut *const c_char)->c_int;
    fn sqlite3_finalize(stmt:Handle)->c_int;
    fn sqlite3_step(stmt:Handle)->c_int;
    fn sqlite3_bind_text(stmt:Handle,i:c_int,s:*const c_char,n:c_int,destructor:*const c_void)->c_int;
    fn sqlite3_bind_blob(stmt:Handle,i:c_int,s:*const c_void,n:c_int,destructor:*const c_void)->c_int;
    fn sqlite3_bind_int64(stmt:Handle,i:c_int,value:i64)->c_int;
    fn sqlite3_column_int64(stmt:Handle,i:c_int)->i64;
    fn sqlite3_column_text(stmt:Handle,i:c_int)->*const u8;
    fn sqlite3_column_blob(stmt:Handle,i:c_int)->*const u8;
    fn sqlite3_column_bytes(stmt:Handle,i:c_int)->c_int;
}

pub struct Db(Handle);
struct Statement(Handle);
impl Drop for Db { fn drop(&mut self) { unsafe { sqlite3_close(self.0); } } }
impl Drop for Statement { fn drop(&mut self) { unsafe { sqlite3_finalize(self.0); } } }

pub enum Arg<'a> { Text(&'a str), Bytes(&'a [u8]), Num(i64) }

impl Db {
    pub fn open(path:&Path)->Result<Self> {
        let path=CString::new(path.to_str().ok_or("Invalid database path")?).map_err(|e|e.to_string())?;
        let mut handle=null_mut();
        unsafe {
            let code=sqlite3_open_v2(path.as_ptr(),&mut handle,2|4,null());
            if handle.is_null() { return Err("Cannot allocate database connection".into()); }
            let db=Self(handle);
            db.check(code)?;
            db.check(sqlite3_busy_timeout(handle,5000))?;
            Ok(db)
        }
    }

    fn check(&self,code:c_int)->Result<()> {
        if code==0 {return Ok(());}
        Err(unsafe {CStr::from_ptr(sqlite3_errmsg(self.0))}.to_string_lossy().into_owned())
    }

    fn prepare(&self, sql: &str) -> Result<Statement> {
        let mut raw=null_mut();
        unsafe {
            self.check(sqlite3_prepare_v2(self.0,sql.as_ptr().cast(),sql.len() as i32,&mut raw,null_mut()))?;
            if raw.is_null() {return Err("Empty statement".into());}
            Ok(Statement(raw))
        }
    }

    // One read snapshot. Copy the URL before stepping to the next row.
    pub fn revisions(&self, sql: &str) -> Result<std::collections::HashMap<String,u64>> {
        let stmt = self.prepare(sql)?;
        let mut rows = std::collections::HashMap::new();
        unsafe {
            loop {
                match sqlite3_step(stmt.0) {
                    100 => {
                        let url = sqlite3_column_text(stmt.0,0);
                        if url.is_null() {return Err("Missing Reader page URL".into());}
                        let url = CStr::from_ptr(url.cast()).to_str().map_err(|e|e.to_string())?;
                        if let Ok(rev) = u64::try_from(sqlite3_column_int64(stmt.0,1)) {
                            rows.insert(url.to_owned(), rev);
                        }
                    }
                    101 => return Ok(rows),
                    code => {self.check(code)?; return Err("Unexpected SQLite status".into());}
                }
            }
        }
    }

    // SQLITE_STATIC is safe because the statement is finalized before
    // this function returns and every parameter lives through that point.
    fn query<T>(&self,sql:&str,args:&[Arg],read:impl FnOnce(Handle)->T)->Result<Option<T>> {
        let stmt = self.prepare(sql)?;
        unsafe {
            for (i,arg) in args.iter().enumerate() {
                let i=i as i32+1;
                self.check(match arg {
                    Arg::Num(n)=>sqlite3_bind_int64(stmt.0,i,*n),
                    Arg::Text(t)=>sqlite3_bind_text(stmt.0,i,t.as_ptr().cast(),t.len().try_into().map_err(|_|"Text too long")?,null()),
                    Arg::Bytes(b)=>sqlite3_bind_blob(stmt.0,i,b.as_ptr().cast(),b.len().try_into().map_err(|_|"Image too big")?,null()),
                })?;
            }
            match sqlite3_step(stmt.0) {
                100=>Ok(Some(read(stmt.0))),
                101=>Ok(None),
                code=>{self.check(code)?; Err("Unexpected SQLite status".into())}
            }
        }
    }

    pub fn exec(&self,sql:&str,args:&[Arg])->Result<()> {
        self.query(sql,args,|_|()).map(|_|())
    }

    pub fn number(&self,sql:&str,args:&[Arg])->Result<Option<i64>> {
        self.query(sql,args,|s|unsafe {sqlite3_column_int64(s,0)})
    }

    pub fn bytes(&self,sql:&str,args:&[Arg])->Result<Option<Vec<u8>>> {
        self.query(sql,args,|s|unsafe {
            let p=sqlite3_column_blob(s,0);
            let n=sqlite3_column_bytes(s,0);
            if p.is_null() || n<=0 {Vec::new()} else {std::slice::from_raw_parts(p,n as usize).to_vec()}
        })
    }

    pub fn transaction<T>(&self,work:impl FnOnce()->Result<T>)->Result<T> {
        self.exec("BEGIN IMMEDIATE",&[])?;
        let result=work().and_then(|v|self.exec("COMMIT",&[]).map(|_|v));
        if result.is_err() {let _=self.exec("ROLLBACK",&[]);}
        result
    }
}
