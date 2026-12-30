//! ZIP validation and staged extraction with the same safety checks as the
//! reference application: path traversal, reserved device names, alternate
//! data streams, links, active content, size limits, CRC-32 and length checks.

use crate::cancel::Cancel;
use crate::links;
use crate::transfer::TransferError;
use crate::util;
use flate2::read::DeflateDecoder;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

const SIG_LOCAL: u32 = 0x0403_4b50;
const SIG_CENTRAL: u32 = 0x0201_4b50;
const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_ZIP64_EOCD: u32 = 0x0606_4b50;
const SIG_ZIP64_LOCATOR: u32 = 0x0706_4b50;

const ACTIVE_EXTENSIONS: &[&str] = &[
    ".lnk", ".hta", ".url", ".scf", ".exe", ".com", ".bat", ".cmd", ".ps1", ".vbs", ".scr", ".msi", ".js", ".dll", ".pif", ".reg",
];

const CP437_HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{00a0}";

#[derive(Debug, Clone)]
pub struct ZipEntry {
    pub name: String,
    pub flags: u16,
    pub method: u16,
    pub crc: u32,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub local_offset: u64,
    pub external_attrs: u32,
    pub dos_time: u16,
    pub dos_date: u16,
}

pub struct ZipArchive {
    file: File,
    len: u64,
    pub entries: Vec<ZipEntry>,
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]])
}

fn read_exact_at(file: &mut File, offset: u64, buf: &mut [u8]) -> Result<(), String> {
    file.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    file.read_exact(buf).map_err(|_| "Unexpected end of ZIP file.".to_string())
}

fn decode_name(flags: u16, bytes: &[u8]) -> String {
    if flags & 0x800 != 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let high: Vec<char> = CP437_HIGH.chars().collect();
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else if let Some(c) = high.get((b - 0x80) as usize) {
            out.push(*c);
        } else {
            out.push('?');
        }
    }
    out
}

impl ZipArchive {
    pub fn open(path: &Path) -> Result<ZipArchive, String> {
        Self::from_file(File::open(path).map_err(|e| e.to_string())?)
    }

