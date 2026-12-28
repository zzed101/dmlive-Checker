//! Folder proposals never change the inventory or move files. Only an
//! assignment accepted in Settings becomes a destination for a new job.
use super::metadata::{Metadata, UNKNOWN};
use crate::state::{self, Options, Package, TourFolders};
use crate::links;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::LazyLock;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub static TOURS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    include_str!("tours.tsv").lines().filter_map(|line|line.split('\t').nth(1))
        .chain(["No tour"]).collect()
});

#[derive(Default)]
pub struct Detection {
    pub matches: TourFolders,
    pub ambiguous: BTreeSet<String>,
    pub missing: BTreeSet<String>,
    pub skipped: usize,
}

/// Group by the dated wiki event, never by ZIP stem or source number.
/// Standalone downloads (demos, compilations, raw links) have no source parent.
pub fn concert_folder(pkg: &Package) -> Option<String> {
    // A variant label after the source number belongs to the release.
    let mut title = pkg.title.trim();
    if let Some((prefix, suffix)) = title.rsplit_once(" (") {
        if suffix.ends_with(')') && !suffix.contains('/') { title = prefix; }
    }
    let parent = crate::wiki::Page::concert_title(title)?;
    let title = parent.split('/').map(str::trim).find(|s| links::dated_title(s))?;
    let name: String = title.nfc().map(|c| match c {
        '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*' | '\u{202a}'..='\u{202e}' => '-',
        c if c.is_control() => ' ',
        c => c,
    }).collect();
    let name = name.trim_end_matches([' ', '.']);
    (links::dated_title(name) && links::file_name_ok(name)).then(|| name.to_owned())
}

fn words(input: &str) -> Vec<String> {
    let text = input.nfkd().filter(|c|!is_combining_mark(*c)).collect::<String>().to_lowercase();
    text.split(|c:char| !c.is_alphanumeric()).filter(|s|!s.is_empty()).map(str::to_owned).collect()
}

fn label(parts: &[String]) -> String {
    parts.iter().filter(|s|!s.bytes().all(|c|c.is_ascii_digit()) &&
        !matches!(s.as_str(),"depeche"|"mode"|"dm"|"tour"|"and"|"live"|"world"|"the"))
        .map(String::as_str).collect()
}

fn named_tour(name: &str) -> Option<(&'static str,u8)> {
    let parts=words(name);
    let years:Vec<_>=parts.iter().filter(|w|w.len()==4 && w.bytes().all(|c|c.is_ascii_digit())).collect();
    let key=label(&parts);
    let mut candidates=Vec::new();
    for &tour in TOURS.iter().filter(|&&t|t!="No tour") {
        let terms=words(tour);
        if years.iter().any(|year| !terms.contains(year)) { continue; }
        let aliases: &[&str] = match tour {
            "1980 Tour"=> &["prespeakspell","presas","compositionofsound"],
            "1981 Tour"=> &["speakspell","sas"],
            "1982-1983 A Broken Frame Tour"=> &["abf","brokenframe"],
            "1983-1984 Construction Time Again Tour"=> &["cta"],
            "1984-1985 Some Great Reward Tour"=> &["sgr"],
            "1986 Black Celebration Tour"=> &["bc"],
            "1987-1988 Music For The Masses Tour"=> &["mftm"],
            "1990 World Violation Tour"=> &["wvt"],
            "1998 The Singles Tour"=> &["singles","singles8698"],
            "2005-2006 Touring The Angel"=> &["tta"],
            "2009-2010 Tour Of The Universe"=> &["totu","universe"],
            "2013-2014 Delta Machine Tour"=> &["dmt"],
            "2017-2018 Global Spirit Tour"=> &["gst","spirit"],
            "2023-2024 Memento Mori Tour"=> &["mm","mmt"],
            _=>&[],
        };
        let exact = !key.is_empty() && key==label(&terms);
        let early = matches!(tour,"1980 Tour"|"1981 Tour") && key.is_empty() &&
            !years.is_empty() && parts.iter().any(|s| s=="tour");
        if exact || early || aliases.contains(&key.as_str()) {
            candidates.push((tour, if exact {80} else {65} + if years.is_empty(){0}else{10}));
        }
    }
    if candidates.len()==1 {candidates.pop()} else {None}
}

