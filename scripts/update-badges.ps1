param(
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')]
    [string]$Version,
    [Nullable[int64]]$Downloads,
    [switch]$FetchDownloads,
    [switch]$All
)

$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$badgesDir = Join-Path $root 'docs\badges'
$utf8NoBom = New-Object Text.UTF8Encoding($false)

if (-not $Version) {
    $cargoPath = Join-Path $root 'Cargo.toml'
    $Version = (Select-String -Path $cargoPath -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
}

function Format-CompactCount([int64]$Count) {
    if ($Count -lt 1000) {
        return $Count.ToString([Globalization.CultureInfo]::InvariantCulture)
    }
    if ($Count -lt 1000000) {
        return ([math]::Round($Count / 1000.0, 1)).ToString('0.0', [Globalization.CultureInfo]::InvariantCulture) + 'k'
    }
    return ([math]::Round($Count / 1000000.0, 1)).ToString('0.0', [Globalization.CultureInfo]::InvariantCulture) + 'M'
}

function Get-TotalDownloads {
    $repo = 'MertBak/battray'
    $headers = @{
        'User-Agent' = 'BatTray-Badge-Updater'
        'Accept'     = 'application/vnd.github+json'
    }
    if ($env:GITHUB_TOKEN) {
        $headers['Authorization'] = "Bearer $env:GITHUB_TOKEN"
    }

    [int64]$total = 0
    $page = 1
    while ($true) {
        $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases?per_page=100&page=$page" -Headers $headers
        if (-not $releases -or $releases.Count -eq 0) { break }
        foreach ($rel in $releases) {
            foreach ($asset in $rel.assets) {
                $total += [int64]$asset.download_count
            }
        }
        if ($releases.Count -lt 100) { break }
        $page++
    }
    return $total
}

function Get-SegmentWidth([string]$Text) {
    [double]$width = 0.0
    foreach ($ch in $Text.ToCharArray()) {
        if ('ilI.,:;!|ftrj/ -'.IndexOf($ch) -ge 0) {
            $width += 4.2
        } elseif ('mwMWGOQDHNUBR'.IndexOf($ch) -ge 0) {
            $width += 8.5
        } elseif ($ch -cmatch '^[A-Z]$') {
            $width += 7.3
        } elseif ($ch -cmatch '^[0-9]$') {
            $width += 6.8
        } else {
            $width += 6.4
        }
    }
    $seg = [int][math]::Ceiling($width + 14.0)
    if ($seg -lt 34) { return 34 }
    return $seg
}

function Escape-Xml([string]$Text) {
    return [Security.SecurityElement]::Escape($Text)
}

function New-BadgeSvg([string]$Label, [string]$Value, [string]$Color) {
    $lw = Get-SegmentWidth $Label
    $rw = Get-SegmentWidth $Value
    $tw = $lw + $rw
    $lx = ($lw / 2.0).ToString('0.#', [Globalization.CultureInfo]::InvariantCulture)
    $rx = ($lw + ($rw / 2.0)).ToString('0.#', [Globalization.CultureInfo]::InvariantCulture)
    $escLabel = Escape-Xml $Label
    $escValue = Escape-Xml $Value
    $title = Escape-Xml "$Label`: $Value"

    return @"
<svg xmlns="http://www.w3.org/2000/svg" width="$tw" height="20" role="img" aria-label="$title">
  <title>$title</title>
  <linearGradient id="s" x2="0" y2="100%">
    <stop offset="0" stop-color="#fff" stop-opacity=".1"/>
    <stop offset="1" stop-color="#000" stop-opacity=".1"/>
  </linearGradient>
  <clipPath id="r">
    <rect width="$tw" height="20" rx="3" fill="#fff"/>
  </clipPath>
  <g clip-path="url(#r)">
    <rect width="$lw" height="20" fill="#27272A"/>
    <rect x="$lw" width="$rw" height="20" fill="$Color"/>
    <rect width="$tw" height="20" fill="url(#s)"/>
    <rect x="0.5" y="0.5" width="$($tw - 1)" height="19" rx="2.5" fill="none" stroke="#fff" stroke-opacity=".1"/>
  </g>
  <g fill="#fff" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" font-size="11">
    <text x="$lx" y="15" fill="#010101" fill-opacity=".3">$escLabel</text>
    <text x="$lx" y="14">$escLabel</text>
    <text x="$rx" y="15" fill="#010101" fill-opacity=".3">$escValue</text>
    <text x="$rx" y="14">$escValue</text>
  </g>
</svg>
"@
}

if (-not (Test-Path -LiteralPath $badgesDir)) {
    New-Item -ItemType Directory -Path $badgesDir | Out-Null
}

function Write-Badge([string]$FileName, [string]$Label, [string]$Value, [string]$Color) {
    $path = Join-Path $badgesDir $FileName
    $svg = New-BadgeSvg -Label $Label -Value $Value -Color $Color
    [IO.File]::WriteAllText($path, $svg.TrimEnd() + [char]10, $utf8NoBom)
    Write-Output "Updated docs/badges/$FileName ($Label`: $Value)"
}

$dlCount = $Downloads
if ($null -eq $dlCount -and $FetchDownloads) {
    $dlCount = Get-TotalDownloads
}

Write-Badge 'release.svg' 'Release' "v$Version" '#E8501A'

if ($null -ne $dlCount) {
    $dlText = Format-CompactCount $dlCount
    Write-Badge 'downloads.svg' 'Downloads' $dlText '#16A34A'
} elseif ($All) {
    Write-Badge 'downloads.svg' 'Downloads' '—' '#16A34A'
}

if ($All) {
    Write-Badge 'website.svg' 'Website' 'mertbak.github.io/battray' '#3F3F46'
    Write-Badge 'rust.svg' 'Rust' 'Pure Win32' '#E8501A'
    Write-Badge 'platform.svg' 'Platform' 'Windows 10 / 11' '#3F3F46'
    Write-Badge 'license.svg' 'License' 'MIT' '#16A34A'
}