    fn from_file(mut file: File) -> Result<ZipArchive, String> {
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        if len < 22 {
            return Err("End of Central Directory record could not be found.".into());
        }
        let tail_len = len.min(65557) as usize;
        let tail_start = len - tail_len as u64;
        let mut tail = vec![0u8; tail_len];
        read_exact_at(&mut file, tail_start, &mut tail)?;
        let mut eocd = None;
        if tail_len >= 22 {
            for e in (0..=tail_len - 22).rev() {
                if le32(&tail, e) == SIG_EOCD && e + 22 + le16(&tail, e + 20) as usize == tail_len {
                    eocd = Some(e);
                    break;
                }
            }
        }
        let e = match eocd {
            Some(e) => e,
            None => return Err("End of Central Directory record could not be found.".into()),
        };
        let eocd_file_off = tail_start + e as u64;
        let count16 = le16(&tail, e + 10) as u64;
        let cd_size32 = le32(&tail, e + 12) as u64;
        let cd_off32 = le32(&tail, e + 16) as u64;

        let (count, cd_size, cd_off) = if count16 == 0xffff || cd_size32 == 0xffff_ffff || cd_off32 == 0xffff_ffff {
            if eocd_file_off < 20 {
                return Err("Missing ZIP64 locator.".into());
            }
            let mut loc = [0u8; 20];
            read_exact_at(&mut file, eocd_file_off - 20, &mut loc)?;
            if le32(&loc, 0) != SIG_ZIP64_LOCATOR {
                return Err("Missing ZIP64 locator.".into());
            }
            let z64_off = le64(&loc, 8);
            let mut rec = [0u8; 56];
            read_exact_at(&mut file, z64_off, &mut rec)?;
            if le32(&rec, 0) != SIG_ZIP64_EOCD {
                return Err("Missing ZIP64 end record.".into());
            }
            let entries_total = le64(&rec, 32);
            let z64_size = le64(&rec, 40);
            let z64_off_cd = le64(&rec, 48);
            let c = if count16 == 0xffff { entries_total } else { count16 };
            let s = if cd_size32 == 0xffff_ffff { z64_size } else { cd_size32 };
            let o = if cd_off32 == 0xffff_ffff { z64_off_cd } else { cd_off32 };
            (c, s, o)
        } else {
            (count16, cd_size32, cd_off32)
        };

        if count > 1_000_000 || cd_size > 512 * 1024 * 1024 {
            return Err("Bad ZIP directory.".into());
        }
        if cd_off.checked_add(cd_size).map_or(true, |end| end > len) {
            return Err("Bad ZIP directory.".into());
        }
        let mut dir = vec![0u8; cd_size as usize];
        if cd_size > 0 {
            read_exact_at(&mut file, cd_off, &mut dir)?;
        }
        let mut entries = Vec::with_capacity(count as usize);
        let mut pos = 0usize;
        for _ in 0..count {
            if pos + 46 > dir.len() || le32(&dir, pos) != SIG_CENTRAL {
                return Err("Bad ZIP directory.".into());
            }
            let flags = le16(&dir, pos + 8);
            let method = le16(&dir, pos + 10);
            let dos_time = le16(&dir, pos + 12);
            let dos_date = le16(&dir, pos + 14);
            let crc = le32(&dir, pos + 16);
            let mut comp_size = le32(&dir, pos + 20) as u64;
            let mut uncomp_size = le32(&dir, pos + 24) as u64;
            let name_len = le16(&dir, pos + 28) as usize;
            let extra_len = le16(&dir, pos + 30) as usize;
            let comment_len = le16(&dir, pos + 32) as usize;
            let external_attrs = le32(&dir, pos + 38);
            let mut local_offset = le32(&dir, pos + 42) as u64;
            let name_start = pos + 46;
            let extra_start = name_start + name_len;
            let next = extra_start + extra_len + comment_len;
            if next > dir.len() {
                return Err("Bad ZIP directory.".into());
            }
            // ZIP64 extended information extra field.
            let mut p = extra_start;
            while p + 4 <= extra_start + extra_len {
                let id = le16(&dir, p);
                let size = le16(&dir, p + 2) as usize;
                let data_start = p + 4;
                if data_start + size > extra_start + extra_len {
                    break;
                }
                if id == 0x0001 {
                    let mut q = data_start;
                    let end = data_start + size;
                    if uncomp_size == 0xffff_ffff && q + 8 <= end {
                        uncomp_size = le64(&dir, q);
                        q += 8;
                    }
                    if comp_size == 0xffff_ffff && q + 8 <= end {
                        comp_size = le64(&dir, q);
                        q += 8;
                    }
                    if local_offset == 0xffff_ffff && q + 8 <= end {
                        local_offset = le64(&dir, q);
                    }
                }
                p = data_start + size;
            }
            let name = decode_name(flags, &dir[name_start..name_start + name_len]);
            entries.push(ZipEntry {
                name,
                flags,
                method,
                crc,
                comp_size,
                uncomp_size,
                local_offset,
                external_attrs,
                dos_time,
                dos_date,
            });
            pos = next;
        }
        Ok(ZipArchive { file, len, entries })
    }

    /// Validates the local file header and returns the offset of entry data.
    fn local_data(&mut self, e: &ZipEntry) -> Result<u64, String> {
        if e.local_offset.checked_add(30).map_or(true, |v| v > self.len) {
            return Err("Bad ZIP directory.".into());
        }
        let mut head = [0u8; 30];
        read_exact_at(&mut self.file, e.local_offset, &mut head)?;
        if le32(&head, 0) != SIG_LOCAL {
            return Err("Bad ZIP directory.".into());
        }
        let name_len = le16(&head, 26) as u64;
        let extra_len = le16(&head, 28) as u64;
        let data_start = e.local_offset + 30 + name_len + extra_len;
        if data_start.checked_add(e.comp_size).map_or(true, |v| v > self.len) {
            return Err("Bad ZIP directory.".into());
        }
        Ok(data_start)
    }
}

/// Validates the ZIP structure and central directory (no extraction).
pub fn check(file: &Path) -> Result<(), String> {
    let mut z = ZipArchive::open(file)?;
    if z.entries.is_empty() || z.entries.len() > 100_000 {
        return Err("Empty or excessive ZIP directory.".into());
    }
    let entries = z.entries.clone();
    for e in &entries {
        z.local_data(e)?;
    }
    Ok(())
}

fn is_symlink(e: &ZipEntry) -> bool {
    ((e.external_attrs >> 16) & 0xf000) == 0xa000 || (e.external_attrs & 0x400) != 0
}

