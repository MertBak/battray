param(
    [Parameter(Mandatory = $true)]
    [string]$Tag
)

$ErrorActionPreference = "Stop"
$ver = $Tag.TrimStart("v")
$repo = "MertBak/battray"

$tmpDir = Join-Path $env:TEMP "battray-sync-$ver"
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
gh release download $Tag --repo $repo --pattern "SHA256SUMS.txt" --dir $tmpDir --clobber | Out-Null

$sumsText = Get-Content (Join-Path $tmpDir "SHA256SUMS.txt")
$exeHash = ($sumsText | Where-Object { $_ -match '\s+battray\.exe$' } | ForEach-Object { ($_ -split '\s+')[0] }) | Select-Object -First 1
$zipName = "battray-$ver-x64.zip"
$zipHash = ($sumsText | Where-Object { $_ -match "\s+$([regex]::Escape($zipName))$" } | ForEach-Object { ($_ -split '\s+')[0] }) | Select-Object -First 1

if (-not $exeHash -or -not $zipHash) {
    throw "Missing expected hashes in SHA256SUMS.txt for $Tag"
}

$assets = (gh release view $Tag --repo $repo --json assets | ConvertFrom-Json).assets
$zipSize = ($assets | Where-Object { $_.name -eq $zipName } | Select-Object -First 1).size
if (-not $zipSize) {
    throw "Missing $zipName asset on release $Tag"
}

$scoopPath = Join-Path $PSScriptRoot "..\bucket\battray.json"
$scoop = Get-Content $scoopPath -Raw | ConvertFrom-Json
$scoop.version = $ver
$scoop.architecture.'64bit'.url = "https://github.com/$repo/releases/download/$Tag/battray.exe"
$scoop.architecture.'64bit'.hash = $exeHash.ToLowerInvariant()
$scoop | ConvertTo-Json -Depth 6 | Set-Content -Path $scoopPath -Encoding utf8

$addonPath = Join-Path $PSScriptRoot "..\packaging\rustyfiles-addon.json"
$addon = Get-Content $addonPath -Raw | ConvertFrom-Json
$addon.version = $ver
$addon.files.x64.url = "https://github.com/$repo/releases/download/$Tag/$zipName"
$addon.files.x64.sha256 = $zipHash.ToLowerInvariant()
$addon.files.x64.size = [int64]$zipSize
$addon | ConvertTo-Json -Depth 6 | Set-Content -Path $addonPath -Encoding utf8

Write-Output "Synced bucket/battray.json and packaging/rustyfiles-addon.json for $Tag (zip=$zipSize bytes)"