// Walk only organization folders. A recognized release folder can contain
// thousands of tracks and is never itself a candidate.
pub fn detect(root: &str, assigned: &TourFolders) -> Result<Detection,String> {
    let mut output=Detection::default();
    for (tour,path) in assigned {
        if state::tour_destination(root,Path::new(path)).is_err() {output.missing.insert(tour.clone());}
    }
    let base=Path::new(root);
    let mut todo=vec![(base.to_owned(),0usize)];
    let mut scores:BTreeMap<&str,Vec<(u8,String)>>=BTreeMap::new();
    let mut visited=0;
    while let Some((dir,depth))=todo.pop() {
        visited+=1;
        if visited>3000 {output.skipped+=todo.len()+1; break;}
        let entries=match fs::read_dir(&dir) {
            Ok(dir)=>dir,
            Err(e) if depth==0=>return Err(format!("Cannot open the recording folder. {e}")),
            Err(_)=>{output.skipped+=1; continue;}
        };
        let mut evidence:BTreeMap<&str,BTreeSet<String>>=BTreeMap::new();
        for entry in entries {
            let Ok(entry)=entry else {output.skipped+=1;continue};
            let Ok(meta)=entry.metadata() else {output.skipped+=1;continue};
            if crate::util::is_reparse(meta.file_attributes()) {continue;}
            let name=entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') || (!meta.is_dir() && !name.ends_with(".zip")) {continue;}
            // A concert with several sources is not itself a tour assignment.
            if meta.is_dir() && links::dated_title(&name) { continue; }
            let tour=Metadata::parse(&name).tour;
            if tour!=UNKNOWN && name.contains('.') {
                evidence.entry(tour).or_default().insert(name.trim_end_matches(".zip").to_string());
                continue;
            }
            if meta.is_dir() && depth<4 && !(name.contains('.') && name.contains('-') &&
                name.bytes().filter(u8::is_ascii_digit).count()>=8) {
                todo.push((entry.path(),depth+1));
            }
        }
        if depth==0 {continue;}
        let Some(name)=dir.file_name().and_then(|n|n.to_str()) else {continue};
        let mut best=named_tour(name);
        if let Some((tour,score))=best {
            if evidence.contains_key(tour) {best=Some((tour,score+5));}
        } else if evidence.len()==1 {
            let (&tour,items)=evidence.first_key_value().unwrap();
            // Content alone can suggest an unconventional name. Never infer
            // a mapping from a single show or from a folder of mixed tours.
            if items.len()>=3 && !words(name).iter().any(|w| matches!(w.as_str(),
                "misc"|"incoming"|"downloads"|"unsorted"|"temp"|"solo"|"gahan"|"gore"|"other")) {
                best=Some((tour,45));
            }
        }
        if let Some((tour,score))=best {
            let relative=dir.strip_prefix(base).unwrap().to_string_lossy().into_owned();
            scores.entry(tour).or_default().push((score,relative));
        }
    }
    for (tour,mut entries) in scores {
        entries.sort_unstable_by(|a,b| b.0.cmp(&a.0));
        if entries.len()>1 && entries[0].0==entries[1].0 {
            output.ambiguous.insert(tour.to_owned());
        } else {
            output.matches.insert(tour.to_owned(),entries.remove(0).1);
        }
    }
    Ok(output)
}

pub fn relative(root:&str, chosen:&str) -> Result<String,String> {
    let base=Path::new(root);
    let folder=Path::new(chosen);
    let mut parts=folder.components();
    for parent in base.components() {
        if !parts.next().is_some_and(|p|p.as_os_str().to_string_lossy().to_lowercase()
            ==parent.as_os_str().to_string_lossy().to_lowercase()) {
            return Err("Choose a subfolder of your recording folder so the checker can find it on the next scan.".into());
        }
    }
    let path=parts.as_path();
    state::tour_destination(root,path)?;
    Ok(path.to_string_lossy().into_owned())
}

