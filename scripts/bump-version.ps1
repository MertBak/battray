param(
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')]
    [string]$Version,
    [switch]$Check
)

$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$utf8NoBom = New-Object Text.UTF8Encoding($false)

$cargoPath = Join-Path $root 'Cargo.toml'
$issPath = Join-Path $root 'installer\battray.iss'
$rcPath = Join-Path $root 'assets\battray.rc'
$htmlPath = Join-Path $root 'docs\index.html'
$readmePath = Join-Path $root 'README.md'

if (-not $Check -and -not $Version) {
    throw 'Specify -Version X.Y.Z to update all version files, or -Check to verify current consistency.'
}

if ($Version -and -not $Check) {
    $parts = $Version.Split('.')
    $commaVer = "$($parts[0]),$($parts[1]),$($parts[2]),0"
    $fourDotVer = "$Version.0"

    $cargo = [IO.File]::ReadAllText($cargoPath)
    $cargo = [regex]::Replace($cargo, '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`"", 1)
    [IO.File]::WriteAllText($cargoPath, $cargo, $utf8NoBom)

    $iss = [IO.File]::ReadAllText($issPath)
    $iss = [regex]::Replace($iss, '(?m)^#define MyAppVersion "[^"]+"', "#define MyAppVersion `"$Version`"", 1)
    [IO.File]::WriteAllText($issPath, $iss, $utf8NoBom)

    $rc = [IO.File]::ReadAllText($rcPath)
    $rc = [regex]::Replace($rc, '(?m)^FILEVERSION\s+[0-9,]+', "FILEVERSION     $commaVer", 1)
    $rc = [regex]::Replace($rc, '(?m)^PRODUCTVERSION\s+[0-9,]+', "PRODUCTVERSION  $commaVer", 1)
    $rc = [regex]::Replace($rc, 'VALUE "FileVersion",\s*"[^"]+"', "VALUE `"FileVersion`",      `"$fourDotVer`"", 1)
    $rc = [regex]::Replace($rc, 'VALUE "ProductVersion",\s*"[^"]+"', "VALUE `"ProductVersion`",   `"$Version`"", 1)
    [IO.File]::WriteAllText($rcPath, $rc, $utf8NoBom)

    $html = [IO.File]::ReadAllText($htmlPath)
    $html = [regex]::Replace($html, 'Latest Release: v[0-9]+\.[0-9]+\.[0-9]+', "Latest Release: v$Version")
    $html = [regex]::Replace(
        $html,
        'releases/download/v[0-9]+\.[0-9]+\.[0-9]+/battray-[0-9]+\.[0-9]+\.[0-9]+-x64\.zip',
        "releases/download/v$Version/battray-$Version-x64.zip"
    )
    [IO.File]::WriteAllText($htmlPath, $html, $utf8NoBom)

    $readme = [IO.File]::ReadAllText($readmePath)
    $readme = [regex]::Replace($readme, 'battray-[0-9]+\.[0-9]+\.[0-9]+-x64\.zip', "battray-$Version-x64.zip")
    [IO.File]::WriteAllText($readmePath, $readme, $utf8NoBom)

    & (Join-Path $PSScriptRoot 'update-badges.ps1') -Version $Version

    $lockPath = Join-Path $root 'Cargo.lock'
    $lock = [IO.File]::ReadAllText($lockPath)
    $lock = [regex]::Replace(
        $lock,
        '(?ms)(^\[\[package\]\]\r?\nname = "battray"\r?\nversion = )"[^"]+"',
        "`${1}`"$Version`"",
        1
    )
    [IO.File]::WriteAllText($lockPath, $lock, $utf8NoBom)
}

# Verify all 5 files match (mirrors CI "Verify release versions" step + README check)
$cargoVer = (Select-String -Path $cargoPath -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
$setupVer = (Select-String -Path $issPath -Pattern '^#define MyAppVersion "([^"]+)"').Matches[0].Groups[1].Value
$rcProdVer = (Select-String -Path $rcPath -Pattern 'VALUE "ProductVersion",\s*"([^"]+)"').Matches[0].Groups[1].Value
$rcFileVer = (Select-String -Path $rcPath -Pattern 'VALUE "FileVersion",\s*"([^"]+)"').Matches[0].Groups[1].Value
$expectedComma = ($cargoVer.Split('.') -join ',') + ',0'

if ($Version -and $cargoVer -cne $Version) {
    throw "Cargo.toml version ($cargoVer) does not match requested $Version."
}
if ($setupVer -cne $cargoVer -or $rcProdVer -cne $cargoVer -or $rcFileVer -cne "$cargoVer.0") {
    throw "Version mismatch: Cargo=$cargoVer, Installer=$setupVer, rc.ProductVersion=$rcProdVer, rc.FileVersion=$rcFileVer"
}
if (-not (Select-String -Path $rcPath -Pattern "^FILEVERSION\s+$expectedComma\r?$" -Quiet) -or
    -not (Select-String -Path $rcPath -Pattern "^PRODUCTVERSION\s+$expectedComma\r?$" -Quiet)) {
    throw "assets/battray.rc FILEVERSION/PRODUCTVERSION does not match $expectedComma"
}
if (-not (Select-String -Path $htmlPath -SimpleMatch "Latest Release: v$cargoVer" -Quiet) -or
    -not (Select-String -Path $htmlPath -SimpleMatch "releases/download/v$cargoVer/battray-$cargoVer-x64.zip" -Quiet)) {
    throw "docs/index.html version badge or zip download link does not match $cargoVer"
}
if (-not (Select-String -Path $readmePath -SimpleMatch "battray-$cargoVer-x64.zip" -Quiet)) {
    throw "README.md rustyfiles zip reference does not match $cargoVer"
}

$releaseBadgePath = Join-Path $root 'docs\badges\release.svg'
if (-not (Test-Path -LiteralPath $releaseBadgePath) -or -not (Select-String -Path $releaseBadgePath -SimpleMatch "v$cargoVer" -Quiet)) {
    throw "docs/badges/release.svg does not match v$cargoVer"
}

$cargoLockPath = Join-Path $root 'Cargo.lock'
$lockText = [IO.File]::ReadAllText($cargoLockPath)
if ($lockText -notmatch "(?ms)^\[\[package\]\]\r?\nname = `"battray`"\r?\nversion = `"$([regex]::Escape($cargoVer))`"") {
    throw "Cargo.lock package version for battray does not match $cargoVer"
}

Write-Output "All version files verified in sync at v$cargoVer."
