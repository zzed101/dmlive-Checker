//! One serial background pass per successful index. A complete manifest is
//! written only after the parsed page and all its illustrations are durable.
use super::*;
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::fs;
use std::sync::Mutex;
use std::time::Duration;

fn fetch(url:&str)->Result<String,String> {
    net::block_on(net::fetch_wiki_text(url)).map(|(body,_)|body).map_err(|e|e.message)
}

fn lock(page:&Page)->std::sync::MutexGuard<'static,()> {
    static LOCKS:[Mutex<()>;128]=[const {Mutex::new(())};128];
    LOCKS[crc32fast::hash(page.url.as_bytes()) as usize%128].lock().unwrap_or_else(|e|e.into_inner())
}

fn key(p:&Page)->&str {p.query.strip_prefix("pageid=").unwrap_or(&p.title)}

fn revisions(pages:&[Page], get:impl FnOnce(&str)->Result<String,String>)->Result<HashMap<String,u64>,String> {
    let ids=pages[0].query.starts_with("pageid=");
    let field=if ids {"pageids"} else {"titles"};
    let values=pages.iter().map(|p|links::escape_data_string(key(p))).collect::<Vec<_>>().join("%7C");
    let redirects=if ids {""} else {"&redirects=1"};
    let raw=get(&format!("https://dmlive.wiki/w/api.php?action=query&prop=info&{field}={values}{redirects}&format=xml&maxlag=5"))?;
    let root=xml::parse(&raw,links::MAX_INDEX_DOCUMENT)?;
    let q=root.child("query").ok_or("Missing revision information")?;
    let mut result=HashMap::new();
    for p in &q.child("pages").ok_or("Missing pages")?.children {
        let Some(k) = p.attr(if ids {"pageid"} else {"title"}) else {continue};
        if p.attr("missing").is_some() || p.attr("invalid").is_some() {
            // Reserve zero for a wiki-confirmed absence. A timeout or an
            // incomplete reply must never count as a missing article.
            result.insert(k.to_owned(), 0);
        } else if let Some(rev) = p.attr("lastrevid").and_then(|r| r.parse::<u64>().ok()).filter(|&n|n>0) {
            result.insert(k.to_owned(),rev);
        }
    }
    if !ids {
        for mapping in ["redirects","normalized"] {
            let Some(normalized)=q.child(mapping) else {continue;};
            for n in normalized.children.iter().rev() {
                if let (Some(from),Some(rev))=(n.attr("from"),n.attr("to").and_then(|to|result.get(to)).copied()) {
                    result.insert(from.into(),rev);
                }
            }
        }
    }
    Ok(result)
}

fn current(dir:&Path,page:&Page,rev:u64)->bool {
    storage::current(dir,&page.url,rev)
}

fn cached_revision(page:&Page,dir:&Path)->Option<u64> {
    storage::revision(dir,&page.url)
}

pub(super) fn open(page:&Page,dir:&Path,refresh:bool) -> LoadedPage {
    if refresh {
        let rev=revisions(std::slice::from_ref(page),fetch)?.get(key(page)).copied().ok_or("Revision unavailable")?;
        if rev == 0 {return Err("No article is published under this title.".into());}
        let _guard=lock(page);
        if current(dir,page,rev) || cached_revision(page,dir)==Some(rev) {
            return page.load_with(dir,false,fetch);
        }
        return page.load_with(dir,true,fetch);
    }
    let _guard=lock(page);
    page.load_with(dir,false,fetch)
}

fn sync_one(page:&Page, dir:&Path, rev:u64, get:impl FnOnce(&str)->Result<String,String>,
            mut image:impl FnMut(&Picture)->Option<u64>) -> Result<(), String> {
    let doc = {
        let _guard = lock(page);
        if current(dir,page,rev) {return Ok(());}
        let changed = cached_revision(page,dir) != Some(rev);
        let (doc,status) = page.load_with(dir,changed,get)?;
        if matches!(status, PageOrigin::OnlineOnly | PageOrigin::Legacy) {
            return Err("Could not save this page in the Reader database.".into());
        }
        doc
    };
    let mut missing = 0;
    for p in &doc.images {
        if image(p).is_none() { missing += 1; }
    }
    if missing > 0 { return Err(format!("Images unavailable · {missing} of {}",doc.images.len())); }
    let _guard = lock(page);
    if storage::complete(dir,&page.url,rev) { Ok(()) }
    else { Err("The saved revision or its images could not be verified.".into()) }
}

#[derive(Clone, Default, Debug)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub pending: usize,
    pub unavailable: usize,
    pub issues: Vec<String>,
}

impl Progress {
    pub fn running(&self) -> bool { self.done < self.total }
    pub fn ready(&self) -> usize { self.done.saturating_sub(self.pending + self.unavailable) }

    fn issue(&mut self, title: &str, reason: &str) {
        if self.issues.len() < 100 { self.issues.push(format!("{title} — {reason}")); }
        else if self.issues.len() == 100 { self.issues.push("Only the first 100 problems are shown.".into()); }
    }
}

