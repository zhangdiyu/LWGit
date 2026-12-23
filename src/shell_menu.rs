use std::path::PathBuf;

#[cfg(windows)]
const CLSID_STR: &str = "{8F4C7B2A-6E1D-4A93-B5C8-2D9E1F3A7C41}";

pub fn shell_dll_path() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Failed to locate LWGit.exe: {e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "Failed to determine LWGit.exe directory".to_string())?;
    Ok(dir.join("lwgit_shell.dll"))
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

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
        .ok()
        .map_err(|e| format!("RegCreateKeyExW({subkey}) failed: {e}"))?;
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

    let res = unsafe {
        RegSetValueExW(hkey, name_ptr, 0, REG_SZ, Some(data_bytes))
            .ok()
            .map_err(|e| format!("RegSetValueExW({subkey}) failed: {e}"))
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}

#[cfg(windows)]
fn reg_read_default_sz(subkey: &str) -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_VALUE_TYPE,
    };

    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let open_ok = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
    };
    if !open_ok {
        return None;
    }

    let mut val_type = REG_VALUE_TYPE(0);
    let mut byte_len: u32 = 0;
    let size_ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR::null(),
            None,
            Some(&mut val_type),
            None,
            Some(&mut byte_len),
        )
        .is_ok()
    };
    if !size_ok || byte_len == 0 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }

    let mut buf = vec![0u8; byte_len as usize];
    let read_ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR::null(),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&mut byte_len),
        )
        .is_ok()
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if !read_ok {
        return None;
    }

    let u16_slice: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&ch| ch != 0)
        .collect();
    Some(OsString::from_wide(&u16_slice).to_string_lossy().into_owned())
}

#[cfg(windows)]
pub fn is_registered() -> bool {
    let handler_val = reg_read_default_sz(
        r"Software\Classes\Directory\Background\shellex\ContextMenuHandlers\LWGit",
    );
    let inproc_val =
        reg_read_default_sz(&format!(r"Software\Classes\CLSID\{CLSID_STR}\InprocServer32"));

    matches!(handler_val.as_deref(), Some(v) if v.eq_ignore_ascii_case(CLSID_STR))
        && inproc_val
            .map(|p| std::path::Path::new(&p).is_file())
            .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn is_registered() -> bool {
    false
}

#[cfg(windows)]
pub fn register() -> Result<String, String> {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    let dll = shell_dll_path()?;
    if !dll.is_file() {
        return Err(format!(
            "lwgit_shell.dll not found next to LWGit.exe ({})",
            dll.display()
        ));
    }
    let dll_str = dll.to_string_lossy().into_owned();

    let clsid_key = format!(r"Software\Classes\CLSID\{CLSID_STR}");
    let inproc_key = format!(r"Software\Classes\CLSID\{CLSID_STR}\InprocServer32");

    reg_set_sz(&clsid_key, None, "LWGit Context Menu Handler")?;
    reg_set_sz(&inproc_key, None, &dll_str)?;
    reg_set_sz(&inproc_key, Some("ThreadingModel"), "Apartment")?;
    reg_set_sz(
        r"Software\Classes\Directory\shellex\ContextMenuHandlers\LWGit",
        None,
        CLSID_STR,
    )?;
    reg_set_sz(
        r"Software\Classes\Directory\Background\shellex\ContextMenuHandlers\LWGit",
        None,
        CLSID_STR,
    )?;

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }

    Ok(format!("Explorer context menu installed ({dll_str})"))
}

#[cfg(not(windows))]
pub fn register() -> Result<String, String> {
    Err("Explorer context menu is only supported on Windows".to_string())
}

#[cfg(windows)]
pub fn unregister() -> Result<String, String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    let clsid_key = format!(r"Software\Classes\CLSID\{CLSID_STR}");
    let keys = [
        r"Software\Classes\Directory\shellex\ContextMenuHandlers\LWGit",
        r"Software\Classes\Directory\Background\shellex\ContextMenuHandlers\LWGit",
        clsid_key.as_str(),
    ];

    for k in keys {
        let w = to_wide_null(k);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()));
        }
    }

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }

    Ok("Explorer context menu uninstalled".to_string())
}

#[cfg(not(windows))]
pub fn unregister() -> Result<String, String> {
    Err("Explorer context menu is only supported on Windows".to_string())
}
