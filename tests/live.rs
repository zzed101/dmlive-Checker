//! Live tests against dmlive.wiki and media.dmlive.wiki. These are ignored by
//! default; run them explicitly with `cargo test --release --test live -- --ignored --nocapture`.

use dmlive_checker::archive;
use dmlive_checker::links;
use dmlive_checker::net;
use dmlive_checker::state::Job;
use dmlive_checker::transfer::Transfer;
use dmlive_checker::util;
use std::fs;
use std::time::Instant;

#[test]
#[ignore = "live network test"]
fn live_inventory_paginates() {
    let started = Instant::now();
    let pages = std::sync::atomic::AtomicI32::new(0);
    let result = links::index(
        |url| match net::block_on(net::fetch_wiki_text(url)) {
            Ok((body, _diag)) => Ok(body),
            Err(f) => Err(f),
        },
        |page| {
            pages.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            println!("  page {page} ...");
        },
        0,
    );
    match result {
        Ok(packages) => {
            println!(
                "live inventory: {} packages from {} pages in {:.2}s",
                packages.len(),
                pages.load(std::sync::atomic::Ordering::SeqCst),
                started.elapsed().as_secs_f64()
            );
            assert_eq!(pages.load(std::sync::atomic::Ordering::SeqCst), 3, "expected 3 index pages");
            assert!(packages.len() > 1000, "only {} packages", packages.len());
            let mut names = std::collections::HashSet::new();
            for p in &packages {
                assert!(p.url.starts_with("https://media.dmlive.wiki/downloads/"), "{}", p.url);
                assert!(p.name.to_lowercase().ends_with(".zip"), "{}", p.name);
                assert!(names.insert(p.name.to_lowercase()), "duplicate {}", p.name);
                assert!(p.page.is_some() && !p.title.is_empty());
            }
            let first = packages
                .iter()
                .find(|p| p.name == "dm1980-10-30.aud.unknown.unknown.flac1644.zip")
                .expect("first recording present");
            println!("  title: {}  source: {:?}", first.display_title(), first.source());
            assert_eq!(first.title, "1980-10-30 Bridge House, London, England, UK/Source 1");
        }
        Err(f) => panic!("live index failed: {}\n{}", f.message, f.details),
    }
}

#[test]
#[ignore = "live network test (downloads about 47 MiB)"]
fn live_download_package() {
    let name = "mlg1998-10-09.aud.unknown.unknown.mp3192.zip";
    let root = std::env::temp_dir().join(format!("dmlive-live-{}", util::guid_hex()));
    fs::create_dir_all(&root).unwrap();
    let job = Job::new(
        format!("https://media.dmlive.wiki/downloads/{name}"),
        name.into(),
        root.to_string_lossy().into_owned(),
        false,
    );
    let started = Instant::now();
    let t = Transfer::new(&job, 4);
    let shared = t.shared();
    let th = std::thread::spawn(move || t.run());
    loop {
        if th.is_finished() {
            break;
        }
        println!(
            "  {}  {:.1}%  ({:.2} MB/s average)",
            util::size_text(shared.done()),
            shared.done() as f64 * 100.0 / shared.total().max(1) as f64,
            shared.done() as f64 / 1_048_576.0 / started.elapsed().as_secs_f64().max(0.001)
        );
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    let result = th.join().unwrap();
    match result {
        Ok(()) => {}
        Err(e) => {
            panic!(
                "live download failed: {}\n{}",
                e.message(),
                shared.diag().unwrap_or_default()
            );
        }
    }
    let target = job.target();
    let size = fs::metadata(&target).unwrap().len();
    println!(
        "downloaded {} bytes in {:.1}s -> {}",
        size,
        started.elapsed().as_secs_f64(),
        target.display()
    );
    assert_eq!(size, 47_439_442, "probed Content-Range total");
    let zip = archive::ZipArchive::open(&target).expect("valid ZIP central directory");
    println!("  entries: {}", zip.entries.len());
    assert!(!zip.entries.is_empty());
    archive::check(&target).expect("stored CRC check");
    let _ = fs::remove_dir_all(&root);
}
