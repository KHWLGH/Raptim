use std::path::{Path, PathBuf};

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
    println!("cargo:rerun-if-changed=../../ui/icons/raptim.ico");

    if let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        let repo_root = PathBuf::from(manifest_dir).join("../..");
        let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
        extract_logo_png(
            &repo_root.join("ui/icons/raptim.ico"),
            &out_dir.join("app_logo.png"),
        );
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
