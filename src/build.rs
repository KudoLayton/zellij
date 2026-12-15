#[cfg(windows)]
mod conpty;

#[cfg(windows)]
fn prepare_conpty() -> std::io::Result<()> {
    use std::{env, fs, io, path::PathBuf, process::Command};

    println!("cargo:rerun-if-changed=src/conpty");
    println!("cargo:rerun-if-env-changed=ZELLIJ_CONPTY_NUPKG");
    println!("cargo:rerun-if-env-changed=ZELLIJ_SKIP_CONPTY_BUNDLE");
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || !matches!(arch.as_str(), "x86_64" | "x86" | "aarch64")
        || env::var("ZELLIJ_SKIP_CONPTY_BUNDLE").as_deref() == Ok("1")
    {
        return Ok(());
    }
    if let Some(path) = env::var_os("ZELLIJ_CONPTY_NUPKG") {
        println!("cargo:rerun-if-changed={}", PathBuf::from(path).display());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let powershell = PathBuf::from(env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let status = Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-File",
            "src/conpty/prepare.ps1",
            &arch,
        ])
        .status()?;
    if !status.success() {
        return Err(io::Error::other("ConPTY package preparation failed; set ZELLIJ_CONPTY_NUPKG to the pinned .nupkg for offline builds"));
    }
    // Allow Cargo's target triple and custom profile prefixes, as well as
    // both build/<pkg>-<hash>/out and build/<pkg>/<hash>/out layouts.
    let profile = out
        .ancestors()
        .find(|p| p.ends_with("build"))
        .and_then(|p| p.parent())
        .ok_or_else(|| io::Error::other("cannot locate Cargo profile directory"))?;
    conpty::publish(
        profile,
        &arch,
        &fs::read(out.join("conpty.dll"))?,
        &fs::read(out.join("OpenConsole.exe"))?,
        &fs::read(out.join("manifest.json"))?,
    )?;
    println!("cargo:rustc-cfg=bundled_conpty");
    Ok(())
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bundled_conpty)");
    // The clap-derived `augment_subcommands` for `CliAction` (~70 variants)
    // produces a >1 MB stack frame in debug mode, overflowing the Windows
    // default 1 MB main-thread stack.  Increase it to 8 MB to match Linux.
    // Release builds optimize the frame down, so this is only needed for non-release profiles.
    if cfg!(target_os = "windows") && std::env::var("PROFILE").unwrap_or_default() != "release" {
        println!("cargo:rustc-link-arg=/STACK:8388608");
    }

    // Embed the application icon and manifest into the Windows executables.
    #[cfg(target_os = "windows")]
    {
        // These files are outside the package's `include` list, so Cargo would not rerun this
        // script when they change unless told to watch them.
        for resource in [
            "assets/zellij.rc",
            "assets/zellij.manifest",
            "assets/logo128.ico",
        ] {
            println!("cargo:rerun-if-changed={}", resource);
        }
        prepare_conpty().expect("prepare Windows ConPTY");
        let _ = embed_resource::compile("assets/zellij.rc", embed_resource::NONE);
    }
}
