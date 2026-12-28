//! Small platform and formatting helpers.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::CoCreateGuid;
use windows_sys::Win32::System::Time::*;
use windows_sys::Win32::UI::Shell::SHGetFolderPathW;

pub const TICKS_AT_UNIX_EPOCH: i64 = 621_355_968_000_000_000;
const TICKS_TO_FILETIME: i64 = 504_911_232_000_000_000;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end]).to_string_lossy().into_owned()
}

pub fn from_wide_os(buf: &[u16]) -> OsString {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end])
}

/// Generates a GUID in the 32-digit lowercase form used by the reference app.
pub fn guid_hex() -> String {
    unsafe {
        let mut g: GUID = std::mem::zeroed();
        if CoCreateGuid(&mut g) != 0 {
            // Extremely unlikely fallback: time and address based value.
            let t = now_ticks() as u64;
            let p = &g as *const _ as u64;
            return format!("{t:016x}{p:016x}");
        }
        let mut s = format!("{:08x}{:04x}{:04x}", g.data1, g.data2, g.data3);
        for b in g.data4 {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }
}

pub fn now_ticks() -> i64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    TICKS_AT_UNIX_EPOCH + d.as_secs() as i64 * 10_000_000 + (d.subsec_nanos() / 100) as i64
}

fn shell_folder(csidl: i32) -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    let hr = unsafe { SHGetFolderPathW(std::ptr::null_mut(), csidl, std::ptr::null_mut(), 0, buf.as_mut_ptr()) };
    if hr == 0 {
        Some(PathBuf::from(from_wide_os(&buf)))
    } else {
        None
    }
}

pub fn local_app_data() -> PathBuf {
    if let Ok(v) = std::env::var("LOCALAPPDATA") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    shell_folder(0x001c).unwrap_or_else(|| PathBuf::from("."))
}

pub fn user_profile() -> PathBuf {
    if let Ok(v) = std::env::var("USERPROFILE") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    shell_folder(0x0028).unwrap_or_else(|| PathBuf::from("."))
}

pub fn app_data_dir() -> PathBuf {
    local_app_data().join("dmlive Checker")
}

pub fn exe_path() -> String {
    let mut buf = vec![0u16; 1024];
    loop {
        let n = unsafe {
            windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        } as usize;
        if n == 0 {
            return String::new();
        }
        if n < buf.len() {
            return from_wide(&buf[..n]);
        }
        buf.resize(buf.len() * 2, 0);
    }
}

fn to_filetime(ticks: i64) -> FILETIME {
    let ft = ticks.saturating_sub(TICKS_TO_FILETIME).max(0) as u64;
    FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 }
}

fn ticks_to_local_systemtime(ticks: i64) -> SYSTEMTIME {
    unsafe {
        let ft = to_filetime(ticks);
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut utc) == 0 {
            return std::mem::zeroed();
        }
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return utc;
        }
        local
    }
}

/// Formats a UTC tick value as the local short date and time ("g" in .NET).
pub fn format_local_short(ticks: i64) -> String {
    format_local(ticks, false)
}

/// Formats a UTC tick value as the local long date and time ("f" in .NET).
pub fn format_local_long(ticks: i64) -> String {
    format_local(ticks, true)
}

fn format_local(ticks: i64, long_date: bool) -> String {
    let st = ticks_to_local_systemtime(ticks);
    unsafe {
        let mut date = [0u16; 128];
        let flags = if long_date { DATE_LONGDATE } else { DATE_SHORTDATE };
        let n = GetDateFormatEx(
            std::ptr::null(),
            flags,
            &st,
            std::ptr::null(),
            date.as_mut_ptr(),
            date.len() as i32,
            std::ptr::null(),
        );
        let mut time = [0u16; 128];
        let m = GetTimeFormatEx(
            std::ptr::null(),
            TIME_NOSECONDS,
            &st,
            std::ptr::null(),
            time.as_mut_ptr(),
            time.len() as i32,
        );
        let d = if n > 0 { from_wide(&date[..n as usize]) } else { String::new() };
        let t = if m > 0 { from_wide(&time[..m as usize]) } else { String::new() };
        format!("{d} {t}")
    }
}