pub fn sync(packages:&[Package],dir:&Path,mut progress:impl FnMut(&Progress)) {
    use crate::ui::dialogs::reader::gallery;
    let result=storage::session(dir,||run(packages,dir, &mut progress, |url| {
        std::thread::sleep(Duration::from_millis(300));
        fetch(url)
    }, |p| {
        // A shared image can already be present even on a newly indexed page.
        // Leave decoding to the viewer unless we need to validate a new file.
        if let Some(size) = storage::image_size(dir,&p.url) {return Some(size);}
        std::thread::sleep(Duration::from_millis(300));
        gallery::load(dir,p,false)?;
        storage::image_size(dir,&p.url)
    }));
    if let Err(e)=result {
        net::log_diagnostics("Reader database unavailable",&e);
        let count=packages.len();
        progress(&Progress {done:count, total:count, pending:count, unavailable:0, issues:vec![e]});
    }
}

fn run(packages:&[Package],dir:&Path,mut progress:impl FnMut(&Progress),
       get:impl Fn(&str)->Result<String,String>, image:impl Fn(&Picture)->Option<u64>) {
    let mut seen=HashSet::new();
    let groups=[Page::recording,Page::concert].map(|make|packages.iter().filter_map(make)
        .filter(|p|seen.insert(p.url.clone())).collect::<Vec<_>>());
    let total=seen.len();
    let mut report = Progress {total,..Default::default()};
    progress(&report);
    let ready_pages = storage::ready_revisions(dir).unwrap_or_default();
    let mut errors=0;
    for group in groups {
        for batch in group.chunks(if group.first().is_some_and(|p|p.query.starts_with("pageid=")) { 50 } else { 20 }) {
            let versions = revisions(batch,&get);
            if let Err(e) = &versions {
                errors += 1;
                if errors >= 3 {
                    report.issue("Sync stopped after three failed requests", e);
                    report.pending += total - report.done;
                    report.done = total;
                    progress(&report);
                    return;
                }
                std::thread::sleep(Duration::from_secs(2));
            } else { errors = 0; }
            for page in batch {
                let result = match &versions {
                    Err(e) => Err(e.clone()),
                    Ok(map) => match map.get(key(page)).copied() {
                        Some(0) => {
                            report.unavailable += 1;
                            report.issue(&page.title, "No page under this title on DM Live.");
                            Ok(())
                        }
                        Some(rev) if ready_pages.get(&page.url)==Some(&rev) => Ok(()),
                        Some(rev) => sync_one(page,dir,rev,&get,&image),
                        None => Err("The wiki returned no revision ID.".into()),
                    }
                };
                if let Err(reason) = result {
                    report.pending += 1;
                    report.issue(&page.title, &reason);
                }
                report.done += 1;
                if report.done%5==0 || report.done==total {progress(&report);}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_changed_pages_or_missing_images_are_fetched() {
        let page=Page::recording(&Package{page:Some("123".into()),..Default::default()}).unwrap();
        let dir=std::env::temp_dir().join(crate::util::guid_hex());
        let build=|rev|format!("<api><parse revid=\"{rev}\"><text>&lt;p&gt;Notes&lt;/p&gt;&lt;img src=\"/images/a.png\"&gt;</text></parse></api>");
        assert!(sync_one(&page,&dir,1,|_|Ok(build(1)),|_|None).is_err());
        let cache=|p:&Picture|{
            storage::save_image(&dir,&p.url,b"image").unwrap();
            Some(5)
        };
        assert!(sync_one(&page,&dir,1,|_|panic!("repeated request"),cache).is_ok());
        assert!(sync_one(&page,&dir,1,|_|panic!(),|_|panic!()).is_ok());
        assert!(sync_one(&page,&dir,2,|_|Err("offline".into()),cache).is_err());
        assert!(current(&dir,&page,1));
        assert!(sync_one(&page,&dir,2,|_|Ok(build(2)),cache).is_ok());
        assert!(current(&dir,&page,2));
        storage::remove_alias(&dir,"https://dmlive.wiki/images/a.png");
        assert!(!storage::ready_revisions(&dir).unwrap().contains_key(&page.url));
        assert!(sync_one(&page,&dir,2,|_|panic!(),cache).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn initial_index_updates_only_revised_pages_and_shares_parents() {
        use std::cell::Cell;
        let dir=std::env::temp_dir().join(crate::util::guid_hex());
        let pkgs=["1","1","2"].map(|id|Package{title:format!("Venue/Source {id}"),page:Some(id.into()),..Default::default()});
        let calls=Cell::new(0);
        let rev=Cell::new(7);
        let request=|url:&str| {
            if url.contains("action=query") {
                if url.contains("pageids=") {
                    assert!(url.contains("pageids=1%7C2"));
                    return Ok(format!(r#"<api><query><pages><page pageid="1" lastrevid="{}"/><page pageid="2" lastrevid="5"/></pages></query></api>"#,rev.get()));
                }
                assert!(url.contains("titles=Venue"));
                return Ok(r#"<api><query><pages><page title="Venue" lastrevid="2"/></pages></query></api>"#.into());
            }
            calls.set(calls.get()+1);
            let id=if url.contains("pageid=1") {rev.get()} else if url.contains("pageid=2") {5} else {2};
            Ok(format!("<api><parse revid=\"{id}\"><text>Revision {id}</text></parse></api>"))
        };
        let pass=||{
            let mut last=(0,0,0);
            run(&pkgs,&dir,|r|last=(r.done,r.total,r.pending+r.unavailable),request,|_|panic!());
            assert_eq!(last,(3,3,0));
        };
        pass();
        assert_eq!(calls.get(),3);
        pass();
        assert_eq!(calls.get(),3);
        rev.set(12);
        pass();
        assert_eq!(calls.get(),4);
        for page in [Page::recording(&pkgs[0]),Page::recording(&pkgs[2]),Page::concert(&pkgs[0])] {
            assert!(page.unwrap().load_with(&dir,false,|_|panic!("offline cache miss")).is_ok());
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn concert_titles_and_wiki_absence_are_resolved_separately() {
        let pkg=|title:&str|Package {title:format!("{title}/Source 1"),..Default::default()};
        let cases=[
            ("1993-09-21 Meadowlands, East Rutherford, NY, USA","1993-09-21 Meadowlands, East Rutherford, NJ, USA"),
            ("2006-06-12 Puskas Ferenc Stadion, Budapest, Hungary","2006-06-12 Puskas Ferenc Stadium, Budapest, Hungary"),
            ("Forced To Mode/2016-06-04 Black Beach Festival, Hecklingen, Germany","Forced To Mode"),
        ];
        for (old,new) in cases {
            assert_eq!(Page::concert(&pkg(old)).unwrap().title,new);
        }
        let dir=std::env::temp_dir().join(crate::util::guid_hex());
        let mut last=Progress::default();
        run(&[pkg("Gone"),pkg("No revision")], &dir, |r|last=r.clone(), |_|Ok(
            r#"<api><query><pages><page title="Gone" missing=""/><page title="No revision"/></pages></query></api>"#.into()
        ), |_|panic!());
        assert_eq!((last.unavailable,last.pending,last.ready()),(1,1,0));
        assert_eq!(last.issues.len(),2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrected_parents_are_saved_once_and_reused_offline() {
        let dir=std::env::temp_dir().join(crate::util::guid_hex());
        let pkgs=[
            "1993-09-21 Meadowlands, East Rutherford, NY, USA/Source 1",
            "2006-06-12 Puskas Ferenc Stadion, Budapest, Hungary/Source 1",
            "Forced To Mode/2016-06-04 Black Beach Festival, Hecklingen, Germany/Source 1",
            "Forced To Mode/2016-06-04 Black Beach Festival, Hecklingen, Germany/Source 2",
        ].map(|title|Package{title:title.into(),..Default::default()});
        let fetches=std::cell::Cell::new(0);
        let fixture=|url:&str| {
            if url.contains("action=query") {
                assert!(!url.contains("Stadion") && !url.contains("NY%2C"));
                return Ok(r#"<api><query><pages>
                    <page title="1993-09-21 Meadowlands, East Rutherford, NJ, USA" lastrevid="1"/>
                    <page title="2006-06-12 Puskas Ferenc Stadium, Budapest, Hungary" lastrevid="2"/>
                    <page title="Forced To Mode" lastrevid="3"/>
                </pages></query></api>"#.into());
            }
            fetches.set(fetches.get()+1);
            let revision=if url.contains("1993-09-21") {1} else if url.contains("2006-06-12") {2} else {3};
            Ok(format!("<api><parse revid=\"{revision}\"><text>Notes</text></parse></api>"))
        };
        for _ in 0..2 {
            let mut report=Progress::default();
            run(&pkgs,&dir,|r| report=r.clone(),fixture,|_|panic!());
            assert_eq!((report.ready(),report.total,report.pending),(3,3,0));
            assert_eq!(fetches.get(),3);
        }
        for p in &pkgs {
            let parent=Page::concert(p).unwrap();
            assert!(parent.load_with(&dir,false,|_|panic!()).is_ok());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn revision_batches_and_normalization() {
        let p=Package{title:"A_B/Source 1".into(),page:Some("42".into()),..Default::default()};
        let raw="<api><query><normalized><n from=\"A_B\" to=\"A B\"/></normalized><pages><page pageid=\"42\" title=\"A B\" lastrevid=\"27\"/></pages></query></api>";
        for page in [Page::recording(&p).unwrap(),Page::concert(&p).unwrap()] {
            let map=revisions(std::slice::from_ref(&page),|url|{assert!(url.contains("prop=info"));Ok(raw.into())}).unwrap();
            assert_eq!(map[key(&page)],27);
        }
    }
}
