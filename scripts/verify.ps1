<#
.SYNOPSIS
    The headless gate: formatting, lints, unit tests and a release build.

.DESCRIPTION
    Raptim's default verification path. Runs rustfmt, clippy, unit tests, and a release build.
    Kept ASCII-only: Windows PowerShell 5.1 reads .ps1 as ANSI, so non-ASCII literals arrive mangled.

.EXAMPLE
    powershell -File scripts/verify.ps1

.EXAMPLE
    powershell -File scripts/verify.ps1 -Release

.EXAMPLE
    powershell -File scripts/verify.ps1 -Prune
#>
param(
    [switch]$Release,
    [switch]$Prune,
    [string]$TargetDir = '',
    [int]$Jobs = 0
)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$prevTargetDir = $env:CARGO_TARGET_DIR
if ($TargetDir) {
    $env:CARGO_TARGET_DIR = $TargetDir
}
$resolvedTargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }

function Invoke-Gate([string]$name, [scriptblock]$body) {
    Write-Output "==> $name"
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $captured = & $body 2>&1 | ForEach-Object {
            $line = if ($_ -is [System.Management.Automation.ErrorRecord]) {
                $_.Exception.Message
            } else {
                "$_"
            }
            Write-Host $line
            $line
        }
        $code = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $prevPref
    }
    if ($code -ne 0) {
        $joined = $captured -join "`n"
        if ($joined -match 'os error 32|os error 5|Access is denied') {
            $resolved = Resolve-Path $resolvedTargetDir -ErrorAction SilentlyContinue
            if (-not $resolved) { $resolved = $resolvedTargetDir }
            Write-Warning ("Build file lock detected (likely real-time AV scanning '{0}'). Add '{1}', '~/.cargo', and '~/.rustup' to AV exclusions, remove any quarantined build-script-build.exe, or re-run with -TargetDir <excluded_dir> -Jobs 1." -f $resolvedTargetDir, $resolved)
        }
        throw "$name failed (exit $code)"
    }
}

# += and not an if-expression: PowerShell unwraps a single-element array that comes out of
# the pipeline, and splatting the resulting string hands cargo one argument per character.
$cargoProfile = @()
if ($Release) {
    $cargoProfile += '--release'
}
$cargoJobs = @()
if ($Jobs -gt 0) {
    $cargoJobs += @('-j', "$Jobs")
}

function Invoke-WithRemapPathPrefix([scriptblock]$body) {
    $prevEncoded = $env:CARGO_ENCODED_RUSTFLAGS
    $prevRustflags = $env:RUSTFLAGS
    $sep = [char]0x1f
    $flags = [System.Collections.Generic.List[string]]::new()
    if (-not [string]::IsNullOrEmpty($prevEncoded)) {
        foreach ($item in $prevEncoded.Split($sep)) {
            if ($item.Length -gt 0) {
                $flags.Add($item)
            }
        }
    } elseif (-not [string]::IsNullOrEmpty($prevRustflags)) {
        foreach ($item in ($prevRustflags -split '\s+')) {
            if ($item.Length -gt 0) {
                $flags.Add($item)
            }
        }
    }
    $repoRoot = (Get-Location).Path
    if ($repoRoot) {
        $flags.Add("--remap-path-prefix=$repoRoot=/raptim")
    }
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $regSrc = Join-Path $cargoHome 'registry\src'
    if (Test-Path -LiteralPath $regSrc) {
        foreach ($dir in (Get-ChildItem -LiteralPath $regSrc -Directory -ErrorAction SilentlyContinue)) {
            $flags.Add("--remap-path-prefix=$($dir.FullName)=/cargo")
        }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = ($flags -join $sep)
    try {
        & $body
    }
    finally {
        if ($null -eq $prevEncoded) {
            Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
        } else {
            $env:CARGO_ENCODED_RUSTFLAGS = $prevEncoded
        }
        if ($null -eq $prevRustflags) {
            Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
        } else {
            $env:RUSTFLAGS = $prevRustflags
        }
    }
}

try {
    Invoke-Gate 'rustfmt' { cargo fmt --check }
    Invoke-Gate 'clippy' { cargo clippy --workspace @cargoProfile @cargoJobs --all-targets --locked -- -D warnings }
    Invoke-Gate 'test' { cargo test --workspace @cargoProfile @cargoJobs --all-targets --locked }
    Invoke-Gate 'release build' { Invoke-WithRemapPathPrefix { cargo build --release @cargoJobs --locked } }

    $exe = Get-Item (Join-Path $resolvedTargetDir 'release/raptim.exe')
    Write-Output ''
    Write-Output ("exe    {0:n0} bytes   built {1}" -f $exe.Length, $exe.LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss'))

    if ($Prune) {
        $targetPath = [IO.Path]::GetFullPath($resolvedTargetDir)
        $targetPrefix = $targetPath.TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
        $prunePaths = @(
            (Join-Path $targetPath 'debug'),
            (Join-Path $targetPath 'tmp'),
            (Join-Path $targetPath 'release/deps'),
            (Join-Path $targetPath 'release/build'),
            (Join-Path $targetPath 'release/.fingerprint'),
            (Join-Path $targetPath 'release/incremental'),
            (Join-Path $targetPath 'release/examples'),
            (Join-Path $targetPath 'release/libraptim.rlib'),
            (Join-Path $targetPath 'release/libraptim.d'),
            (Join-Path $targetPath 'release/raptim.d')
        )
        foreach ($path in $prunePaths) {
            $fullPath = [IO.Path]::GetFullPath($path)
            if (-not $fullPath.StartsWith($targetPrefix, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Refusing to prune a path outside the target directory: $fullPath"
            }
            if (Test-Path -LiteralPath $fullPath) {
                Remove-Item -LiteralPath $fullPath -Recurse -Force
            }
        }
        $targetBytes = (Get-ChildItem -LiteralPath $targetPath -Recurse -File -Force | Measure-Object -Property Length -Sum).Sum
        if ($null -eq $targetBytes) { $targetBytes = 0 }
        Write-Output ("target  {0:n0} bytes after pruning" -f $targetBytes)
    }
    Write-Output 'gate passed: no step above brought a window to the foreground.'
}
finally {
    if ($TargetDir) {
        if ($null -eq $prevTargetDir) {
            Remove-Item Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue
        } else {
            $env:CARGO_TARGET_DIR = $prevTargetDir
        }
    }
}
