//! Native argv forwarding for Cargo, cc-rs and rustc's raw-dylib imports on Windows.
use std::{env, process::Command};

fn main() -> std::io::Result<()> {
    let executable = env::current_exe()?;
    let tool = match executable.file_stem().and_then(|name| name.to_str()) {
        Some("zig-cc") => "cc",
        Some("zig-ar") => "ar",
        Some("zig-ranlib") => "ranlib",
        Some("dlltool") => "dlltool",
        _ => panic!("unknown Zig tool"),
    };
    let mut command = Command::new(executable.with_file_name("cargo-zigbuild.exe"));
    command.args(["zig", tool, "--"]);
    if tool == "cc" {
        command.args(["-target", "x86_64-windows-gnu"]);
    }
    let status = command.args(env::args_os().skip(1)).status()?;
    std::process::exit(status.code().unwrap_or(1));
}
