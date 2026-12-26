fn main() {
    println!("cargo:rerun-if-env-changed=RUSTC");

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
