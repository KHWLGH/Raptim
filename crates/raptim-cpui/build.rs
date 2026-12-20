use std::path::{Path, PathBuf};

fn find_rc() -> Option<PathBuf> {
    if std::process::Command::new("rc.exe")
        .arg("/?")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return Some("rc.exe".into());
    }
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "arm64",
        _ => "x86",
    };
    if let Some(bin) = std::env::var_os("WindowsSdkVerBinPath") {
        let candidate = PathBuf::from(bin).join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    for env_key in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(root) = std::env::var_os(env_key) else {
            continue;
        };
        let kits_bin = PathBuf::from(root).join("Windows Kits\\10\\bin");
        let Ok(entries) = std::fs::read_dir(kits_bin) else {
            continue;
        };
        let mut versions: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort_by_cached_key(|dir| {
            dir.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .split('.')
                .filter_map(|n| n.parse::<u32>().ok())
                .collect::<Vec<_>>()
        });
        for dir in versions.into_iter().rev() {
            let candidate = dir.join(arch).join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// GNU ABI (x86_64-pc-windows-gnu, linked by `zig cc` or MinGW): compile the shared
/// repository icon plus an RT_MANIFEST entry into one resource file.
fn compile_gnu_resources(repo_root: &Path, out_dir: &Path) -> PathBuf {
    let manifest = repo_root.join("raptim.manifest");
    let rc_src =
        std::fs::read_to_string(repo_root.join("raptim.rc")).expect("Cannot read raptim.rc");
    // 1 = CREATEPROCESS_MANIFEST_RESOURCE_ID, 24 = RT_MANIFEST.
    let manifest_path = manifest.display().to_string().replace('\\', "/");
    let gnu_rc = out_dir.join("raptim-cpui-gnu.rc");
    std::fs::write(&gnu_rc, format!("{rc_src}\n1 24 \"{manifest_path}\"\n"))
        .expect("Cannot write raptim-cpui-gnu.rc");

    let zig = std::env::var_os("ZIG").unwrap_or_else(|| "zig".into());
    let res = out_dir.join("raptim-cpui.res");
    let zig_status = std::process::Command::new(&zig)
        .current_dir(repo_root)
        .args(["rc", "/nologo", "/i"])
        .arg(repo_root)
        .arg("/fo")
        .arg(&res)
        .arg(&gnu_rc)
        .status();
    match zig_status {
        Ok(status) => {
            assert!(status.success(), "`zig rc` failed to compile raptim.rc");
            return res;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => panic!("Failed to execute `zig rc`: {e}"),
    }
    let obj = out_dir.join("raptim-cpui-res.o");
    let status = std::process::Command::new("windres")
        .current_dir(repo_root)
        .arg("--include-dir")
        .arg(repo_root)
        .args(["-O", "coff", "-i"])
        .arg(&gnu_rc)
        .arg("-o")
        .arg(&obj)
        .status()
        .expect("`zig rc` or MinGW `windres` required to embed the application icon and manifest");
    assert!(status.success(), "windres failed to compile raptim.rc");
    obj
}

fn extract_logo_png(ico_path: &Path, out_path: &Path) {
    let data = std::fs::read(ico_path).expect("Cannot read ui/icons/raptim.ico");
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    let mut chosen: Option<&[u8]> = None;
    if data.len() >= 6 {
        let count = u16::from_le_bytes([data[4], data[5]]) as usize;
        for i in 0..count {
            let entry = 6 + i * 16;
            if entry + 16 > data.len() {
                break;
            }
            let w = if data[entry] == 0 {
                256
            } else {
                data[entry] as usize
            };
            let h = if data[entry + 1] == 0 {
                256
            } else {
                data[entry + 1] as usize
            };
            let size = u32::from_le_bytes([
                data[entry + 8],
                data[entry + 9],
                data[entry + 10],
                data[entry + 11],
            ]) as usize;
            let offset = u32::from_le_bytes([
                data[entry + 12],
                data[entry + 13],
                data[entry + 14],
                data[entry + 15],
            ]) as usize;
            if w == 64
                && h == 64
                && offset
                    .checked_add(size)
                    .is_some_and(|end| end <= data.len())
            {
                let slice = &data[offset..offset + size];
                if slice.starts_with(PNG_SIG) {
                    chosen = Some(slice);
                    break;
                }
            }
        }
    }
    std::fs::write(out_path, chosen.unwrap_or(&data)).expect("Cannot write app_logo.png");
}

fn main() {
    println!("cargo:rerun-if-env-changed=RUSTC");
    println!("cargo:rerun-if-env-changed=ZIG");
    println!("cargo:rerun-if-changed=../../raptim.manifest");
    println!("cargo:rerun-if-changed=../../raptim.rc");
    println!("cargo:rerun-if-changed=../../ui/icons/raptim.ico");

    if let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        let repo_root = PathBuf::from(manifest_dir).join("../..");
        let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
        extract_logo_png(
            &repo_root.join("ui/icons/raptim.ico"),
            &out_dir.join("app_logo.png"),
        );
        let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
        let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

        if target_env == "msvc" {
            let manifest = repo_root.join("raptim.manifest");
            if std::env::var("PROFILE").as_deref() == Ok("release") {
                println!("cargo:rustc-link-arg-bin=raptim-cpui=/OPT:REF");
                println!("cargo:rustc-link-arg-bin=raptim-cpui=/OPT:ICF");
                println!("cargo:rustc-link-arg-bin=raptim-cpui=/DEBUG:NONE");
            }
            println!("cargo:rustc-link-arg-bin=raptim-cpui=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg-bin=raptim-cpui=/MANIFESTINPUT:{}",
                manifest.display()
            );
            let rc = find_rc().expect("Windows SDK rc.exe required to embed the application icon");
            let res = out_dir.join("raptim-cpui.res");
            let status = std::process::Command::new(rc)
                .current_dir(&repo_root)
                .args(["/nologo", "/fo"])
                .arg(&res)
                .arg(repo_root.join("raptim.rc"))
                .status()
                .expect("Failed to execute rc.exe");
            assert!(status.success(), "rc.exe failed to compile raptim.rc");
            println!("cargo:rustc-link-arg-bin=raptim-cpui={}", res.display());
        } else if target_os == "windows" && target_env == "gnu" {
            let res = compile_gnu_resources(&repo_root, &out_dir);
            println!("cargo:rustc-link-arg-bin=raptim-cpui={}", res.display());
        }
    }

    let rustc = std::env::var_os("RUSTC").expect("Cargo must provide RUSTC");
    let output = std::process::Command::new(rustc)
        .arg("--version")
        .output()
        .expect("Cannot read Rust compiler version");
    assert!(output.status.success(), "rustc --version failed");
    let version = String::from_utf8(output.stdout).expect("Rust version must be UTF-8");
    let version = version
        .split_whitespace()
        .nth(1)
        .expect("Missing Rust version");
    println!("cargo:rustc-env=RAPTIM_RUST_VERSION={version}");
}
