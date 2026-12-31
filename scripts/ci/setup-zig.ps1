#Requires -Version 7.4
# Run before switching the hosted runner's Rust installation to GNU.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$tools = Join-Path $env:RUNNER_TEMP 'raptim-tools'
New-Item -Type Directory -Path $tools | Out-Null

function Install-Archive([string]$Url, [string]$Hash) {
    $archive = Join-Path $tools (Split-Path $Url -Leaf)
    Invoke-WebRequest -Uri $Url -OutFile $archive -MaximumRetryCount 2
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $Hash) {
        throw "SHA-256 mismatch for $Url"
    }
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $tools)
}

Install-Archive 'https://ziglang.org/download/0.17.1/zig-x86_64-windows-0.17.1.zip' `
    'b03f477a1943673e02aca0f570e8030dffd536ce1f45cbc4d3326ec31159562e'
Install-Archive 'https://github.com/rust-cross/cargo-zigbuild/releases/download/v0.25.1/cargo-zigbuild-x86_64-pc-windows-msvc.zip' `
    '41f3d0b3c155c14d601e2c7a599b588de9e5b7a7ba57021a789d6b5164ba255a'

$zig = Join-Path $tools 'zig-x86_64-windows-0.17.1/zig.exe'
& $zig version
& "$tools/cargo-zigbuild.exe" --version
rustc --edition=2024 "$PSScriptRoot/zig-tool.rs" -o "$tools/zig-cc.exe"
foreach ($name in 'zig-ar', 'zig-ranlib', 'dlltool') {
    Copy-Item "$tools/zig-cc.exe" "$tools/$name.exe"
}

$tools >> $env:GITHUB_PATH
@(
    "ZIG=$zig"
    "CARGO_ZIGBUILD_ZIG_COMMAND=$zig"
    "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$tools\zig-cc.exe"
    "CC_x86_64_pc_windows_gnu=$tools\zig-cc.exe"
    "AR_x86_64_pc_windows_gnu=$tools\zig-ar.exe"
    "RANLIB_x86_64_pc_windows_gnu=$tools\zig-ranlib.exe"
) >> $env:GITHUB_ENV
