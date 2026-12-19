fn find_rc() -> Option<std::path::PathBuf> {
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
        let candidate = std::path::PathBuf::from(bin).join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    for env_key in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(root) = std::env::var_os(env_key) else {
            continue;
        };
        let kits_bin = std::path::PathBuf::from(root).join("Windows Kits\\10\\bin");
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

/// GNU ABI (x86_64-pc-windows-gnu, linked by `zig cc` or MinGW): compile the icon plus an
/// RT_MANIFEST entry into one resource file. `zig rc` is preferred (it ships with the Zig
/// toolchain that links this target); MinGW `windres` is the fallback.
fn compile_gnu_resources(dir: &std::path::Path, out_dir: &std::path::Path) -> std::path::PathBuf {
    let manifest = dir.join("raptim.manifest");
    let rc_src = std::fs::read_to_string(dir.join("raptim.rc")).expect("Cannot read raptim.rc");
    // 1 = CREATEPROCESS_MANIFEST_RESOURCE_ID, 24 = RT_MANIFEST. Forward slashes keep the
    // path free of escape sequences inside the RC string literal.
    let manifest_path = manifest.display().to_string().replace('\\', "/");
    let gnu_rc = out_dir.join("raptim-gnu.rc");
    std::fs::write(&gnu_rc, format!("{rc_src}\n1 24 \"{manifest_path}\"\n"))
        .expect("Cannot write raptim-gnu.rc");

    let zig = std::env::var_os("ZIG").unwrap_or_else(|| "zig".into());
    let res = out_dir.join("raptim.res");
    let zig_status = std::process::Command::new(&zig)
        .current_dir(dir)
        .args(["rc", "/nologo", "/i"])
        .arg(dir)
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
    let obj = out_dir.join("raptim-res.o");
    let status = std::process::Command::new("windres")
        .current_dir(dir)
        .arg("--include-dir")
        .arg(dir)
        .args(["-O", "coff", "-i"])
        .arg(&gnu_rc)
        .arg("-o")
        .arg(&obj)
        .status()
        .expect("`zig rc` or MinGW `windres` required to embed the application icon and manifest");
    assert!(status.success(), "windres failed to compile raptim.rc");
    obj
}

fn main() {
    println!("cargo:rerun-if-env-changed=RUSTC");
    println!("cargo:rerun-if-env-changed=ZIG");
    println!("cargo:rerun-if-changed=raptim.manifest");
    println!("cargo:rerun-if-changed=raptim.rc");
    println!("cargo:rerun-if-changed=ui/icons/raptim.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR")
    {
        let dir = std::path::PathBuf::from(dir);
        let manifest = dir.join("raptim.manifest");
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            println!("cargo:rustc-link-arg-bin=raptim=/OPT:REF");
            println!("cargo:rustc-link-arg-bin=raptim=/OPT:ICF");
            println!("cargo:rustc-link-arg-bin=raptim=/DEBUG:NONE");
        }
        println!("cargo:rustc-link-arg-bin=raptim=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=raptim=/MANIFESTINPUT:{}",
            manifest.display()
        );
        {
            let rc = find_rc().expect("Windows SDK rc.exe required to embed the application icon");
            let out_dir = std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR");
            let res = std::path::PathBuf::from(out_dir).join("raptim.res");
            let status = std::process::Command::new(rc)
                .current_dir(&dir)
                .args(["/nologo", "/fo"])
                .arg(&res)
                .arg(dir.join("raptim.rc"))
                .status()
                .expect("Failed to execute rc.exe");
            assert!(status.success(), "rc.exe failed to compile raptim.rc");
            println!("cargo:rustc-link-arg-bin=raptim={}", res.display());
        }
    } else if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
        && let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR")
    {
        let dir = std::path::PathBuf::from(dir);
        let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
        let res = compile_gnu_resources(&dir, &out_dir);
        println!("cargo:rustc-link-arg-bin=raptim={}", res.display());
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
    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent".into()),
    )
    .expect("Slint UI compilation failed");
}