fn is_folder(e: &ZipEntry) -> bool {
    e.name.ends_with('/') || e.name.ends_with('\\')
}

fn entry_file_name(raw: &str) -> &str {
    match raw.rfind(|c| c == '/' || c == '\\') {
        Some(i) => &raw[i + 1..],
        None => raw,
    }
}

fn parts(e: &ZipEntry) -> Result<Vec<String>, String> {
    let replaced = e.name.replace('\\', "/");
    let trimmed = replaced.strip_suffix('/').unwrap_or(&replaced);
    let names: Vec<String> = trimmed.split('/').map(|s| s.to_string()).collect();
    if names.len() > 128 || names.iter().any(|x| !links::file_name_ok(x)) || is_symlink(e) {
        return Err(format!("Unsafe or unsupported ZIP entry: {}", e.name));
    }
    Ok(names)
}

fn extension_of(path: &str) -> String {
    let name = entry_file_name(path);
    match name.rfind('.') {
        Some(i) if i + 1 < name.len() => name[i..].to_lowercase(),
        _ => String::new(),
    }
}

fn dos_to_systemtime(date: u16, time: u16) -> Option<SystemTime> {
    let day = (date & 0x1f) as u16;
    let month = ((date >> 5) & 0x0f) as u16;
    let year = ((date >> 9) & 0x7f) as u16 + 1980;
    let sec = ((time & 0x1f) * 2) as u16;
    let min = ((time >> 5) & 0x3f) as u16;
    let hour = ((time >> 11) & 0x1f) as u16;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    unsafe {
        let local = SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDayOfWeek: 0,
            wDay: day,
            wHour: hour,
            wMinute: min,
            wSecond: sec,
            wMilliseconds: 0,
        };
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        if TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) == 0 {
            return None;
        }
        let mut ft: FILETIME = std::mem::zeroed();
        if SystemTimeToFileTime(&utc, &mut ft) == 0 {
            return None;
        }
        let ticks_1601 = ((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64) as i64;
        let unix_100 = ticks_1601 - 116_444_736_000_000_000;
        if unix_100 < 0 {
            return None;
        }
        let secs = (unix_100 / 10_000_000) as u64;
        let nanos = ((unix_100 % 10_000_000) * 100) as u32;
        Some(UNIX_EPOCH + Duration::new(secs, nanos))
    }
}

fn unpack<R: Read>(
    mut src: R,
    dst: &mut File,
    entry: &ZipEntry,
    display_name: &str,
    cancel: &Cancel,
    tick: &mut dyn FnMut(u64),
) -> Result<(), TransferError> {
    let mut buf = vec![0u8; 128 * 1024];
    let mut hasher = crc32fast::Hasher::new();
    let mut written: u64 = 0;
    loop {
        if cancel.is_cancelled() {
            return Err(TransferError::Stopped);
        }
        let n = src
            .read(&mut buf)
            .map_err(|e| TransferError::Failed(format!("Could not read ZIP data: {e}")))?;
        if n == 0 {
            break;
        }
        if written + n as u64 > entry.uncomp_size {
            return Err(TransferError::Failed("Unexpected expanded size.".into()));
        }
        hasher.update(&buf[..n]);
        dst.write_all(&buf[..n])
            .map_err(|e| TransferError::Failed(format!("Could not write extracted data: {e}")))?;
        written += n as u64;
        tick(written);
    }
    if written != entry.uncomp_size || hasher.finalize() != entry.crc {
        return Err(TransferError::Failed(format!("CRC or length mismatch: {display_name}")));
    }
    Ok(())
}

// Keep the same archive handle from the first read through disposition.
// Denying writes and renames prevents a swapped-in ZIP from being deleted.
type Meter<'a> = dyn FnMut(&str, u32, u32) + 'a;

fn percent(done: u128, total: u128) -> u32 {
    if total == 0 { 100 } else { (done.min(total) * 100 / total) as u32 }
}