pub fn destination(options:&Options,tour:&str) -> Result<String,String> {
    if options.auto_tour && tour!=UNKNOWN {
        if let Some(relative)=options.tour_folders.get(tour) {
            return state::tour_destination(&options.folder,Path::new(relative))
                .map(|p|p.to_string_lossy().into_owned());
        }
    }
    Ok(options.folder.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sources_share_a_windows_safe_concert_name() {
        let folder = |title: &str| concert_folder(&Package { title: title.into(), ..Default::default() });
        let show = "1988-06-18 Rose Bowl, Pasadena, CA, USA";
        for leaf in ["Source 1", "Source 2", "Source 2 (alt)", "OMD Source 1"] {
            assert_eq!(folder(&format!("{show}/{leaf}")).as_deref(), Some(show));
        }
        let other = "1988-06-18 Club, Pasadena, CA, USA/Source 1";
        assert_ne!(folder(other), folder(&format!("{show}/Source 1")));
        for (page, name) in [
            ("Forced To Mode/2016-06-04 Black Beach Festival, Hecklingen, Germany/Source 2",
             "2016-06-04 Black Beach Festival, Hecklingen, Germany"),
            ("1993-09-21 Meadowlands, East Rutherford, NY, USA/Source 1",
             "1993-09-21 Meadowlands, East Rutherford, NJ, USA"),
            ("2009-04-xx CD:UK, Köln. /Source 1", "2009-04-xx CD-UK, Köln"),
            ("2024-04-08 ..\\..\\mixed?/Source 1", "2024-04-08 ..-..-mixed-"),
        ] { assert_eq!(folder(page).as_deref(), Some(name)); }
        for title in ["Summer 1980 demo tape", "Demos/Download", "show.zip",
                      "2024-04-08 Interview", "Show/Source 2", "2024-04-08 Venue/Source x"] {
            assert!(folder(title).is_none());
        }
    }

    #[test]
    fn names_years_aliases_and_ambiguity() {
        for (folder,title) in [
            ("01 - Pre Speak And Spell Tour 1980","1980 Tour"),
            ("02 – Speak & Spell Tour 1981","1981 Tour"),
            ("03 - See You Tour 1982","1982 See You Tour"),
            ("04 - A Broken Frame Tour 1982 - 1983","1982-1983 A Broken Frame Tour"),
            ("17_DM_Delta-Machine_2013_2014","2013-2014 Delta Machine Tour"),
            ("19 - Memento Mori Tour","2023-2024 Memento Mori Tour"),
            ("1987-1988 MFTM","1987-1988 Music For The Masses Tour"),
            ("TOtU","2009-2010 Tour Of The Universe"),
            ("01 - A Night With Martin L. Gore (2003)","2003 A Night With Martin L. Gore"),
        ] {assert_eq!(named_tour(folder).map(|p|p.0),Some(title),"{folder}");}
        for name in ["1982","1980","Misc","Memento Mori 2017","previews","1982 tour"] {
            assert_eq!(named_tour(name),None,"{name}");
        }
    }

    #[test]
    fn detection_manual_and_safe_destination() {
        let root=std::env::temp_dir().join(crate::util::guid_hex());
        let base=root.to_str().unwrap();
        for name in ["A/MMT","B/MMT","Solo/Paper Monsters","Unlabelled",".dmlive-job.work/Exciter"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        for date in ["1993-09-21","1993-09-22","1993-09-23","1993-09-24","1993-09-25","1993-09-26","1993-09-28","1993-09-29"] {
            fs::write(root.join(format!("Unlabelled/dm{date}.aud.zip")),b"zip").unwrap();
        }
        let concert = root.join("1988-06-18 Rose Bowl, Pasadena, CA, USA");
        fs::create_dir(&concert).unwrap();
        for n in 1..=4 {
            fs::write(concert.join(format!("dm1988-06-18.aud.{n}.zip")), b"zip").unwrap();
        }
        let scan=detect(base,&TourFolders::new()).unwrap();
        assert!(!scan.matches.contains_key("1987-1988 Music For The Masses Tour"));
        assert!(scan.ambiguous.contains("2023-2024 Memento Mori Tour"));
        assert!(!scan.matches.contains_key("2001 Exciter Tour"));
        assert_eq!(scan.matches["2003 Paper Monsters Tour"],r"Solo\Paper Monsters");
        assert_eq!(scan.matches["1993 Devotional Tour"],"Unlabelled");
        let mut opts=Options {folder:base.into(),..Default::default()};
        let tour="2023-2024 Memento Mori Tour";
        let chosen=root.join(r"A\MMT");
        opts.tour_folders.insert(tour.into(),relative(base,chosen.to_str().unwrap()).unwrap());
        assert_eq!(destination(&opts,tour).unwrap(),base);
        opts.auto_tour=true;
        assert_eq!(destination(&opts,tour).unwrap(),chosen.to_str().unwrap());
        assert_eq!(destination(&opts,UNKNOWN).unwrap(),base);
        assert!(relative(base,root.parent().unwrap().to_str().unwrap()).is_err());
        assert!(state::tour_destination(base,Path::new("../")).is_err());
        fs::remove_dir(&chosen).unwrap();
        assert!(destination(&opts,tour).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
