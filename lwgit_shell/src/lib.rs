#![cfg(windows)]
#![allow(non_snake_case)]

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{implement, w, Error, GUID, HRESULT, Interface, PCWSTR, PSTR, Result};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOTIMPL,
    E_POINTER, HINSTANCE, HMODULE, MAX_PATH, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{
    IClassFactory, IClassFactory_Impl, IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM,
    TYMED_HGLOBAL,
};
use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};
use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP};
use windows::Win32::System::Registry::{
    RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, IContextMenu, IContextMenu_Impl, IShellExtInit, IShellExtInit_Impl,
    SHChangeNotify, SHGetPathFromIDListW, CMF_DEFAULTONLY, CMINVOKECOMMANDINFO, GCS_HELPTEXTA,
    GCS_HELPTEXTW, GCS_VALIDATEA, GCS_VALIDATEW, GCS_VERBA, GCS_VERBW, HDROP, SHCNE_ASSOCCHANGED,
    SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{InsertMenuW, HMENU, MF_BYPOSITION, MF_STRING};

/// Fixed COM CLSID for LWGit Windows Explorer Context Menu Handler:
/// `{8F4C7B2A-6E1D-4A93-B5C8-2D9E1F3A7C41}`
pub const CLSID_LWGIT_CONTEXT_MENU: GUID =
    GUID::from_u128(0x8F4C7B2A_6E1D_4A93_B5C8_2D9E1F3A7C41);
const CLSID_STR: &str = "{8F4C7B2A-6E1D-4A93-B5C8-2D9E1F3A7C41}";

static DLL_MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static DLL_REF_COUNT: AtomicU32 = AtomicU32::new(0);

/// Walk up parent directories looking for a `.git` directory or `.git` file (worktrees/submodules).
fn find_git_repo_root(dir: &Path) -> Option<PathBuf> {
    for ancestor in dir.ancestors() {
        if ancestor.join(".git").exists() {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

fn current_dll_path() -> Option<PathBuf> {
    let hmod = HMODULE(DLL_MODULE.load(Ordering::Acquire));
    if hmod.0.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(hmod, &mut buf) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buf[..len])))
}

fn locate_lwgit_exe() -> Option<PathBuf> {
    let dll_path = current_dll_path()?;
    let dir = dll_path.parent()?;
    let exe = dir.join("LWGit.exe");
    if exe.is_file() {
        Some(exe)
    } else {
        None
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn extract_dir_from_data_object(data_obj: &IDataObject) -> Option<PathBuf> {
    let fmt = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };

    let mut stg: STGMEDIUM = unsafe { data_obj.GetData(&fmt).ok()? };
    let result = unsafe {
        let hdrop = HDROP(stg.u.hGlobal.0);
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
        if count != 1 {
            None
        } else {
            let char_len = DragQueryFileW(hdrop, 0, None) as usize;
            if char_len == 0 {
                None
            } else {
                let mut buf = vec![0u16; char_len + 1];
                let copied = DragQueryFileW(hdrop, 0, Some(&mut buf)) as usize;
                if copied == 0 {
                    None
                } else {
                    let p = PathBuf::from(OsString::from_wide(&buf[..copied]));
                    if p.is_dir() {
                        Some(p)
                    } else {
                        None
                    }
                }
            }
        }
    };
    unsafe { ReleaseStgMedium(&mut stg) };
    result
}

fn extract_dir_from_pidl(pidl: *const ITEMIDLIST) -> Option<PathBuf> {
    if pidl.is_null() {
        return None;
    }
    let mut buf = [0u16; MAX_PATH as usize];
    let ok = unsafe { SHGetPathFromIDListW(pidl, &mut buf).as_bool() };
    if !ok {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    let p = PathBuf::from(OsString::from_wide(&buf[..len]));
    if p.is_dir() {
        Some(p)
    } else {
        None
    }
}

#[implement(IShellExtInit, IContextMenu)]
struct LwGitContextMenu {
    target_dir: Mutex<Option<PathBuf>>,
}

impl LwGitContextMenu {
    fn new() -> Self {
        DLL_REF_COUNT.fetch_add(1, Ordering::Relaxed);
        Self {
            target_dir: Mutex::new(None),
        }
    }
}

impl Drop for LwGitContextMenu {
    fn drop(&mut self) {
        DLL_REF_COUNT.fetch_sub(1, Ordering::Relaxed);
    }
}

impl IShellExtInit_Impl for LwGitContextMenu_Impl {
    fn Initialize(
        &self,
        pidlfolder: *const ITEMIDLIST,
        pdtobj: Option<&IDataObject>,
        _hkeyprogid: HKEY,
    ) -> Result<()> {
        let candidate = pdtobj
            .and_then(extract_dir_from_data_object)
            .or_else(|| extract_dir_from_pidl(pidlfolder));

        let valid_dir = candidate.filter(|dir| find_git_repo_root(dir).is_some());
        if let Ok(mut guard) = self.target_dir.lock() {
            *guard = valid_dir;
        }
        Ok(())
    }
}

impl IContextMenu_Impl for LwGitContextMenu_Impl {
    fn QueryContextMenu(
        &self,
        hmenu: HMENU,
        indexmenu: u32,
        idcmdfirst: u32,
        _idcmdlast: u32,
        uflags: u32,
    ) -> Result<()> {
        // Do not add items when Explorer is only querying the default double-click action.
        if (uflags & CMF_DEFAULTONLY) != 0 {
            return Ok(());
        }

        let has_git = self
            .target_dir
            .lock()
            .ok()
            .map(|g| g.is_some())
            .unwrap_or(false);
        if !has_git {
            // Return S_OK (0 items added) so the menu item stays completely hidden.
            return Ok(());
        }

        unsafe {
            InsertMenuW(
                hmenu,
                indexmenu,
                MF_BYPOSITION | MF_STRING,
                idcmdfirst as usize,
                w!("LWGit: Git Log"),
            )?;
        }

        // COM IContextMenu::QueryContextMenu MUST return MAKE_HRESULT(SEVERITY_SUCCESS, 0, count)
        // where count = 1 (one menu item added at offset 0).
        // windows-rs maps `Err(Error::from_hresult(HRESULT(1)))` directly to raw HRESULT(1).
        Err(Error::from_hresult(HRESULT(1)))
    }

    fn InvokeCommand(&self, pici: *const CMINVOKECOMMANDINFO) -> Result<()> {
        if pici.is_null() {
            return Err(Error::from_hresult(E_INVALIDARG));
        }

        let info = unsafe { &*pici };
        let verb_ptr = info.lpVerb.0 as usize;
        let is_our_cmd = if (verb_ptr >> 16) == 0 {
            (verb_ptr & 0xFFFF) == 0
        } else {
            let cstr = unsafe { std::ffi::CStr::from_ptr(info.lpVerb.0 as *const i8) };
            cstr.to_str()
                .map(|s| s.eq_ignore_ascii_case("lwgit_log"))
                .unwrap_or(false)
        };

        if !is_our_cmd {
            return Err(Error::from_hresult(E_INVALIDARG));
        }

        let target_dir = self
            .target_dir
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;

        let exe_path = locate_lwgit_exe().ok_or_else(|| Error::from_hresult(E_FAIL))?;

        Command::new(&exe_path)
            .arg(&target_dir)
            .spawn()
            .map_err(|_| Error::from_hresult(E_FAIL))?;

        Ok(())
    }

    fn GetCommandString(
        &self,
        idcmd: usize,
        utype: u32,
        _preserved: *const u32,
        pszname: PSTR,
        cchmax: u32,
    ) -> Result<()> {
        if idcmd != 0 {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        if utype == GCS_VALIDATEW || utype == GCS_VALIDATEA {
            return Ok(());
        }
        if pszname.0.is_null() || cchmax == 0 {
            return Err(Error::from_hresult(E_INVALIDARG));
        }

        match utype {
            GCS_HELPTEXTW => {
                write_wide_buf(pszname.0 as *mut u16, cchmax as usize, "Open Git Log in LWGit");
                Ok(())
            }
            GCS_VERBW => {
                write_wide_buf(pszname.0 as *mut u16, cchmax as usize, "lwgit_log");
                Ok(())
            }
            GCS_HELPTEXTA => {
                write_ascii_buf(pszname.0, cchmax as usize, "Open Git Log in LWGit");
                Ok(())
            }
            GCS_VERBA => {
                write_ascii_buf(pszname.0, cchmax as usize, "lwgit_log");
                Ok(())
            }
            _ => Err(Error::from_hresult(E_NOTIMPL)),
        }
    }
}

fn write_wide_buf(dst: *mut u16, max_chars: usize, text: &str) {
    if max_chars == 0 {
        return;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let copy_len = wide.len().min(max_chars - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, copy_len);
        *dst.add(copy_len) = 0;
    }
}

fn write_ascii_buf(dst: *mut u8, max_chars: usize, text: &str) {
    if max_chars == 0 {
        return;
    }
    let bytes = text.as_bytes();
    let copy_len = bytes.len().min(max_chars - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, copy_len);
        *dst.add(copy_len) = 0;
    }
}

#[implement(IClassFactory)]
struct LwGitClassFactory;

impl LwGitClassFactory {
    fn new() -> Self {
        DLL_REF_COUNT.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for LwGitClassFactory {
    fn drop(&mut self) {
        DLL_REF_COUNT.fetch_sub(1, Ordering::Relaxed);
    }
}

impl IClassFactory_Impl for LwGitClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&windows::core::IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        if ppvobject.is_null() || riid.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        unsafe { *ppvobject = std::ptr::null_mut() };

        if punkouter.is_some() {
            return Err(Error::from_hresult(CLASS_E_NOAGGREGATION));
        }

        let handler: IShellExtInit = LwGitContextMenu::new().into();
        unsafe { handler.query(riid, ppvobject).ok() }
    }

    fn LockServer(&self, flock: BOOL) -> Result<()> {
        if flock.as_bool() {
            DLL_REF_COUNT.fetch_add(1, Ordering::Relaxed);
        } else {
            DLL_REF_COUNT.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    hinst_dll: HINSTANCE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> BOOL {
    if fdw_reason == DLL_PROCESS_ATTACH {
        DLL_MODULE.store(hinst_dll.0, Ordering::Release);
        let _ = DisableThreadLibraryCalls(HMODULE(hinst_dll.0));
    }
    BOOL(1)
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || rclsid.is_null() || riid.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();

    if *rclsid != CLSID_LWGIT_CONTEXT_MENU {
        return CLASS_E_CLASSNOTAVAILABLE;
    }

    let factory: IClassFactory = LwGitClassFactory::new().into();
    factory.query(riid, ppv)
}

#[no_mangle]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    if DLL_REF_COUNT.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

fn reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<()> {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()?;
    }

    let name_w = value_name.map(to_wide_null);
    let name_ptr = name_w
        .as_ref()
        .map(|v| PCWSTR(v.as_ptr()))
        .unwrap_or(PCWSTR::null());

    let data_w = to_wide_null(data);
    let data_bytes = unsafe {
        std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2)
    };
    let res = unsafe { RegSetValueExW(hkey, name_ptr, 0, REG_SZ, Some(data_bytes)).ok() };
    unsafe {
        let _ = windows::Win32::System::Registry::RegCloseKey(hkey);
    }
    res
}

#[no_mangle]
pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
    let Some(dll_path) = current_dll_path() else {
        return E_FAIL;
    };
    let dll_str = dll_path.to_string_lossy();

    let clsid_key = format!(r"Software\Classes\CLSID\{CLSID_STR}");
    let inproc_key = format!(r"Software\Classes\CLSID\{CLSID_STR}\InprocServer32");

    let steps = [
        reg_set_sz(&clsid_key, None, "LWGit Context Menu Handler"),
        reg_set_sz(&inproc_key, None, &dll_str),
        reg_set_sz(&inproc_key, Some("ThreadingModel"), "Apartment"),
        reg_set_sz(
            r"Software\Classes\Directory\shellex\ContextMenuHandlers\LWGit",
            None,
            CLSID_STR,
        ),
        reg_set_sz(
            r"Software\Classes\Directory\Background\shellex\ContextMenuHandlers\LWGit",
            None,
            CLSID_STR,
        ),
    ];

    for r in steps {
        if let Err(e) = r {
            return e.code();
        }
    }

    SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    S_OK
}

#[no_mangle]
pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
    let keys = [
        r"Software\Classes\Directory\shellex\ContextMenuHandlers\LWGit",
        r"Software\Classes\Directory\Background\shellex\ContextMenuHandlers\LWGit",
        &format!(r"Software\Classes\CLSID\{CLSID_STR}"),
    ];
    for k in keys {
        let w = to_wide_null(k);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()));
    }
    SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    S_OK
}