fn verify_and_remove(
    archive: &ZipArchive, destination: &Path, paths: &[Vec<String>], strip: bool,
    cancel: &Cancel, progress: &mut Meter<'_>,
) -> Result<(), TransferError> {
    use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        SetFileInformationByHandle, FileDispositionInfo, FILE_DISPOSITION_INFO, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    let failure = |e| TransferError::Failed(format!("ZIP retained. Verification failed: {e}"));
    let mut buffer = vec![0; 128 * 1024];
    let expanded: u128 = archive.entries.iter().map(|e| e.uncomp_size as u128).sum();
    let mut processed = expanded;
    progress("Verifying extracted files", 0, 50);
    let plain = |path: &Path| -> Result<fs::Metadata, TransferError> {
        let meta = fs::symlink_metadata(path).map_err(failure)?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(TransferError::Failed("ZIP retained. Unexpected link in output.".into()));
        }
        Ok(meta)
    };
    plain(destination)?;
    for (entry, parts) in archive.entries.iter().zip(paths) {
        let mut path = destination.to_owned();
        for part in &parts[usize::from(strip)..] {
            path.push(part);
            plain(&path)?;
        }
        if is_folder(entry) {
            if !path.is_dir() || entry.uncomp_size != 0 {
                return Err(TransferError::Failed("ZIP retained. Unexpected directory entry.".into()));
            }
            continue;
        }
        let label = format!("Verifying {}", entry_file_name(&entry.name));
        let mut last = None;
        let mut f = OpenOptions::new().read(true).share_mode(1).open(&path).map_err(failure)?;
        let mut crc = crc32fast::Hasher::new();
        let mut len = 0u64;
        loop {
            if cancel.is_cancelled() { return Err(TransferError::Stopped); }
            let n = f.read(&mut buffer).map_err(failure)?;
            if n == 0 { break; }
            len += n as u64;
            crc.update(&buffer[..n]);
            processed += n as u128;
            let file = percent(len as u128, entry.uncomp_size as u128);
            if last != Some(file) {
                progress(&label, file, percent(processed, expanded * 2));
                last = Some(file);
            }
        }
        if len != entry.uncomp_size || crc.finalize() != entry.crc {
            return Err(TransferError::Failed(format!("ZIP retained. Verification failed for {}.", entry.name)));
        }
    }
    if cancel.is_cancelled() { return Err(TransferError::Stopped); }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    if unsafe { SetFileInformationByHandle(archive.file.as_raw_handle(), FileDispositionInfo,
        (&disposition as *const FILE_DISPOSITION_INFO).cast(), std::mem::size_of_val(&disposition) as u32) } == 0 {
        return Err(TransferError::Failed(format!("Files verified. ZIP retained: {}", std::io::Error::last_os_error())));
    }
    Ok(())
}

