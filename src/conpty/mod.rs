//! Shared by the Windows build script and the installed executable. Cargo
//! installs only executables, so both paths publish the same complete pair.
use std::{fs, io, os::windows::fs::MetadataExt, path::Path};

pub fn publish(bin: &Path, arch: &str, dll: &[u8], host: &[u8], manifest: &[u8]) -> io::Result<()> {
    let root = bin.join("conpty");
    let destination = root.join(arch);
    // Never replace a manually installed pair or a provider in a live session.
    if destination.try_exists()? {
        return Ok(());
    }
    fs::create_dir_all(&root)?;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    if fs::symlink_metadata(&root)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("refusing a redirected ConPTY directory"));
    }
    let stage = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(&root)?;
    let dir = stage.path();
    fs::write(dir.join("conpty.dll"), dll)?;
    fs::write(dir.join("OpenConsole.exe"), host)?;
    fs::write(dir.join("manifest.json"), manifest)?;
    fs::create_dir(dir.join("licenses"))?;
    fs::write(
        dir.join("licenses/LICENSE"),
        include_bytes!("licenses/LICENSE"),
    )?;
    fs::write(
        dir.join("licenses/NOTICE.md"),
        include_bytes!("licenses/NOTICE.md"),
    )?;
    // Same-volume rename. Concurrent launches can race to publish, but no
    // process observes a partially written provider.
    match fs::rename(dir, &destination) {
        Err(_) if destination.is_dir() => Ok(()),
        result => result,
    }
}
