use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
};

fn local(file: &File) -> Result<()> {
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    if unsafe { libc::fstatfs(file.as_raw_fd(), stats.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let flags = unsafe { stats.assume_init() }.f_flags;
    ensure!(
        flags & libc::MNT_LOCAL as u32 != 0,
        "请使用本地磁盘上的文件"
    );
    Ok(())
}

pub(crate) fn check_directory(path: &Path) -> Result<()> {
    let directory = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)
        .context("目录必须位于本机且不可为链接")?;
    local(&directory)
}

fn lock(file: &File, operation: libc::c_int, kind: libc::c_short) -> Result<libc::c_short> {
    let mut range = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: kind,
        l_whence: libc::SEEK_SET as libc::c_short,
    };
    if unsafe { libc::fcntl(file.as_raw_fd(), operation, &mut range) } != 0 {
        return Err(std::io::Error::last_os_error()).context("无法确认文件空闲，请使用静态备份");
    }
    Ok(range.l_type)
}

pub(crate) fn idle(file: &File) -> Result<()> {
    ensure!(
        lock(file, libc::F_OFD_GETLK, libc::F_WRLCK)? == libc::F_UNLCK,
        "备份正在使用，请先停止写入并制作独立副本"
    );
    Ok(())
}

pub(crate) fn read(path: &Path, require_idle: bool) -> Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    local(&file)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.nlink() == 1,
        "只支持独立的普通文件"
    );
    if require_idle {
        idle(&file)?;
    }
    lock(&file, libc::F_OFD_SETLK, libc::F_RDLCK)?;
    if require_idle {
        idle(&file)?;
    }
    Ok(file)
}

pub(crate) fn unchanged(file: &File, path: &Path) -> Result<()> {
    let held = file.metadata()?;
    let current = fs::symlink_metadata(path)?;
    ensure!(
        current.is_file()
            && current.nlink() == 1
            && held.dev() == current.dev()
            && held.ino() == current.ino(),
        "备份文件已被替换，请重新预检"
    );
    Ok(())
}

pub(crate) fn validate_stage(path: &Path) -> Result<()> {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        match fs::symlink_metadata(name) {
            Ok(metadata) => ensure!(
                metadata.is_file() && metadata.nlink() == 1,
                "暂存库及其伴随文件不可为链接或特殊文件"
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
