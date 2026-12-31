#Requires -Version 7.4
# Package a verified checkout. Only files tracked by Git go into the source ZIP.
param(
    [string]$TargetDir = 'target',
    [string]$OutDir = 'target/package',
    [string]$Tag,
    [switch]$CheckOnly
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')

$metadata = cargo metadata --format-version 1 --locked --no-deps | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq 'raptim').version
if ($version -cnotmatch '^\d+\.\d+\.\d+$' -or ($Tag -and $Tag -cne "v$version")) {
    throw "Expected stable tag v$version, got '$Tag'"
}
$lock = Get-Content Cargo.lock -Raw
$escaped = [regex]::Escape($version)
foreach ($package in $metadata.packages) {
    $name = $package.name
    if ($package.version -ne $version -or $lock -cnotmatch "(?m)^name = ""$name""\r?\nversion = ""$escaped""\r?$") {
        throw "Expected $name $version in Cargo.toml and Cargo.lock"
    }
}
$manifest = [xml](Get-Content raptim.manifest -Raw)
if ($manifest.assembly.assemblyIdentity.version -ne "$version.0") {
    throw "Expected $version.0 in raptim.manifest"
}

$program = "Raptim-$version-windows-x64.zip"
$source = "Raptim-$version-source.zip"
$index = Get-Content CHANGELOG.md -Raw
$entry = [regex]::Match($index, '(?m)^## \[([0-9.]+)\] - (\d{4}-\d{2}-\d{2})\r?$')
if ($entry.Groups[1].Value -ne $version) { throw "Missing latest entry for $version in CHANGELOG.md" }
$date = $entry.Groups[2].Value
$notes = foreach ($lang in 'zh-CN', 'en-US') {
    $readme, $usage = if ($lang -eq 'zh-CN') {
        'README.md', 'docs/USAGE.md'
    } else {
        'README.en.md', 'docs/en/USAGE.md'
    }
    $archive = "changelog/$version/$lang.md"
    $intro = (Get-Content $usage -TotalCount 5) -join ' '
    $text = Get-Content $readme -Raw
    if ($intro -notmatch "(?<![\d.])$escaped(?![\d.])" -or !$text.Contains($program) -or
        !$text.Contains("($archive)") -or !$index.Contains("($archive)")) {
        throw "Check version $version in $readme, $usage and CHANGELOG.md"
    }
    $body = (Get-Content $archive -Raw).Trim()
    if (($body -split '\r?\n', 2)[0] -cne "# $version - $date" -or $body -notmatch '(?m)^## ') {
        throw "Check heading, date and contents of $archive"
    }
    $draft = (Get-Content "changelog/unreleased/$lang.md" -Raw).Trim()
    if ($Tag -and $draft -cne '# Unreleased') { throw "Archive unreleased $lang notes before tagging" }
    # Give each language one section in the release body, with a direct jump to English.
    $heading = if ($lang -eq 'zh-CN') { "## Raptim $version" } else { '## English' }
    $body = $body.Replace("# $version - $date", $heading).Replace('[English](en-US.md)', '[English](#english)')
    $base = "https://github.com/KHWLGH/Raptim/blob/v$version/"
    $body = $body.Replace('](../../', "]($base")
    foreach ($other in 'zh-CN', 'en-US') {
        $body = $body.Replace("]($other.md)", "](${base}changelog/$version/$other.md)")
    }
    $body
}
if ($Tag) {
    if ($env:GITHUB_SHA -and (git rev-parse HEAD) -cne $env:GITHUB_SHA) {
        throw 'The checkout does not match the triggering commit'
    }
    if (git status --porcelain) { throw 'Release packaging requires a clean checkout' }
}
if ($CheckOnly) { return }

$exe = (Get-Item "$TargetDir/release/raptim.exe").FullName
$folder = (New-Item -Type Directory -Path $OutDir -Force).FullName
if (Get-ChildItem -LiteralPath $folder -Force) { throw "Use an empty output directory: $folder" }
$check = Join-Path $TargetDir 'package-self-check.txt'
$process = Start-Process -FilePath $exe -ArgumentList '--self-check' -NoNewWindow -Wait -PassThru -RedirectStandardOutput $check
if ($process.ExitCode -ne 0 -or (Get-Content $check -Raw).Trim() -cne "raptim $version") {
    throw "Executable self-check failed for $version"
}

function New-VerifiedZip([string]$Name, [string[]]$Files, [string]$Prefix = '') {
    $path = Join-Path $folder $Name
    $contents = [ordered]@{}
    foreach ($file in $Files) {
        $entryName = if ($Prefix) { "$Prefix$file" } else { Split-Path $file -Leaf }
        $contents.Add($entryName, (Get-Item -LiteralPath $file -Force).FullName)
    }
    $zip = [IO.Compression.ZipFile]::Open($path, 'Create')
    try {
        foreach ($nameInZip in $contents.Keys) {
            $entry = $zip.CreateEntry($nameInZip, 'Optimal')
            $entry.LastWriteTime = $timestamp
            $stream = $entry.Open()
            try {
                $stream.Write([IO.File]::ReadAllBytes($contents[$nameInZip]))
            } finally {
                $stream.Dispose()
            }
        }
    } finally {
        $zip.Dispose()
    }
    $zip = [IO.Compression.ZipFile]::OpenRead($path)
    try {
        if ($zip.Entries.Count -ne $Files.Count) { throw "Unexpected entries in $Name" }
        foreach ($nameInZip in $contents.Keys) {
            $stream = $zip.GetEntry($nameInZip).Open()
            try {
                if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $contents[$nameInZip]).Hash) {
                    throw "ZIP content mismatch: $nameInZip"
                }
            } finally {
                $stream.Dispose()
            }
        }
    } finally {
        $zip.Dispose()
    }
    (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant() + "  $Name"
}

$timestamp = [DateTimeOffset]::FromUnixTimeSeconds((git log -1 --format=%ct))
$tracked = git -c core.quotepath=false ls-files --cached
if ($tracked -match '(^|/)(target/|raptim\.db|error-log\.txt|protection-log\.csv)') {
    throw 'Build output or runtime data in source file list'
}
$hashes = @(
    New-VerifiedZip $program @($exe, 'LICENSE', 'THIRD_PARTY_NOTICES.md')
    New-VerifiedZip $source $tracked "Raptim-$version/"
)
$hashes | Set-Content "$folder/SHA256SUMS.txt" -Encoding ascii
if ($Tag) {
    $notes -join "`n`n---`n`n" | Set-Content "$folder/notes.md" -Encoding utf8NoBOM
}
$hashes
