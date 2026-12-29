//! Transfer tests against a real loopback HTTP server through reqwest.

mod common;

use common::{pseudo_random, stored_zip, TestServer};
use dmlive_checker::state::Job;
use dmlive_checker::transfer::{Transfer, TransferError};
use dmlive_checker::util;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dmlive-xfer-{tag}-{}", util::guid_hex()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_job(name: &str, root: &PathBuf, extract: bool) -> Job {
    Job::new(
        format!("https://media.dmlive.wiki/downloads/{}", dmlive_checker::links::escape_data_string(name)),
        name.into(),
        root.to_string_lossy().into_owned(),
        extract,
    )
}

fn wait_until(mut cond: impl FnMut() -> bool, secs: u64) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    cond()
}

#[test]
fn concurrent_ranges_pause_resume_and_extract() {
    let raw = pseudo_random(6 * 1024 * 1024, 73);
    let zip = stored_zip("album/data.bin", &raw);
    let server = TestServer::start(zip.clone());
    let root = temp_root("ranges");
    server.state.slow.store(true, Ordering::SeqCst);
    let destination = root.join("Tours").join("1993 Devotional Tour");
    fs::create_dir_all(&destination).unwrap();
    let mut job = make_job("download.zip", &destination, true);
    job.collection = Some(root.to_string_lossy().into_owned());
    let t = Transfer::with_endpoint(&job, 3, Some(server.base_url()));
    let shared = t.shared();
    let th = thread::spawn(move || t.run());
    let started = wait_until(
        || shared.done() > 1_200_000 || th.is_finished(),
        10,
    );
    assert!(started, "transfer did not start");
    if th.is_finished() {
        let r = th.join().unwrap();
        panic!("transfer finished too early: {:?}", r.err().map(|e| e.message()));
    }
    assert!(server.state.peak.load(Ordering::SeqCst) >= 2, "expected concurrent range requests");
    shared.pause();
    let res = th.join().unwrap();
    assert!(matches!(res, Err(TransferError::Stopped)), "pause should stop with Stopped: {:?}", res.err().map(|e| e.message()));
    let paused_done = shared.done();
    assert!(paused_done > 0 && paused_done < zip.len() as i64, "partial progress {paused_done}");
    assert!(!job.target().exists());

    server.state.slow.store(false, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(150));
    server.reset_traffic();
    let resumed = Transfer::with_endpoint(&job, 1, Some(server.base_url()));
    resumed.run().unwrap();
    let traffic = server.state.traffic.load(Ordering::SeqCst);
    let remaining = zip.len() - paused_done as usize;
    assert!(traffic >= remaining, "resumed traffic {traffic} < remaining {remaining}");
    assert!(traffic < zip.len(), "resume downloaded the whole package again ({traffic})");
    assert!(!root.join("download.zip").exists());
    assert!(!root.join("download").exists());
    assert_eq!(fs::read(job.target()).unwrap(), zip, "published ZIP differs");
    assert_eq!(fs::read(job.folder().join("album").join("data.bin")).unwrap(), raw);
    assert!(!job.work().exists(), "staging folder should be removed");

    let again = Transfer::with_endpoint(&job, 1, Some(server.base_url()));
    let err = again.run().unwrap_err();
    assert!(err.message().contains("File already exists. Nothing was overwritten."), "{}", err.message());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn server_without_ranges_streams_once() {
    let raw = pseudo_random(300_000, 5);
    let zip = stored_zip("one.bin", &raw);
    let server = TestServer::start(zip.clone());
    let root = temp_root("single");
    server.state.no_ranges.store(true, Ordering::SeqCst);
    let job = make_job("single.zip", &root, false);
    let t = Transfer::with_endpoint(&job, 4, Some(server.base_url()));
    t.run().unwrap();
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    assert!(server.state.peak.load(Ordering::SeqCst) <= 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn missing_validator_falls_back_to_one_stream() {
    let raw = pseudo_random(200_000, 9);
    let zip = stored_zip("one.bin", &raw);
    let server = TestServer::start(zip.clone());
    let root = temp_root("notag");
    server.state.no_tag.store(true, Ordering::SeqCst);
    let job = make_job("no-tag.zip", &root, false);
    let t = Transfer::with_endpoint(&job, 3, Some(server.base_url()));
    t.run().unwrap();
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn probe_416_falls_back_to_single_request() {
    let raw = pseudo_random(100_000, 11);
    let zip = stored_zip("one.bin", &raw);
    let server = TestServer::start(zip.clone());
    let root = temp_root("416");
    server.state.respond_416_probe.store(true, Ordering::SeqCst);
    let job = make_job("p416.zip", &root, false);
    let t = Transfer::with_endpoint(&job, 2, Some(server.base_url()));
    t.run().unwrap();
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn incorrect_range_corrupt_data_and_changed_validator_are_refused() {
    let raw = pseudo_random(600_000, 3);
    let zip = stored_zip("one.bin", &raw);

    // Bad Content-Range.
    let server = TestServer::start(zip.clone());
    let root = temp_root("badrange");
    server.state.bad_range.store(true, Ordering::SeqCst);
    let job = make_job("range.zip", &root, false);
    let err = Transfer::with_endpoint(&job, 2, Some(server.base_url())).run().unwrap_err();
    assert!(err.message().contains("Unexpected byte range. Retry to recheck the package."), "{}", err.message());
    drop(server);
    let _ = fs::remove_dir_all(&root);

    // Non-ZIP data.
    let server = TestServer::start(zip.clone());
    let root = temp_root("badzip");
    server.state.bad_zip.store(true, Ordering::SeqCst);
    let job = make_job("corrupt.zip", &root, false);
    let err = Transfer::with_endpoint(&job, 2, Some(server.base_url())).run().unwrap_err();
    assert!(!err.message().is_empty());
    assert!(!job.target().exists());
    drop(server);
    let _ = fs::remove_dir_all(&root);

    // Server ignores If-Range.
    let server = TestServer::start(zip.clone());
    let root = temp_root("ignorecond");
    server.state.ignore_condition.store(true, Ordering::SeqCst);
    let job = make_job("changed.zip", &root, false);
    let err = Transfer::with_endpoint(&job, 2, Some(server.base_url())).run().unwrap_err();
    assert!(err.message().contains("Unexpected byte range"), "{}", err.message());
    drop(server);
    let _ = fs::remove_dir_all(&root);

    // Encoded ZIP response refused.
    let server = TestServer::start(zip.clone());
    let root = temp_root("gzip");
    server.state.gzip_encoding.store(true, Ordering::SeqCst);
    let job = make_job("encoded.zip", &root, false);
    let err = Transfer::with_endpoint(&job, 1, Some(server.base_url())).run().unwrap_err();
    assert!(err.message().contains("Encoded ZIP response refused."), "{}", err.message());
    drop(server);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn changed_etag_restarts_instead_of_splicing_versions() {
    let raw = pseudo_random(5 * 1024 * 1024, 39);
    let zip = stored_zip("album/data.bin", &raw);
    let server = TestServer::start(zip.clone());
    let root = temp_root("etag");
    server.state.slow.store(true, Ordering::SeqCst);
    let job = make_job("etag.zip", &root, false);
    let t = Transfer::with_endpoint(&job, 1, Some(server.base_url()));
    let shared = t.shared();
    let th = thread::spawn(move || t.run());
    assert!(wait_until(|| shared.done() > 400_000 || th.is_finished(), 5));
    shared.pause();
    let _ = th.join().unwrap();
    thread::sleep(Duration::from_millis(150));
    server.state.slow.store(false, Ordering::SeqCst);
    server.reset_traffic();
    *server.state.etag.lock().unwrap() = "\"v2\"".into();
    let resumed = Transfer::with_endpoint(&job, 2, Some(server.base_url()));
    resumed.run().unwrap();
    let traffic = server.state.traffic.load(Ordering::SeqCst);
    assert!(traffic >= zip.len(), "changed ETag must restart the transfer ({traffic})");
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn redirects_are_followed_and_unexpected_hosts_refused() {
    let raw = pseudo_random(120_000, 7);
    let zip = stored_zip("one.bin", &raw);
    let server = TestServer::start(zip.clone());
    let root = temp_root("redirect");
    server.state.redirects.store(2, Ordering::SeqCst);
    let job = make_job("redir.zip", &root, false);
    let t = Transfer::with_endpoint(&job, 2, Some(server.base_url()));
    t.run().unwrap();
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    let diag = t.shared().diag();
    let _ = diag;
    drop(t);

    let root2 = temp_root("redirect-evil");
    server.state.redirect_evil.store(true, Ordering::SeqCst);
    let job2 = make_job("evil.zip", &root2, false);
    let err = Transfer::with_endpoint(&job2, 1, Some(server.base_url())).run().unwrap_err();
    assert!(err.message().contains("Unexpected download redirect."), "{}", err.message());
    let diag = format!("{:?}", err);
    let _ = diag;
    drop(server);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&root2);
}

#[test]
fn failure_diagnostics_include_chain_status_and_redirects() {
    let raw = pseudo_random(50_000, 13);
    let zip = stored_zip("one.bin", &raw);
    let server = TestServer::start(zip.clone());
    let root = temp_root("diag");
    server.state.redirects.store(1, Ordering::SeqCst);
    server.state.redirect_evil.store(false, Ordering::SeqCst);
    // Redirect once, then the server is configured to send a bad range.
    server.state.bad_range.store(true, Ordering::SeqCst);
    let mut job = make_job("diag.zip", &root, false);
    job.url.push_str("?access_token=secret-for-test");
    let t = Transfer::with_endpoint(&job, 1, Some(server.base_url()));
    let err = t.run().unwrap_err();
    assert!(err.message().contains("Unexpected byte range"), "{}", err.message());
    let details = t.shared().diag().expect("diagnostics recorded");
    assert!(!details.contains("secret-for-test"));
    assert!(details.contains("Request URL: https://media.dmlive.wiki/downloads/diag.zip"), "{details}");
    assert!(details.contains("Request log:"), "{details}");
    assert!(details.contains("redirect 302 ->"), "{details}");
    assert!(details.contains("HTTP status: HTTP 206 Partial Content"), "{details}");
    assert!(details.contains("TLS error: no"), "{details}");
    assert!(details.contains("Result: Unexpected byte range. Retry to recheck the package."), "{details}");
    // Redirect history count should be at least 1.
    assert!(details.contains("Redirect history: 1 redirect(s) followed"), "{details}");
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn reused_staging_folder_from_foreign_owner_is_rejected() {
    let root = temp_root("owner");
    let job = make_job("foreign.zip", &root, false);
    let work = job.work();
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("owner"), "someone-else").unwrap();
    let server = TestServer::start(stored_zip("x.bin", b"data"));
    let err = Transfer::with_endpoint(&job, 1, Some(server.base_url())).run().unwrap_err();
    assert!(err.message().contains("Unrecognized staging folder."), "{}", err.message());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn routed_job_restarts_after_publication_before_extraction() {
    // Simulate exit after ZIP publication. No network request is necessary.
    let root=temp_root("tour-restart");
    let tour=root.join("Tour");
    fs::create_dir(&tour).unwrap();
    let mut job=make_job("local.zip",&tour,true);
    job.collection=Some(root.to_string_lossy().into_owned());
    let zip=stored_zip("notes.txt",b"fixture");
    stage_published(&job, &zip);
    Transfer::new(&job,1).run().unwrap();
    assert_eq!(fs::read(job.target()).unwrap(),zip);
    assert_eq!(fs::read(tour.join("local/notes.txt")).unwrap(),b"fixture");
    assert!(!root.join("local").exists());
    assert!(!root.join("local.zip").exists());
    assert!(!job.work().exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn verified_cleanup_survives_queue_restore_and_keeps_existing_files() {
    use dmlive_checker::state::{from_xml, to_xml, State};
    let root = temp_root("delete-zip");
    let mut state = State::default();
    state.settings.extract = true;
    state.settings.delete_zip = true;
    state.settings.auto_update = false;
    state.settings.skipped_version = "2.12.0".into();
    for file in ["new.zip", "conflict.zip"] {
        let mut job = make_job(file, &root, true);
        job.delete_zip = true;
        state.jobs.push(job);
    }
    let restored = from_xml(&to_xml(&state)).unwrap();
    assert!(restored.settings.delete_zip);
    assert!(!restored.settings.auto_update);
    assert_eq!(restored.settings.skipped_version, "2.12.0");
    let zip = stored_zip("notes.txt", b"fixture");
    let job = &restored.jobs[0];
    stage_published(job, &zip);
    Transfer::new(job, 1).run().unwrap();
    assert!(!job.target().exists());
    assert_eq!(fs::read(job.folder().join("notes.txt")).unwrap(), b"fixture");
    let job = &restored.jobs[1];
    fs::create_dir(job.folder()).unwrap();
    fs::write(job.folder().join("notes.txt"), b"keep").unwrap();
    stage_published(job, &zip);
    assert!(Transfer::new(job, 1).run().is_err());
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    assert_eq!(fs::read(job.folder().join("notes.txt")).unwrap(), b"keep");
    fs::remove_dir_all(root).unwrap();
}

fn stage_published(job: &Job, zip: &[u8]) {
    fs::create_dir(job.work()).unwrap();
    fs::write(job.work().join("owner"),&job.id).unwrap();
    fs::write(job.work().join("published"),zip.len().to_string()).unwrap();
    fs::write(job.target(),zip).unwrap();
}

#[test]
fn concurrent_sources_create_one_folder_and_extract_separately() {
    check_concert_transfers(false);
}

#[test]
fn concurrent_sources_resume_after_publication() {
    check_concert_transfers(true);
}

fn check_concert_transfers(resume: bool) {
    let root = temp_root("concert");
    let tour = root.join("Memento Mori");
    fs::create_dir(&tour).unwrap();
    let show = tour.join("2024-04-08 Lanxess-Arena, Cologne, Germany");
    let zip = stored_zip("notes.txt", b"fixture");
    let server = (!resume).then(|| TestServer::start(zip.clone()));
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
    let mut tasks = Vec::new();
    for name in ["s1.zip", "s1-video.zip", "s2.zip"] {
        let mut job = make_job(name, &show, name != "s1-video.zip");
        job.collection = Some(root.to_string_lossy().into_owned());
        job.concert = true;
        let endpoint = server.as_ref().map(TestServer::base_url);
        let queued = job.clone();
        let start = barrier.clone();
        let fixture = zip.clone();
        tasks.push((job, thread::spawn(move || {
            start.wait();
            if resume {
                queued.prepare_destination().unwrap();
                stage_published(&queued, &fixture);
            }
            Transfer::with_endpoint(&queued, 1, endpoint).run()
        })));
    }
    for (job, task) in tasks {
        task.join().unwrap().unwrap();
        assert_eq!(fs::read(job.target()).unwrap(), zip);
        if job.extract {
            assert_eq!(fs::read(job.folder().join("notes.txt")).unwrap(), b"fixture");
        } else {
            assert!(!job.folder().exists());
        }
        assert!(!job.work().exists());
        assert!(!tour.join(&job.name).exists());
    }
    assert_eq!(fs::read_dir(tour).unwrap().count(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_the_concert_directory_can_be_created() {
    let root = temp_root("concert-boundary");
    let name = "2024-04-08 Arena, Cologne, Germany";
    let show = root.join(name);
    let mut job = make_job("s1.zip", &show, false);
    job.concert = true;
    assert!(job.prepare_destination().is_err());
    job.collection = Some(root.to_string_lossy().into_owned());
    fs::write(&show, b"keep").unwrap();
    assert!(job.prepare_destination().is_err());
    assert_eq!(fs::read(&show).unwrap(), b"keep");
    fs::remove_file(&show).unwrap();
    job.prepare_destination().unwrap();
    job.prepare_destination().unwrap();
    assert!(show.is_dir());
    for bad in ["missing", "..", ".dmlive-job.work"] {
        job.root = root.join(bad).join(name).to_string_lossy().into_owned();
        assert!(job.prepare_destination().is_err());
    }
    assert!(!root.join("missing").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn retry_stalled_range_then_extract_with_live_setting() {
    let root = temp_root("timeout");
    let data = pseudo_random(2 * 1024 * 1024, 17);
    let zip = stored_zip("show/data.bin", &data);
    let server = TestServer::start(zip.clone());
    server.state.stall_once.store(true, Ordering::SeqCst);
    let mut job = make_job("show.zip", &root, false);
    let worker = Transfer::with_endpoint(&job, 3, Some(server.base_url()));
    job.active = Some(worker.shared());
    let handle = thread::spawn(move || worker.run());
    assert!(wait_until(|| job.active.as_ref().unwrap().done() > 0, 10));
    job.sync_extraction(true, true);
    assert!(job.extract && !job.delete_zip);
    handle.join().unwrap().unwrap();
    assert_eq!(fs::read(job.folder().join("data.bin")).unwrap(), data);
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    assert!(!job.work().exists());
    // Each probe costs one byte. No already received range should be resent.
    assert_eq!(server.state.traffic.load(Ordering::SeqCst) as usize, zip.len()+2);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_zip_is_local_only_and_preserved_after_restore() {
    use dmlive_checker::state::{from_xml, to_xml, State, Phase};
    let root = temp_root("saved");
    let zip = stored_zip("show/track.bin", b"fixture");
    let server = TestServer::start(zip.clone());
    let mut job = make_job("show.zip", &root, false);
    job.status = Phase::Complete;
    job.size = zip.len() as i64;
    fs::write(job.target(), &zip).unwrap();
    assert!(job.can_extract_saved());
    job.queue_saved();
    let mut state = State::default();
    state.jobs.push(job);
    let mut job = from_xml(&to_xml(&state)).unwrap().jobs.remove(0);
    job.sync_extraction(false, true);
    assert!(job.local_only && job.extract && !job.delete_zip);
    let run = || Transfer::with_endpoint(&job, 1, Some(server.base_url())).run();
    fs::remove_file(job.target()).unwrap();
    assert!(run().is_err());
    fs::write(job.target(), &zip).unwrap();
    run().unwrap();
    assert_eq!(fs::read(job.folder().join("track.bin")).unwrap(), b"fixture");
    assert!(run().is_err());
    assert_eq!(fs::read(job.target()).unwrap(), zip);
    assert_eq!(server.state.traffic.load(Ordering::SeqCst), 0);
    assert!(!job.work().exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn queue_defaults_respect_explicit_choices() {
    use dmlive_checker::state::{from_xml, to_xml, State, Phase};
    let mut state = State::default();
    for phase in [Phase::Paused, Phase::Waiting, Phase::Error, Phase::Complete] {
        let mut job = make_job("show.zip", &PathBuf::from(r"C:\Music"), false);
        job.status = phase;
        state.jobs.push(job);
    }
    state.jobs[1].extract_override = true;
    let mut saved = from_xml(&to_xml(&state)).unwrap();
    for job in &mut saved.jobs {
        job.sync_extraction(true, true);
        assert!(!job.delete_zip);
    }
    assert_eq!(saved.jobs.iter().map(|j|j.extract).collect::<Vec<_>>(), [true,false,true,false]);
}

#[test]
fn throttle_waits_before_retrying() {
    let root = temp_root("throttle");
    let server = TestServer::start(stored_zip("sample.bin", b"sample"));
    server.state.throttle_once.store(true, Ordering::SeqCst);
    let job = make_job("throttle.zip", &root, false);
    let start = Instant::now();
    Transfer::with_endpoint(&job, 5, Some(server.base_url())).run().unwrap();
    assert!(start.elapsed() >= Duration::from_secs(3));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn five_parallel_downloads_with_five_connections() {
    let root = temp_root("five");
    let zip = stored_zip("sample.bin", &pseudo_random(4 * 1024 * 1024, 73));
    let server = TestServer::start(zip.clone());
    server.state.slow.store(true, Ordering::SeqCst);
    let workers: Vec<_> = (0..5).map(|i| {
        let job = make_job(&format!("sample{i}.zip"), &root, false);
        let transfer = Transfer::with_endpoint(&job, 5, Some(server.base_url()));
        thread::spawn(move || {
            transfer.run().unwrap();
            job.target()
        })
    }).collect();
    for worker in workers {
        assert!(fs::read(worker.join().unwrap()).unwrap() == zip);
    }
    assert!(server.state.peak.load(Ordering::SeqCst) > 5);
    fs::remove_dir_all(root).unwrap();
}
