//! Narrow RAII wrappers over the in-box Windows Installer library.
use anyhow::{Context, Result, ensure};
use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::ERROR_NO_MORE_ITEMS,
        System::{ApplicationInstallationAndServicing::*, Com::CoCreateGuid},
    },
    core::GUID,
};

pub type Text = Vec<u16>;
fn wide(s: &str) -> Text {
    s.encode_utf16().chain([0]).collect()
}
fn file(path: &Path) -> Text {
    path.as_os_str().encode_wide().chain([0]).collect()
}

pub fn guid() -> Result<String> {
    let mut v = GUID::default();
    ensure!(unsafe { CoCreateGuid(&mut v) } == 0, "CoCreateGuid failed");
    let data = u64::from_be_bytes(v.data4);
    Ok(format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        v.data1,
        v.data2,
        v.data3,
        data >> 48,
        data & 0xFFFF_FFFF_FFFF
    ))
}
fn check(code: u32) -> Result<()> {
    ensure!(
        code == 0,
        "Windows Installer error {code}: {}",
        std::io::Error::from_raw_os_error(code as i32)
    );
    Ok(())
}
struct Handle(MSIHANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            MsiCloseHandle(self.0);
        }
    }
}
pub struct Database(Handle);
impl Database {
    pub fn open(path: &Path, create: bool) -> Result<Self> {
        let mut h = 0;
        check(unsafe {
            MsiOpenDatabaseW(
                file(path).as_ptr(),
                if create { MSIDBOPEN_CREATE } else { null() },
                &mut h,
            )
        })?;
        Ok(Self(Handle(h)))
    }
    pub fn summary(&self) -> Result<()> {
        let mut info = 0;
        check(unsafe { MsiGetSummaryInformationW(self.0.0, null(), 15, &mut info) })?;
        let handle = Handle(info);
        let code = guid()?;
        // PID_TEMPLATE x64, Windows Installer 5, compressed, per-user LUA.
        for (pid, value) in [
            (2, "Installation Database"),
            (3, "RustWire Desktop"),
            (4, "RustWire"),
            (5, "Installer"),
            (7, "x64;1033"),
            (9, code.as_str()),
            (18, "RustWire Package"),
        ] {
            check(unsafe {
                MsiSummaryInfoSetPropertyW(handle.0, pid, 30, 0, null_mut(), wide(value).as_ptr())
            })?;
        }
        for (pid, value) in [(14, 500), (15, 10), (19, 2)] {
            check(unsafe {
                MsiSummaryInfoSetPropertyW(handle.0, pid, 3, value, null_mut(), null())
            })?;
        }
        check(unsafe { MsiSummaryInfoPersist(handle.0) })
    }
    fn view(&self, sql: &str, record: u32) -> Result<Handle> {
        let mut view = 0;
        check(unsafe { MsiDatabaseOpenViewW(self.0.0, wide(sql).as_ptr(), &mut view) })
            .with_context(|| sql.to_string())?;
        let handle = Handle(view);
        check(unsafe { MsiViewExecute(view, record) }).with_context(|| sql.to_string())?;
        Ok(handle)
    }
    pub fn exec(&self, sql: &str) -> Result<()> {
        let view = self.view(sql, 0)?;
        check(unsafe { MsiViewClose(view.0) })
    }
    pub fn insert(&self, table: &str, columns: &[&str], values: &[&str]) -> Result<()> {
        ensure!(columns.len() == values.len(), "wrong column count");
        let rec = Handle(unsafe { MsiCreateRecord(values.len() as u32) });
        let columns = columns
            .iter()
            .map(|s| format!("`{s}`"))
            .collect::<Vec<_>>()
            .join(",");
        let bindings = vec!["?"; values.len()].join(",");
        for (i, v) in values.iter().enumerate() {
            check(unsafe { MsiRecordSetStringW(rec.0, (i + 1) as u32, wide(v).as_ptr()) })?
        }
        let view = self
            .view(
                &format!("INSERT INTO `{table}` ({columns}) VALUES ({bindings})"),
                rec.0,
            )
            .with_context(|| format!("insert {} {:?}", table, values))?;
        check(unsafe { MsiViewClose(view.0) })
    }
    pub fn stream(&self, table: &str, name: &str, path: &Path) -> Result<()> {
        let rec = Handle(unsafe { MsiCreateRecord(2) });
        check(unsafe { MsiRecordSetStringW(rec.0, 1, wide(name).as_ptr()) })?;
        check(unsafe { MsiRecordSetStreamW(rec.0, 2, file(path).as_ptr()) })?;
        let view = self.view(
            &format!("INSERT INTO `{table}` (`Name`,`Data`) VALUES (?,?)"),
            rec.0,
        )?;
        check(unsafe { MsiViewClose(view.0) })
    }
    pub fn strings(&self, sql: &str) -> Result<Vec<String>> {
        let view = self.view(sql, 0)?;
        let mut out = vec![];
        loop {
            let mut rec = 0;
            let code = unsafe { MsiViewFetch(view.0, &mut rec) };
            if code == ERROR_NO_MORE_ITEMS {
                break;
            }
            check(code)?;
            let rec = Handle(rec);
            let mut buf = [0u16; 2048];
            let mut n = buf.len() as u32;
            check(unsafe { MsiRecordGetStringW(rec.0, 1, buf.as_mut_ptr(), &mut n) })?;
            out.push(String::from_utf16(&buf[..n as usize])?)
        }
        check(unsafe { MsiViewClose(view.0) })?;
        Ok(out)
    }
    pub fn commit(self) -> Result<()> {
        check(unsafe { MsiDatabaseCommit(self.0.0) })
    }
}
pub fn verify(path: &Path) -> Result<()> {
    check(unsafe { MsiVerifyPackageW(file(path).as_ptr()) })
}