fn extract_inner(
    archive: &Path,
    delete_zip: bool,
    destination: &Path,
    tmp: &Path,
    reviewed: Option<(u64,u64,u64)>,
    cancel: &Cancel,
    progress: &mut Meter<'_>,
) -> Result<(), TransferError> {
    let mut z = if delete_zip {
        // GENERIC_READ | DELETE, FILE_SHARE_READ. Still extract if deletion is denied.
        match OpenOptions::new().access_mode(0x8001_0000).share_mode(1).open(archive) {
            Ok(f) => ZipArchive::from_file(f),
            Err(_) => ZipArchive::open(archive),
        }
    } else { ZipArchive::open(archive) }.map_err(TransferError::Failed)?;
    if let Some(expected) = reviewed {
        use std::os::windows::fs::MetadataExt;
        let m = z.file.metadata().map_err(|e| TransferError::Failed(e.to_string()))?;
        if expected != (m.creation_time(),m.last_write_time(),m.file_size()) {
            return Err(TransferError::Failed("ZIP changed after review. Scan again.".into()));
        }
    }
    let file_len = z.len;
    if z.entries.is_empty() || z.entries.len() > 100_000 {
        return Err(TransferError::Failed("Unexpected file count.".into()));
    }
    let entries = z.entries.clone();
    let mut paths: Vec<Vec<String>> = Vec::with_capacity(entries.len());
    for e in &entries {
        paths.push(parts(e).map_err(TransferError::Failed)?);
    }
    let stem = destination
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let strip = entries.iter().enumerate().all(|(i, e)| {
        let names = &paths[i];
        !names.is_empty()
            && names[0].eq_ignore_ascii_case(&stem)
            && (names.len() > 1 || is_folder(e))
    });
    let expanded: u128 = entries.iter().map(|e| e.uncomp_size as u128).sum();
    let limit = (512u128 * 1024 * 1024).max(file_len as u128 * 100);
    if expanded > limit {
        return Err(TransferError::Failed(
            "Unusually large expansion. Inspect the saved ZIP manually.".into(),
        ));
    }
    let tmp_abs = util::normalize_full_path(&tmp.to_string_lossy()).to_lowercase();
    let prefix = format!("{tmp_abs}\\");
    let mut processed = 0u128;
    let total = if delete_zip { expanded * 2 } else { expanded };
    let mut files = 0usize;
    for (i, e) in entries.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(TransferError::Stopped);
        }
        let parts_all = &paths[i];
        let parts: &[String] = if strip { &parts_all[1..] } else { &parts_all[..] };
        if parts.is_empty() {
            continue;
        }
        let mut full = tmp.to_path_buf();
        for p in parts {
            full.push(p);
        }
        let abs = util::normalize_full_path(&full.to_string_lossy());
        if !abs.to_lowercase().starts_with(&prefix) {
            return Err(TransferError::Failed("Path outside staging directory.".into()));
        }
        let path = std::path::PathBuf::from(&abs);
        if is_folder(e) {
            fs::create_dir_all(&path)
                .map_err(|err| TransferError::Failed(format!("Could not create folder: {err}")))?;
            continue;
        }
        let base_name = entry_file_name(&e.name);
        let ext = extension_of(base_name);
        if !ext.is_empty() && ACTIVE_EXTENSIONS.contains(&ext.as_str()) {
            return Err(TransferError::Failed(format!(
                "ZIP retained. Active content requires manual review: {base_name}"
            )));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| TransferError::Failed(format!("Could not create folder: {err}")))?;
        }
        let label = format!("{} of {}  ·  {}", i + 1, entries.len(), base_name);
        let mut last = None;
        let mut tick = |written: u64| {
            let file = percent(written as u128, e.uncomp_size as u128);
            if last != Some(file) {
                progress(&label, file, percent(processed + written as u128, total));
                last = Some(file);
            }
        };
        tick(0);
        if e.flags & 1 != 0 {
            return Err(TransferError::Failed("Encrypted ZIP entries are not supported.".into()));
        }
        if e.method != 0 && e.method != 8 {
            return Err(TransferError::Failed(
                "The archive entry uses an unsupported compression method.".into(),
            ));
        }
        let data_start = z.local_data(e).map_err(TransferError::Failed)?;
        let mut dst = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&path)
            .map_err(|err| TransferError::Failed(format!("Could not create extracted file: {err}")))?;
        {
            z.file.seek(SeekFrom::Start(data_start)).map_err(|err| TransferError::Failed(err.to_string()))?;
            let limited = (&mut z.file).take(e.comp_size);
            if e.method == 0 {
                unpack(limited, &mut dst, e, base_name, cancel, &mut tick)?;
            } else {
                let mut decoder = DeflateDecoder::new(limited);
                unpack(&mut decoder, &mut dst, e, base_name, cancel, &mut tick)?;
            }
        }
        if let Some(t) = dos_to_systemtime(e.dos_date, e.dos_time) {
            let _ = dst.set_times(fs::FileTimes::new().set_modified(t));
        }
        processed += e.uncomp_size as u128;
        files += 1;
    }
    if files == 0 {
        return Err(TransferError::Failed("Archive contains no files.".into()));
    }
    if cancel.is_cancelled() {
        return Err(TransferError::Stopped);
    }
    fs::rename(tmp, destination).map_err(|err| {
        TransferError::Failed(format!("Could not publish the extracted folder: {err}"))
    })?;
    if delete_zip { verify_and_remove(&z, destination, &paths, strip, cancel, progress)?; }
    Ok(())
}

/// Extracts `archive` into `destination`, staging everything in `work` first.
pub fn extract(
    archive: &Path,
    destination: &Path,
    work: &Path,
    cancel: &Cancel,
    progress: &mut dyn FnMut(&str),
) -> Result<(), TransferError> {
    extract_download(archive, destination, work, cancel, progress, false)
}

pub fn extract_download(
    archive: &Path, destination: &Path, work: &Path, cancel: &Cancel,
    progress: &mut dyn FnMut(&str), delete_zip: bool,
) -> Result<(), TransferError> {
    extract_reviewed(archive, destination, work, cancel, &mut |label, file, _| {
        if file == 0 { progress(label); }
    }, delete_zip, None)
}

