param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('\Av[0-9]+\.[0-9]+\.[0-9]+\z')]
    [string]$Tag,
    [Parameter(Mandatory = $true)]
    [string]$ManifestPath,
    [string]$SignaturePath,
    [switch]$Verify
)

$ErrorActionPreference = 'Stop'
$manifest = Get-Item -LiteralPath $ManifestPath
if (-not $SignaturePath) {
    $SignaturePath = $manifest.FullName + '.sig'
}
$signatureFile = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($SignaturePath)
if ($signatureFile -ieq $manifest.FullName) {
    throw 'The signature must be written to a separate file.'
}
if ($manifest.Length -lt 1 -or $manifest.Length -gt 16384) {
    throw 'Invalid manifest size.'
}
$published = [IO.File]::ReadAllBytes($manifest.FullName)
$prefix = [Text.Encoding]::ASCII.GetBytes("BatTray-Update $Tag" + [char]10)
[byte[]]$payload = $prefix + $published

$publicKey = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot '..\assets\update-key.bin'))
$blobFormat = [Security.Cryptography.CngKeyBlobFormat]::GenericPublicBlob
if ($Verify) {
    $key = [Security.Cryptography.CngKey]::Import($publicKey, $blobFormat)
} else {
    $provider = [Security.Cryptography.CngProvider]::MicrosoftSoftwareKeyStorageProvider
    $key = [Security.Cryptography.CngKey]::Open('BatTray.ReleaseManifest.RSA.v1', $provider)
}
try {
    if (-not $Verify -and [Convert]::ToBase64String($publicKey) -cne [Convert]::ToBase64String($key.Export($blobFormat))) {
        throw 'The release signing key does not match the public key pinned in BatTray.'
    }

    $rsa = [Security.Cryptography.RSACng]::new($key)
    try {
        $algorithm = [Security.Cryptography.HashAlgorithmName]::SHA256
        $padding = [Security.Cryptography.RSASignaturePadding]::Pkcs1
        $signature = if ($Verify) { [IO.File]::ReadAllBytes($signatureFile) } else { $rsa.SignData($payload, $algorithm, $padding) }
        if (-not $rsa.VerifyData($payload, $signature, $algorithm, $padding)) {
            throw 'The release manifest signature did not verify.'
        }
        if (-not $Verify) {
            [IO.File]::WriteAllBytes($signatureFile, $signature)
        }
    } finally {
        $rsa.Dispose()
    }
} finally {
    $key.Dispose()
}

Write-Output $signatureFile
