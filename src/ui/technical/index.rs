//! In-memory summaries only. Reader XML and local files remain authoritative.
use super::{Details, Index};
use crate::{archive::ZipArchive, catalog::{Contents, Disk, LocalZip}, links, state::Package,
            wiki::storage, xml};
use std::{collections::HashMap, path::Path};

pub struct Job {
    name: String,
    url: Option<String>,
    zip: Option<LocalZip>,
    folder: Option<Contents>,
}

impl Job {
    pub fn new(p: &Package, disk: &Disk) -> Self {
        let (zip, folder) = disk.local(&p.name);
        Self {name: p.name.clone(), url: p.source(), zip, folder}
    }
}

struct Summary {
    url: String,
    revision: u64,
    details: Details,
}

#[derive(Default)]
pub struct Cache {
    pages: HashMap<String, Summary>,
    archives: HashMap<String, (LocalZip, Contents)>,
    #[cfg(test)]
    parsed: usize,
}

impl Cache {
    // Moved to a worker and back on each pass. No shared lock, live SQLite
    // handle or decompressed markup is retained between checks.
    pub fn index(&mut self, dir: &Path, jobs: Vec<Job>) -> Index {
        let mut pages = HashMap::with_capacity(jobs.len());
        let mut archives = HashMap::new();
        let mut output = Index::with_capacity(jobs.len());
        let read = storage::session(dir, || {
            let revisions = storage::revisions(dir)?;
            let mut changed: HashMap<&str,Vec<&str>> = HashMap::new();
            for job in &jobs {
                let Some(url) = job.url.as_deref() else {continue};
                let Some(&revision) = revisions.get(url) else {continue};
                if let Some(old) = self.pages.remove(&job.name)
                    .filter(|old|revision != 0 && old.revision == revision && old.url == url)
                {
                    pages.insert(job.name.clone(),old);
                } else {
                    changed.entry(url).or_default().push(&job.name);
                }
            }

            // Multiple package variants can share one source page.
            for (url,names) in changed {
                let Some(raw) = storage::page(dir,url,false)? else {continue};
                let Ok(root) = xml::parse(&raw,links::MAX_INDEX_DOCUMENT) else {continue};
                let Some(text) = root.child("parse").and_then(|p|p.child("text")) else {continue};
                let html = text.text.to_ascii_lowercase();
                #[cfg(test)]
                { self.parsed += 1; }
                for name in names {
                    let mut details = Details::new(name);
                    details.article(&html,&name.to_ascii_lowercase());
                    pages.insert(name.to_owned(),Summary {
                        url: url.to_owned(), revision: revisions[url], details,
                    });
                }
            }
            Ok::<_,String>(())
        }).and_then(|result|result);
        if read.is_err() {
            // A temporary storage error does not invalidate known metadata.
            for job in &jobs {
                if let Some(old) = self.pages.remove(&job.name)
                    .filter(|old|Some(&old.url)==job.url.as_ref()) {
                    pages.insert(job.name.clone(),old);
                }
            }
        }
        for job in jobs {
            // Local overrides belong to this scan only. Deleting a ZIP or
            // changing folders must immediately restore the wiki values.
            let mut details = pages.get(&job.name).map(|s|s.details.clone())
                .unwrap_or_else(||Details::new(&job.name));
            let archive = job.zip.and_then(|zip| {
                let files = self.archives.remove(&job.name)
                    .filter(|(old,_)|old==&zip).map(|(_,data)|data)
                    .or_else(||summary(Path::new(&zip.path)))?;
                archives.insert(job.name.clone(),(zip,files));
                Some(files)
            });
            details.local(job.folder,archive);
            output.insert(job.name,details);
        }
        self.pages = pages;
        self.archives = archives;
        output
    }
}

fn summary(path: &Path) -> Option<Contents> {
    let archive=ZipArchive::open(path).ok()?;
    let mut files=Contents::default();
    for e in archive.entries {files.add(&e.name,e.uncomp_size);}
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_parse_per_revision_and_local_overrides_expire() {
        let dir=std::env::temp_dir().join(crate::util::guid_hex());
        let packages=["a.zip","b.zip"].map(|name|Package{
            name:name.into(),page:Some("42".into()),..Package::default()
        });
        let save=|revision,mb|storage::save_page(&dir,&packages[0].source().unwrap(),
            &format!(r#"<api><parse revid="{revision}"><text>&lt;li&gt;&lt;a href="/a.zip"&gt;zip&lt;/a&gt; {mb} MB&lt;/li&gt;&lt;li&gt;&lt;a href="/b.zip"&gt;zip&lt;/a&gt; 2 MB&lt;/li&gt;</text></parse></api>"#),&[]).unwrap();
        let jobs=||packages.iter().map(|p|Job::new(p,&Disk::default())).collect::<Vec<_>>();
        let mut cache=Cache::default();
        save(1,1);
        let mut first=jobs();
        let mut contents=Contents::default();
        contents.add("show.mkv",1234);
        first[0].folder=Some(contents);
        let rows=cache.index(&dir,first);
        assert_eq!(rows["a.zip"].format,"MKV");
        assert_eq!(rows["b.zip"].size(false),Some(2_000_000));
        let rows=cache.index(&dir,jobs());
        assert_eq!(cache.parsed,1);
        assert_eq!(rows["a.zip"].size(true),None);
        assert_eq!(rows["a.zip"].size(false),Some(1_000_000));
        save(2,3);
        let rows=cache.index(&dir,jobs());
        assert_eq!(cache.parsed,2);
        assert_eq!(rows["a.zip"].size(false),Some(3_000_000));
        cache.index(&dir,Vec::new());
        assert!(cache.pages.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
