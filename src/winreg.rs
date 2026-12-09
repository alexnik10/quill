//! Minimal HKCU registry string access (Windows only), over `windows-sys`.
//!
//! Used by autostart (`Software\Microsoft\Windows\CurrentVersion\Run`, as
//! tdesktop's `platform/win/specific_win.cpp` does) and by the toast
//! identity registration (`Software\Classes\AppUserModelId\<AUMID>`).
//! Only `REG_SZ` values under `HKEY_CURRENT_USER`, which needs no elevation.
#![deny(clippy::indexing_slicing)]

use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW,
};

/// NUL-terminated UTF-16 for the Win32 `W` APIs.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

/// Create (or open) `HKCU\<subkey>` and set the string value `name`.
pub fn set_string(subkey: &str, name: &str, value: &str) -> io::Result<()> {
    let subkey = wide(subkey);
    let name = wide(name);
    let data = wide(value);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: all pointers reference live, NUL-terminated buffers; `key` is
    // only used after RegCreateKeyExW reports success and is closed below.
    unsafe {
        check(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        ))?;
        let result = check(RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        ));
        RegCloseKey(key);
        result
    }
}

/// Read the string value `name` under `HKCU\<subkey>`; `Ok(None)` when the
/// key or value does not exist.
pub fn get_string(subkey: &str, name: &str) -> io::Result<Option<String>> {
    let subkey = wide(subkey);
    let name = wide(name);
    let mut buf: Vec<u16> = vec![0; 260];
    loop {
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: `buf` provides `bytes` writable bytes; the API updates
        // `bytes` to the size it wrote (or needs).
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match code {
            ERROR_SUCCESS => {
                let units = (bytes as usize / 2).min(buf.len());
                let head = buf.get(..units).unwrap_or_default();
                let end = head.iter().position(|&c| c == 0).unwrap_or(units);
                return Ok(Some(String::from_utf16_lossy(
                    head.get(..end).unwrap_or_default(),
                )));
            }
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA => buf.resize((bytes as usize / 2) + 1, 0),
            other => return Err(io::Error::from_raw_os_error(other as i32)),
        }
    }
}

/// Read the `REG_DWORD` value `name` under `HKCU\<subkey>`; `Ok(None)` when
/// the key or value does not exist.
pub fn get_dword(subkey: &str, name: &str) -> io::Result<Option<u32>> {
    use windows_sys::Win32::System::Registry::RRF_RT_REG_DWORD;
    let subkey = wide(subkey);
    let name = wide(name);
    let mut value: u32 = 0;
    let mut bytes = std::mem::size_of::<u32>() as u32;
    // SAFETY: `value` provides `bytes` (4) writable bytes; the key and name
    // are live NUL-terminated buffers.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut bytes,
        )
    };
    match code {
        ERROR_SUCCESS => Ok(Some(value)),
        ERROR_FILE_NOT_FOUND => Ok(None),
        other => Err(io::Error::from_raw_os_error(other as i32)),
    }
}

/// Delete the value `name` under `HKCU\<subkey>`; a missing key or value is
/// success (the postcondition holds).
pub fn delete_value(subkey: &str, name: &str) -> io::Result<()> {
    let subkey = wide(subkey);
    let name = wide(name);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: as in `set_string`.
    unsafe {
        let opened = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        );
        check(opened)?;
        let code = RegDeleteValueW(key, name.as_ptr());
        RegCloseKey(key);
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(code)
    }
}

/// Delete the whole `HKCU\<subkey>` tree; a missing key is success.
pub fn delete_tree(subkey: &str) -> io::Result<()> {
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;
    let subkey = wide(subkey);
    // SAFETY: `subkey` is a live NUL-terminated buffer.
    let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr()) };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(code)
}

/// Read the `REG_SZ` or `REG_EXPAND_SZ` value `name` under `HKCU\<subkey>`
/// as stored, without expanding `%VARIABLES%` (the user's `Path`);
/// `Ok(None)` when the key or value does not exist.
pub fn get_expand_string(subkey: &str, name: &str) -> io::Result<Option<String>> {
    use windows_sys::Win32::System::Registry::{RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ};
    let subkey = wide(subkey);
    let name = wide(name);
    let mut buf: Vec<u16> = vec![0; 1024];
    loop {
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: `buf` provides `bytes` writable bytes; the API updates
        // `bytes` to the size it wrote (or needs).
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match code {
            ERROR_SUCCESS => {
                let units = (bytes as usize / 2).min(buf.len());
                let head = buf.get(..units).unwrap_or_default();
                let end = head.iter().position(|&c| c == 0).unwrap_or(units);
                return Ok(Some(String::from_utf16_lossy(
                    head.get(..end).unwrap_or_default(),
                )));
            }
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA => buf.resize((bytes as usize / 2) + 1, 0),
            other => return Err(io::Error::from_raw_os_error(other as i32)),
        }
    }
}

/// Set `name` under `HKCU\<subkey>` as `REG_EXPAND_SZ`, so `%VARIABLES%`
/// in it keep expanding (the user's `Path` is stored this way).
pub fn set_expand_string(subkey: &str, name: &str, value: &str) -> io::Result<()> {
    use windows_sys::Win32::System::Registry::REG_EXPAND_SZ;
    let subkey = wide(subkey);
    let name = wide(name);
    let data = wide(value);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: as in `set_string`.
    unsafe {
        check(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        ))?;
        let result = check(RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_EXPAND_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        ));
        RegCloseKey(key);
        result
    }
}

/// Tell running programs that the user's environment changed
/// (`WM_SETTINGCHANGE` with "Environment"), so Explorer hands the new
/// `Path` to terminals it opens from now on. Waits at most a second per
/// window that doesn't answer.
pub fn announce_environment_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    let what = wide("Environment");
    let mut result = 0usize;
    // SAFETY: `what` is a live NUL-terminated buffer for the call's length.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            what.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            &mut result,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_key() -> String {
        format!("Software\\QuillTest\\winreg-{}", std::process::id())
    }

    #[test]
    fn string_roundtrip_overwrite_and_delete() {
        let key = scratch_key();
        assert_eq!(get_string(&key, "Value").unwrap(), None);
        set_string(&key, "Value", "\"C:\\Program Files\\Quill\\quill.exe\"").unwrap();
        assert_eq!(
            get_string(&key, "Value").unwrap().as_deref(),
            Some("\"C:\\Program Files\\Quill\\quill.exe\"")
        );
        set_string(&key, "Value", "second").unwrap();
        assert_eq!(
            get_string(&key, "Value").unwrap().as_deref(),
            Some("second")
        );
        delete_value(&key, "Value").unwrap();
        assert_eq!(get_string(&key, "Value").unwrap(), None);
        // Deleting again is a no-op.
        delete_value(&key, "Value").unwrap();
        delete_tree(&key);
    }

    #[test]
    fn long_values_grow_the_buffer() {
        let key = scratch_key() + "-long";
        let long = "x".repeat(1000);
        set_string(&key, "Long", &long).unwrap();
        assert_eq!(
            get_string(&key, "Long").unwrap().as_deref(),
            Some(long.as_str())
        );
        delete_tree(&key);
    }
}
