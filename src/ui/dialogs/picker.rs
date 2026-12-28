//! The standard Explorer dialog keeps the address bar and Shell folder commands.
//! windows-sys supplies COM entry points but not these two interface vtables.
use super::{error_box, is_dark};
use crate::util;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{HWND, ERROR_CANCELLED};
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::Shell::*;

type Ptr = *mut c_void;
const OPEN_DIALOG: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
const SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);

#[repr(C)]
struct Unknown {
    _query_and_add_ref: [usize; 2],
    release: unsafe extern "system" fn(Ptr) -> u32,
}

#[repr(C)]
struct Dialog {
    _unknown: Unknown,
    show: unsafe extern "system" fn(Ptr, HWND) -> HRESULT,
    _file_types_and_events: [usize; 5],
    set_options: unsafe extern "system" fn(Ptr, FILEOPENDIALOGOPTIONS) -> HRESULT,
    get_options: unsafe extern "system" fn(Ptr, *mut FILEOPENDIALOGOPTIONS) -> HRESULT,
    _default_folder: usize,
    set_folder: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    _selection_and_name: [usize; 4],
    set_title: unsafe extern "system" fn(Ptr, *const u16) -> HRESULT,
    _button_and_label: [usize; 2],
    get_result: unsafe extern "system" fn(Ptr, *mut Ptr) -> HRESULT,
}

#[repr(C)]
struct Item {
    _unknown: Unknown,
    _bind_and_parent: [usize; 2],
    display_name: unsafe extern "system" fn(Ptr, SIGDN, *mut *mut u16) -> HRESULT,
}

struct Interface(Ptr);
impl Drop for Interface {
    fn drop(&mut self) {
        unsafe { ((**self.0.cast::<*const Unknown>()).release)(self.0); }
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize(); } }
}

// PreferredAppMode is optional and its ordinal had a different signature
// before Windows 10 1903. Scope the preference to the modal Shell session.
type SetMode = unsafe extern "system" fn(i32) -> i32;
struct Mode(SetMode, i32);
impl Drop for Mode {
    fn drop(&mut self) { unsafe { (self.0)(self.1); } }
}

unsafe fn shell_mode() -> Option<Mode> {
    #[link(name = "ntdll")]
    extern "system" { fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32; }
    let mut info = OSVERSIONINFOW::default();
    info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    if RtlGetVersion(&mut info) != 0 || info.dwBuildNumber < 18362 { return None; }
    let lib = GetModuleHandleW(windows_sys::core::w!("uxtheme.dll"));
    if lib.is_null() { return None; }
    let set: SetMode = std::mem::transmute(GetProcAddress(lib, 135usize as *const u8)?);
    Some(Mode(set, set(if is_dark() { 2 } else { 3 })))
}

fn check(hr: HRESULT) -> Result<(), HRESULT> {
    if hr < 0 { Err(hr) } else { Ok(()) }
}

unsafe fn select(owner: HWND, initial: &str, prompt: &str) -> Result<String, HRESULT> {
    check(CoInitializeEx(null_mut(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32))?;
    let _apartment = Apartment;
    let _theme = shell_mode();
    let mut raw = null_mut();
    check(CoCreateInstance(&FileOpenDialog, null_mut(), CLSCTX_INPROC_SERVER, &OPEN_DIALOG, &mut raw))?;
    let dialog = Interface(raw);
    let api = &**dialog.0.cast::<*const Dialog>();
    let mut flags = 0;
    check((api.get_options)(raw, &mut flags))?;
    check((api.set_options)(raw, flags | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM
        | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT))?;
    check((api.set_title)(raw, util::wide(prompt).as_ptr()))?;
    if !initial.is_empty() {
        let mut start = null_mut();
        if SHCreateItemFromParsingName(util::wide(initial).as_ptr(), null_mut(),
            &SHELL_ITEM, &mut start) >= 0 {
            let item = Interface(start);
            // An offline drive should not prevent choosing a replacement.
            (api.set_folder)(raw, item.0);
        }
    }
    check((api.show)(raw, owner))?;
    let mut result = null_mut();
    check((api.get_result)(raw, &mut result))?;
    let item = Interface(result);
    let mut path = null_mut();
    let shell = &**item.0.cast::<*const Item>();
    check((shell.display_name)(item.0, SIGDN_FILESYSPATH, &mut path))?;
    let mut len = 0;
    while *path.add(len) != 0 { len += 1; }
    let selected = String::from_utf16(std::slice::from_raw_parts(path, len));
    CoTaskMemFree(path.cast());
    selected.map_err(|_| windows_sys::Win32::Foundation::E_INVALIDARG)
}

pub(super) unsafe fn folder_browse(owner: HWND, initial: &str, prompt: &str) -> Option<String> {
    let state = super::OwnerState::capture(owner);
    let result = select(owner, initial, prompt);
    state.restore(state.active());
    match result {
        Ok(path) => Some(path),
        Err(hr) if hr as u32 == 0x80070000 | ERROR_CANCELLED => None,
        Err(hr) => {
            error_box(owner, &format!("Windows could not select the folder (0x{hr:08X})."));
            None
        }
    }
}