pub fn decimal_separator() -> String {
    let mut buf = [0u16; 8];
    let n = unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_SDECIMAL, buf.as_mut_ptr(), buf.len() as i32) };
    if n > 1 {
        from_wide(&buf[..n as usize])
    } else {
        ".".into()
    }
}

/// Formats a number like .NET's "N0" pattern using the user's locale.
pub fn format_int_grouped(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let sep = thousand_separator();
    let mut out = String::new();
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push_str(&sep);
        }
        out.push(ch);
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}

fn thousand_separator() -> String {
    unsafe {
        let mut buf = [0u16; 8];
        let n = GetLocaleInfoEx(std::ptr::null(), LOCALE_STHOUSAND, buf.as_mut_ptr(), buf.len() as i32);
        if n > 1 {
            from_wide(&buf[..n as usize])
        } else {
            ",".into()
        }
    }
}

/// Formats with the "0.#" pattern (comma decimal separator on this locale).
pub fn fmt_0_hash(v: f64) -> String {
    let tenths = (v * 10.0).round() as i64;
    if tenths % 10 == 0 {
        format!("{}", tenths / 10)
    } else {
        format!("{}{}{}", tenths / 10, decimal_separator(), (tenths % 10).abs())
    }
}

fn fmt_fixed(v: f64, digits: usize) -> String {
    let scale = 10f64.powi(digits as i32);
    let scaled = (v * scale).round() as i64;
    let sign = if scaled < 0 { "-" } else { "" };
    let a = scaled.abs();
    if digits == 0 {
        return format!("{sign}{a}");
    }
    let div = 10i64.pow(digits as u32);
    format!("{sign}{}{}{:0width$}", a / div, decimal_separator(), a % div, width = digits)
}

/// Formats with the "0.0" pattern.
pub fn fmt_0_0(v: f64) -> String {
    fmt_fixed(v, 1)
}

/// Formats with the "0.00" pattern.
pub fn fmt_0_00(v: f64) -> String {
    fmt_fixed(v, 2)
}

/// Formats a byte count the same way as the reference application.
pub fn size_text(n: i64) -> String {
    if n < 0 {
        return "—".into();
    }
    let mut val = n as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < 4 {
        val /= 1024.0;
        idx += 1;
    }
    let num = if idx == 0 {
        fmt_fixed(val, 0)
    } else if idx >= 3 {
        fmt_0_00(val)
    } else {
        fmt_0_0(val)
    };
    format!("{num} {}", ["B", "KiB", "MiB", "GiB", "TiB"][idx])
}

pub fn format_eta(seconds: i64) -> String {
    if seconds < 1 {
        return String::new();
    }
    let days = seconds / 86_400;
    let h = (seconds % 86_400) / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    if days > 0 {
        format!("{days}.{h:02}:{m:02}:{s:02}")
    } else if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Atomically replaces `path`, optionally keeping the previous file as `.bak`.
pub fn atomic_write<F>(path: &Path, backup: bool, write: F) -> io::Result<()>
where
    F: FnOnce(&mut File) -> io::Result<()>,
{
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".{}.tmp", guid_hex()));
    let tmp = PathBuf::from(tmp_os);
    let result = (|| -> io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        write(&mut f)?;
        f.flush()?;
        f.sync_all()?;
        drop(f);
        if path.exists() {
            let src = wide(&tmp.to_string_lossy());
            let dst = wide(&path.to_string_lossy());
            let bak_path = {
                let mut b = path.as_os_str().to_os_string();
                b.push(".bak");
                b
            };
            let bak = wide(&bak_path.to_string_lossy());
            let ok = unsafe {
                ReplaceFileW(
                    dst.as_ptr(),
                    src.as_ptr(),
                    if backup { bak.as_ptr() } else { std::ptr::null() },
                    REPLACEFILE_IGNORE_MERGE_ERRORS,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        } else {
            std::fs::rename(&tmp, path)
        }
    })();
    let _ = std::fs::remove_file(&tmp);
    result
}

