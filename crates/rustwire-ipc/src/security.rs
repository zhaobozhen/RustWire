use crate::wide;
use anyhow::{Result, ensure};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    System::Threading::*,
};

pub fn current_sid() -> Result<String> {
    // SAFETY: All pointer-bearing token data is decoded before dropping its
    // aligned backing storage. ConvertSidToStringSidW returns a LocalFree string.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut size = 0;
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        ensure!(
            size as usize >= size_of::<TOKEN_USER>() && size <= 65536,
            "用户令牌无效"
        );
        let mut buf = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buf.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(sid)
    }
}
pub struct Descriptor(PSECURITY_DESCRIPTOR);
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
impl Descriptor {
    pub fn from_sddl(s: &str) -> Result<Self> {
        let mut ptr = null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(s).as_ptr(),
                SDDL_REVISION_1,
                &mut ptr,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Self(ptr))
    }
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}
pub fn validate_sid(s: &str) -> Result<()> {
    ensure!(
        s.starts_with("S-1-")
            && s.len() <= 184
            && s[4..].bytes().all(|b| b == b'-' || b.is_ascii_digit()),
        "SID 格式无效"
    );
    let mut ptr = null_mut();
    ensure!(
        unsafe { ConvertStringSidToSidW(wide(s).as_ptr(), &mut ptr) } != 0,
        "用户 SID 无效"
    );
    unsafe {
        LocalFree(ptr);
    }
    Ok(())
}
pub fn pipe_security(sid: &str, isolated: bool) -> Result<Descriptor> {
    validate_sid(sid)?;
    // Do not give clients FILE_APPEND_DATA (same bit as FILE_CREATE_PIPE_INSTANCE).
    let access = if isolated { "GA" } else { "0x00100083" };
    Descriptor::from_sddl(&format!("D:P(A;;GA;;;SY)(A;;{access};;;{sid})"))
}
