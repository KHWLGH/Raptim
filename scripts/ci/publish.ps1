#Requires -Version 7.4
# Only the stable tag job receives a write token. Never replace an uploaded asset.
param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference = 'Stop'
$tag = $env:GITHUB_REF_NAME
$repo = $env:GITHUB_REPOSITORY
$commit = $env:GITHUB_SHA
if ($env:GITHUB_EVENT_NAME -cne 'push' -or $env:GITHUB_REF -cne "refs/tags/$tag" -or
    $tag -cnotmatch '^v\d+\.\d+\.\d+$' -or $repo -ne 'KHWLGH/Raptim' -or
    $commit -cnotmatch '^[0-9a-f]{40}$' -or !$env:GH_TOKEN) {
    throw 'Expected an authenticated stable tag push in KHWLGH/Raptim'
}
$version = $tag.Substring(1)
$headers = @{ Authorization = "Bearer $env:GH_TOKEN"; Accept = 'application/vnd.github+json' }
$api = "https://api.github.com/repos/$repo"
$marker = "<!-- Raptim $commit / Actions $env:GITHUB_RUN_ID -->"
$notes = (Get-Content -LiteralPath "$Directory/notes.md" -Raw).Trim() + [Environment]::NewLine + $marker
$archives = @("Raptim-$version-windows-x64.zip", "Raptim-$version-source.zip")
$files = $archives + 'SHA256SUMS.txt'
$digests = @{}
foreach ($file in $files) {
    $digests[$file] = (Get-FileHash -LiteralPath "$Directory/$file").Hash.ToLowerInvariant()
}
$checksums = foreach ($file in $archives) { "$($digests[$file])  $file" }
if (Compare-Object $checksums (Get-Content "$Directory/SHA256SUMS.txt") -CaseSensitive) {
    throw 'Package checksums do not match the downloaded artifacts'
}

function Assert-Tag {
    $ref = Invoke-RestMethod "$api/git/ref/tags/$tag" -Headers $headers
    $object = $ref.object
    if ($object.type -eq 'tag') {
        $object = (Invoke-RestMethod "$api/git/tags/$($object.sha)" -Headers $headers).object
    }
    if ($object.type -ne 'commit' -or $object.sha -cne $commit) {
        throw "Tag $tag no longer points to $commit"
    }
}

function Assert-NewerVersion {
    $latest = Invoke-RestMethod "$api/releases/latest" -Headers $headers
    if ($latest.tag_name -cnotmatch '^v\d+\.\d+\.\d+$' -or
        [version]$version -le [version]$latest.tag_name.Substring(1)) {
        throw "Refusing to replace latest release $($latest.tag_name) with $tag"
    }
}

function Assert-Release($Release, [bool]$Draft, [switch]$AllowPartial) {
    if ($Release.tag_name -cne $tag -or $Release.draft -ne $Draft -or $Release.prerelease -or
        $Release.author.login -ne 'github-actions[bot]' -or !$Release.body.Contains($marker)) {
        throw "Refusing to modify an unrelated release for $tag"
    }
    foreach ($asset in $Release.assets) {
        if ($asset.name -cnotin $files -or $asset.state -ne 'uploaded' -or
            $asset.size -ne (Get-Item "$Directory/$($asset.name)").Length -or
            $asset.digest -ne "sha256:$($digests[$asset.name])") {
            throw "Unexpected or mismatched release asset: $($asset.name)"
        }
    }
    if (!$AllowPartial -and $Release.assets.Count -ne $files.Count) {
        throw 'Incomplete release assets'
    }
}

Assert-Tag
# The tag lookup endpoint omits drafts. Search the authenticated release list.
$page = 1
do {
    $releases = Invoke-RestMethod "$api/releases?per_page=100&page=$page" -Headers $headers
    $release = @($releases | Where-Object tag_name -CEQ $tag)
    $page++
} while (!$release.Count -and $releases.Count -eq 100)
if ($release.Count -gt 1) { throw "Multiple releases for $tag" }
$release = $release[0]
if ($release -and !$release.draft) {
    Assert-Release $release $false
    Write-Host "Verified existing release $($release.html_url)"
    return
}

Assert-NewerVersion
if (!$release) {
    $draft = @{
        tag_name = $tag
        target_commitish = $commit
        name = "Raptim $version"
        body = $notes
        draft = $true
    }
    $release = Invoke-RestMethod "$api/releases" -Method Post -Headers $headers -ContentType 'application/json; charset=utf-8' -Body ($draft | ConvertTo-Json)
}
Assert-Release $release $true -AllowPartial
$id = $release.id
foreach ($file in $files) {
    if ($file -cin $release.assets.name) { continue }
    $url = "https://uploads.github.com/repos/$repo/releases/$id/assets?name=$file"
    Invoke-RestMethod $url -Method Post -Headers $headers -ContentType 'application/octet-stream' -InFile "$Directory/$file" | Out-Null
}
$release = Invoke-RestMethod "$api/releases/$id" -Headers $headers
Assert-Release $release $true
Assert-Tag
Assert-NewerVersion
$published = Invoke-RestMethod "$api/releases/$id" -Method Patch -Headers $headers -ContentType 'application/json' -Body '{"draft":false,"make_latest":"true"}'
Assert-Release $published $false
Write-Host "Published $($published.html_url)"