/// Returns the normalized absolute path (GetFullPathName), without a trailing
/// separator unless it is a drive root.
pub fn normalize_full_path(input: &str) -> String {
    let w = wide(input);
    let mut buf = vec![0u16; 512];
    loop {
        let n = unsafe { GetFullPathNameW(w.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), std::ptr::null_mut()) } as usize;
        if n == 0 {
            return input.to_string();
        }
        if n < buf.len() {
            let mut p = from_wide(&buf[..n]);
            while p.len() > 3 && (p.ends_with('\\') || p.ends_with('/')) {
                p.pop();
            }
            if p.len() == 2 && p.as_bytes()[1] == b':' {
                p.push('\\');
            }
            return p;
        }
        buf.resize(n + 1, 0);
    }
}

/// Equivalent of Path.IsPathRooted for the paths accepted by the app.
pub fn is_path_rooted(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() {
        return false;
    }
    if b[0] == b'\\' || b[0] == b'/' {
        return true;
    }
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

pub fn file_attrs(path: &Path) -> io::Result<u32> {
    use std::os::windows::fs::MetadataExt;
    // Inspect the entry itself so a junction cannot masquerade as its target.
    Ok(std::fs::symlink_metadata(path)?.file_attributes())
}

pub fn is_reparse(attrs: u32) -> bool {
    attrs & 0x400 != 0
}

pub fn copy_to_clipboard(owner: windows_sys::Win32::Foundation::HWND, text: &str) -> bool {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    if owner.is_null() || text.is_empty() { return false; }
    let data = wide(text);
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
        if h.is_null() { return false; }
        let ptr = GlobalLock(h) as *mut u16;
        if ptr.is_null() { GlobalFree(h); return false; }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        GlobalUnlock(h);
        if OpenClipboard(owner) == 0 { GlobalFree(h); return false; }
        const CF_UNICODETEXT: u32 = 13;
        let copied = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, h).is_null();
        if !copied { GlobalFree(h); }
        CloseClipboard();
        copied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_convert_to_local_time() {
        // 2026-12-27 13:15:00 UTC
        let ticks = 639_339_741_000_000_000i64;
        // Compare numeric fields with the host's conversion. Local date
        // patterns, time zones, separators and 12/24 hour clocks all vary.
        let utc = SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 27, wHour: 13, wMinute: 15,
            ..Default::default() };
        let mut expected = SYSTEMTIME::default();
        assert_ne!(unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut expected) }, 0);
        let local = ticks_to_local_systemtime(ticks);
        let fields = |s: SYSTEMTIME| (s.wYear, s.wMonth, s.wDay, s.wHour, s.wMinute, s.wSecond);
        assert_eq!(fields(local), fields(expected));
        let short = format_local_short(ticks);
        assert!(!short.trim().is_empty());
        assert_ne!(short, format_local_short(ticks + 60 * 10_000_000));
    }

    #[test]
    fn sizes_and_etas_format() {
        assert_eq!(size_text(-1), "—");
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(1023), "1023 B");
        assert!(size_text(1024).starts_with("1"));
        assert!(size_text(151 * 1024 * 1024 + 400 * 1024).contains("MiB"));
        assert_eq!(format_eta(0), "");
        assert_eq!(format_eta(65), "01:05");
        assert_eq!(format_eta(3661), "01:01:01");
        assert_eq!(format_eta(90061), "1.01:01:01");
    }

    #[test]
    fn guid_shape() {
        let g = guid_hex();
        assert_eq!(g.len(), 32);
        assert!(g.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn path_helpers() {
        assert!(is_path_rooted("C:\\x"));
        assert!(is_path_rooted("C:relative"));
        assert!(is_path_rooted("\\\\server\\share"));
        assert!(!is_path_rooted("folder\\x"));
        let p = normalize_full_path("C:\\Development\\Projects\\dmlive Checker\\..\\x\\");
        assert!(p.ends_with("\\x"), "{p}");
        assert_eq!(normalize_full_path("C:\\"), "C:\\");
    }
}