pub fn extract_reviewed(
    archive: &Path, destination: &Path, work: &Path, cancel: &Cancel,
    progress: &mut Meter<'_>, delete_zip: bool, reviewed: Option<(u64,u64,u64)>,
) -> Result<(), TransferError> {
    if destination.try_exists().map_err(|e| TransferError::Failed(e.to_string()))? {
        return Err(TransferError::Failed(
            "ZIP saved. Destination exists, so extraction was skipped.".into(),
        ));
    }
    let tmp = work.join(util::guid_hex());
    fs::create_dir_all(work).map_err(|e| TransferError::Failed(e.to_string()))?;
    fs::create_dir(&tmp)
        .map_err(|e| TransferError::Failed(format!("Could not create staging folder: {e}")))?;
    let result = extract_inner(archive, delete_zip, destination, &tmp, reviewed, cancel, progress);
    if result.is_err() && tmp.exists() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dmlive-arch-{tag}-{}", util::guid_hex()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn verified_deletion_checks_the_published_files() {
        for mode in ["success", "modified", "cancel", "missing"] {
            let root = temp_root(mode);
            let zip = root.join("show.zip");
            let dest = root.join("show");
            let file = dest.join("audio").join("b.flac");
            fs::write(&zip, stored_zip(&[("show/a.txt", b"one", None),
                ("show/audio/b.flac", b"two", None)])).unwrap();
            let cancel = Cancel::new();
            let result = extract_download(&zip, &dest, &root, &cancel, &mut |msg| {
                if msg.starts_with("Verifying") {
                    match mode {
                        "modified" => fs::write(&file, b"bad").unwrap(),
                        "missing" => fs::remove_file(&file).unwrap(),
                        "cancel" => cancel.cancel(),
                        _ => (),
                    }
                }
            }, true);
            assert_eq!(result.is_ok(), mode == "success", "{mode}: {result:?}");
            assert_eq!(zip.exists(), mode != "success");
            assert!(dest.join("a.txt").is_file());
            fs::remove_dir_all(root).unwrap();
        }
    }

    /// Minimal stored ZIP writer for tests (with optional extra bytes, raw
    /// name bytes and external attributes).
    fn stored_zip(entries: &[(&str, &[u8], Option<Vec<u8>>)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, alt_name) in entries {
            let raw_name: &[u8] = alt_name.as_deref().unwrap_or(name.as_bytes());
            let flags: u16 = if alt_name.is_some() { 0 } else { 0x800 };
            let crc = {
                let mut h = crc32fast::Hasher::new();
                h.update(data);
                h.finalize()
            };
            let off = out.len() as u32;
            out.extend_from_slice(&SIG_LOCAL.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(raw_name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(raw_name);
            out.extend_from_slice(data);
            central.extend_from_slice(&SIG_CENTRAL.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&flags.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(raw_name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&off.to_le_bytes());
            central.extend_from_slice(raw_name);
        }
        let cd_off = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&SIG_EOCD.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn as_zip64(normal: &[u8]) -> Vec<u8> {
        let e = normal.len() - 22;
        let mut out = normal[..e].to_vec();
        let entries = le16(normal, e + 10) as u64;
        let cd_size = le32(normal, e + 12) as u64;
        let cd_off = le32(normal, e + 16) as u64;
        out.extend_from_slice(&SIG_ZIP64_EOCD.to_le_bytes());
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&entries.to_le_bytes());
        out.extend_from_slice(&entries.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&SIG_ZIP64_LOCATOR.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(e as u64).to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&SIG_EOCD.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0xffffu16.to_le_bytes());
        out.extend_from_slice(&0xffffu16.to_le_bytes());
        out.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
        out.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn cp437_table_has_128_entries() {
        assert_eq!(CP437_HIGH.chars().count(), 128);
    }

    #[test]
    fn blocks_unsafe_entries_and_bad_crc() {
        let root = temp_root("unsafe");
        let path = root.join("test.zip");
        let dest = root.join("test");
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        let bytes = b"test archive data 0123456789";
        for name in ["../bad.txt", "C:/where.txt", "./folder/test.txt", "inside/x.txt:stream", "sub/CON.txt", "helper.exe"] {
            fs::write(&path, stored_zip(&[(name, bytes, None)])).unwrap();
            let r = extract(&path, &dest, &work, &Cancel::new(), &mut |_| {});
            match r {
                Err(TransferError::Failed(m)) => {
                    if name == "helper.exe" {
                        assert!(m.contains("Active content requires manual review: helper.exe"), "{m}");
                    } else {
                        assert!(m.contains("Unsafe or unsupported ZIP entry"), "{m}");
                    }
                }
                other => panic!("expected rejection for {name}: {:?}", other.err().map(|e| e.to_string())),
            }
        }
        // Wrong CRC.
        let mut damaged = stored_zip(&[("safe.txt", bytes, None)]);
        let pos = (0..damaged.len() - 4).find(|&i| le32(&damaged, i) == SIG_CENTRAL).unwrap();
        damaged[pos + 16] ^= 127;
        fs::write(&path, &damaged).unwrap();
        let r = extract(&path, &dest, &work, &Cancel::new(), &mut |_| {});
        assert!(matches!(r, Err(TransferError::Failed(ref m)) if m.contains("CRC or length mismatch: safe.txt")));
        assert!(!dest.exists());

        // Non-ZIP data rejected by check.
        fs::write(&path, vec![0u8; 4000]).unwrap();
        assert!(check(&path).unwrap_err().contains("End of Central Directory record"));

        // Symlink entry rejected.
        let mut link_zip = stored_zip(&[("link", b"target", None)]);
        // Patch central directory external attributes (offset depends on one entry).
        let cd = (0..link_zip.len() - 4).find(|&i| le32(&link_zip, i) == SIG_CENTRAL).unwrap();
        link_zip[cd + 38..cd + 42].copy_from_slice(&(0xa1ffu32 << 16).to_le_bytes());
        fs::write(&path, &link_zip).unwrap();
        let r = extract(&path, &dest, &work, &Cancel::new(), &mut |_| {});
        assert!(matches!(r, Err(TransferError::Failed(ref m)) if m.contains("Unsafe or unsupported ZIP entry")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn progress_counts_bytes_and_verification() {
        let root = temp_root("meter");
        let archive = root.join("source.zip");
        let large = vec![1u8; 256 * 1024];
        fs::write(&archive, stored_zip(&[("a.bin", &large, None), ("b.bin", &large, None)])).unwrap();
        let mut events = Vec::new();
        extract_reviewed(&archive, &root.join("dest"), &root.join("work"), &Cancel::new(),
            &mut |_, file, zip| events.push((file, zip)), true, None).unwrap();
        assert!(events.contains(&(50, 12)));
        assert!(events.contains(&(100, 50)));
        assert!(events.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        assert_eq!(events.last(), Some(&(100, 100)));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extracts_and_unwraps_matching_folder_with_zip64() {
        let root = temp_root("extract");
        let path = root.join("test.zip");
        let dest = root.join("test");
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        let bytes = b"test archive data 0123456789";
        fs::write(&path, stored_zip(&[("test/sub/data.txt", bytes, None)])).unwrap();
        extract(&path, &dest, &work, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(fs::read(dest.join("sub").join("data.txt")).unwrap(), bytes);
        // Existing destination is protected.
        let r = extract(&path, &dest, &work, &Cancel::new(), &mut |_| {});
        assert!(matches!(r, Err(TransferError::Failed(ref m)) if m.contains("Destination exists")));

        let z64 = root.join("z64.zip");
        fs::write(&z64, as_zip64(&stored_zip(&[("x.txt", bytes, None)]))).unwrap();
        check(&z64).unwrap();
        let big = root.join("zip64");
        extract(&z64, &big, &work, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(fs::read(big.join("x.txt")).unwrap(), bytes);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deflated_entries_round_trip() {
        use flate2::write::DeflateEncoder;
        let root = temp_root("deflate");
        let path = root.join("d.zip");
        let dest = root.join("d");
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        let data = b"hello deflated archive data 0123456789 hello deflated archive data";
        let mut enc = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data).unwrap();
        let compressed = enc.finish().unwrap();
        let crc = {
            let mut h = crc32fast::Hasher::new();
            h.update(data);
            h.finalize()
        };
        let name = b"data/file.txt";
        let mut out = Vec::new();
        out.extend_from_slice(&SIG_LOCAL.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x800u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&compressed);
        let cd_off = out.len() as u32;
        let mut cd = Vec::new();
        cd.extend_from_slice(&SIG_CENTRAL.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0x800u16.to_le_bytes());
        cd.extend_from_slice(&8u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(name);
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&SIG_EOCD.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        fs::write(&path, &out).unwrap();
        check(&path).unwrap();
        extract(&path, &dest, &work, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(fs::read(dest.join("data").join("file.txt")).unwrap(), data);
        let _ = fs::remove_dir_all(&root);
    }
}
