use super::{Result, text};
use std::{os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};
use windows_sys::{
    Win32::{Foundation::*, System::Registry::*},
    core::{PCWSTR, w},
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("RustWire");

fn command(exe: &Path) -> Result<Vec<u16>> {
    // Launch only this desktop. Never persist --library, a QA argument or
    // the path of a backup that was opened from Explorer.
    let path = exe.as_os_str().encode_wide();
    if !exe.is_absolute() || path.clone().any(|c| matches!(c, 0 | 34)) {
        return Err(text::login_path());
    }
    let value: Vec<_> = std::iter::once(34)
        .chain(path)
        .chain("\" --tray".encode_utf16())
        .chain([0])
        .collect();
    if value.len() > 261 {
        return Err(text::login_path());
    }
    Ok(value)
}

pub(super) fn sync(request: Option<bool>) -> Result<bool> {
    let exe = std::env::current_exe().map_err(|_| text::login_path())?;
    let value = command(&exe)?;
    // SAFETY: RUN is a fixed nul-terminated registry subkey.
    unsafe { update(RUN, &value, request) }
}

/// SAFETY: key must point to a live nul-terminated UTF-16 subkey.
unsafe fn update(key: PCWSTR, expected: &[u16], request: Option<bool>) -> Result<bool> {
    let read = || {
        let mut data = [0u16; 261];
        let mut size = size_of_val(&data) as u32;
        // SAFETY: data is writable for size bytes and the key is valid for this call.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                NAME,
                RRF_RT_REG_SZ | RRF_NOEXPAND,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
            ERROR_SUCCESS
                if size as usize == size_of_val(expected) && data.starts_with(expected) =>
            {
                Ok(true)
            }
            // Another installation or value type owns this name. Don't
            // overwrite or delete it even if the UI has stale state.
            ERROR_SUCCESS | ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => Err(text::login_conflict()),
            _ => Err(text::login_read_error()),
        }
    };
    let current = read()?;
    let Some(enabled) = request.filter(|v| *v != current) else {
        return Ok(current);
    };
    // SAFETY: expected is the entire quoted command, including the terminator.
    let status = unsafe {
        if enabled {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                NAME,
                REG_SZ,
                expected.as_ptr().cast(),
                size_of_val(expected) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME)
        }
    };
    if status != ERROR_SUCCESS {
        return Err(text::login_write_error());
    }
    read()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_non_startup_key_roundtrip_and_conflict() {
        // A fresh volatile test key, never the user's Run key. Only remove
        // the key if the OS confirmed this test created it.
        let key = rustwire_ipc::wide(&format!(
            r"Software\RustWireLoginTest-{}-{}",
            std::process::id(),
            rustwire_core::now()
        ));
        let mut handle = null_mut();
        let mut disposition = 0;
        unsafe {
            assert_eq!(
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    0,
                    null_mut(),
                    REG_OPTION_VOLATILE,
                    KEY_QUERY_VALUE | KEY_SET_VALUE,
                    null_mut(),
                    &mut handle,
                    &mut disposition
                ),
                ERROR_SUCCESS
            );
            RegCloseKey(handle);
        }
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        struct TempKey(Vec<u16>);
        impl Drop for TempKey {
            fn drop(&mut self) {
                unsafe {
                    RegDeleteKeyW(HKEY_CURRENT_USER, self.0.as_ptr());
                }
            }
        }
        let key = TempKey(key);
        let original = command(Path::new(r"C:\Local Test\RustWire.exe")).unwrap();
        let other = command(Path::new(r"D:\Portable\RustWire.exe")).unwrap();
        let apply = |cmd: &[u16], request| unsafe { update(key.0.as_ptr(), cmd, request) };
        assert_eq!(apply(&original, None), Ok(false));
        assert_eq!(apply(&original, Some(true)), Ok(true));
        assert_eq!(apply(&other, Some(false)), Err(text::login_conflict()));
        assert_eq!(apply(&other, Some(true)), Err(text::login_conflict()));
        assert_eq!(apply(&original, None), Ok(true));
        assert_eq!(apply(&original, Some(false)), Ok(false));
        assert_eq!(apply(&original, None), Ok(false));
    }

    #[test]
    fn login_command_quotes_only_the_desktop_and_uses_the_tray() {
        let exe = Path::new(r"C:\Program Files\网络工具\RustWire.exe");
        let value = command(exe).unwrap();
        assert_eq!(
            String::from_utf16(&value).unwrap(),
            "\"C:\\Program Files\\网络工具\\RustWire.exe\" --tray\0"
        );
        assert!(command(Path::new("RustWire.exe")).is_err());
        assert!(command(Path::new("C:\\bad\" --flag")).is_err());
        assert!(command(Path::new(&format!("C:\\{}\\app.exe", "a".repeat(250)))).is_err());
    }
}
