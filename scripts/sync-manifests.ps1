param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+$')]
    [string]$Tag
)

$ErrorActionPreference = 'Stop'
$ver = $Tag.Substring(1)
$repo = 'MertBak/battray'
$zipName = "battray-$ver-x64.zip"
$releaseUrl = "https://github.com/$repo/releases/download/$Tag"
$headers = @{ 'User-Agent' = 'BatTray-Manifest-Sync'; 'Accept' = 'application/vnd.github+json' }
if ($env:GITHUB_ACTIONS -eq 'true' -and $env:GITHUB_TOKEN) {
    $headers['Authorization'] = "Bearer $env:GITHUB_TOKEN"
}
$release = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/tags/$Tag" -Headers $headers
if ($release.draft -or $release.prerelease -or $release.tag_name -cne $Tag) {
    throw "Expected a published stable release for $Tag"
}

$tmpDir = Join-Path ([IO.Path]::GetTempPath()) "battray-sync-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $tmpDir | Out-Null
try {
    $assets = @{}
    $names = @('SHA256SUMS.txt', 'battray.exe', 'BatTray-Setup.exe', $zipName)
    $requiresSignature = [version]$ver -ge [version]'2.12.0'
    if ($requiresSignature) {
        $names += 'SHA256SUMS.txt.sig'
    }
    foreach ($name in $names) {
        $matchesForName = @($release.assets | Where-Object { $_.name -ceq $name -and $_.state -eq 'uploaded' })
        if ($matchesForName.Count -ne 1) {
            throw "Missing or duplicate release asset $name in $Tag"
        }

        $asset = $matchesForName[0]
        $path = Join-Path $tmpDir $name
        Invoke-WebRequest -Uri "$releaseUrl/$name" -UseBasicParsing -OutFile $path
        if ((Get-Item -LiteralPath $path).Length -ne $asset.size) {
            throw "Downloaded file size differs from the release metadata for $name"
        }
        $assets[$name] = $asset
    }

    $manifestPath = Join-Path $tmpDir 'SHA256SUMS.txt'
    if ($requiresSignature) {
        & (Join-Path $PSScriptRoot 'sign-update.ps1') -Tag $Tag -ManifestPath $manifestPath -Verify | Out-Null
    }
    $sums = Get-Content -LiteralPath $manifestPath
    $hashes = @{}
    foreach ($name in @('battray.exe', 'BatTray-Setup.exe', $zipName)) {
        $pattern = '^([0-9a-fA-F]{64})\s+' + [regex]::Escape($name) + '$'
        $lines = @($sums | Where-Object { $_ -cmatch $pattern })
        if ($lines.Count -ne 1) {
            throw "Missing or duplicate checksum for $name in $Tag"
        }
        $expected = [regex]::Match($lines[0], $pattern).Groups[1].Value.ToLowerInvariant()
        $actual = (Get-FileHash -LiteralPath (Join-Path $tmpDir $name) -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -cne $expected) {
            throw "SHA-256 mismatch for $name in $Tag"
        }
        $hashes[$name] = $actual
    }

    $scoopPath = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../bucket/battray.json'))
    $addonPath = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../packaging/rustyfiles-addon.json'))
    $scoop = Get-Content -LiteralPath $scoopPath -Raw | ConvertFrom-Json
    $addon = Get-Content -LiteralPath $addonPath -Raw | ConvertFrom-Json
    $scoopBefore = $scoop | ConvertTo-Json -Depth 6 -Compress
    $addonBefore = $addon | ConvertTo-Json -Depth 6 -Compress
    $scoop.version = $ver
    $scoop.architecture.'64bit'.url = "$releaseUrl/battray.exe"
    $scoop.architecture.'64bit'.hash = $hashes['battray.exe']
    $addon.version = $ver
    $addon.files.x64.url = "$releaseUrl/$zipName"
    $addon.files.x64.sha256 = $hashes[$zipName]
    $addon.files.x64.size = [int64]$assets[$zipName].size

    $encoding = New-Object Text.UTF8Encoding($false)
    $scoopText = ($scoop | ConvertTo-Json -Depth 6) + [char]10
    $addonText = ($addon | ConvertTo-Json -Depth 6) + [char]10
    $changes = @()
    if (($scoop | ConvertTo-Json -Depth 6 -Compress) -cne $scoopBefore) {
        $changes += @{ Path = $scoopPath; Text = $scoopText }
    }
    if (($addon | ConvertTo-Json -Depth 6 -Compress) -cne $addonBefore) {
        $changes += @{ Path = $addonPath; Text = $addonText }
    }

    $transaction = [guid]::NewGuid().ToString('N')
    try {
        foreach ($change in $changes) {
            $change.Staged = "$($change.Path).$transaction.tmp"
            $change.Backup = "$($change.Path).$transaction.bak"
            [IO.File]::WriteAllText($change.Staged, $change.Text, $encoding)
        }
        foreach ($change in $changes) {
            [IO.File]::Replace($change.Staged, $change.Path, $change.Backup)
        }
    } catch {
        $failure = $_
        $recovery = @()
        foreach ($change in $changes) {
            if ($change.Backup -and [IO.File]::Exists($change.Backup)) {
                try {
                    [IO.File]::Replace($change.Backup, $change.Path, [NullString]::Value)
                } catch {
                    $change.KeepBackup = $true
                    $recovery += $change.Backup
                }
            }
        }
        if ($recovery.Count -gt 0) {
            throw "Manifest update failed ($failure). Recovery backups: $($recovery -join ', ')"
        }
        throw $failure
    } finally {
        foreach ($change in $changes) {
            if ($change.Staged) {
                [IO.File]::Delete($change.Staged)
            }
            if ($change.Backup -and -not $change.KeepBackup) {
                [IO.File]::Delete($change.Backup)
            }
        }
    }
    Write-Output "Verified release assets and synced both manifests for $Tag."
    try {
        & (Join-Path $PSScriptRoot 'update-badges.ps1') -Version $ver -FetchDownloads
    } catch {
        Write-Warning "Badge refresh skipped: $_"
    }
} finally {
    Get-ChildItem -LiteralPath $tmpDir -File | ForEach-Object { Remove-Item -LiteralPath $_.FullName }
    Remove-Item -LiteralPath $tmpDir
}
