#requires -Version 7.0
# Exercise the same first-run path as cargo install without touching the user's installation.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ZellijExecutable)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Requires Windows.' }
$exe = (Resolve-Path -LiteralPath $ZellijExecutable).ProviderPath
$root = Join-Path ([IO.Path]::GetTempPath()) ('zellij-cargo-conpty-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $root
try {
    $copy = Join-Path $root 'zellij.exe'
    Copy-Item -LiteralPath $exe -Destination $copy
    $jobs = 1..4 | ForEach-Object { Start-Process $copy -ArgumentList '--version' -WindowStyle Hidden -PassThru }
    foreach ($job in $jobs) {
        $job.WaitForExit()
        if ($job.ExitCode -ne 0) { throw "Concurrent launch failed: $($job.ExitCode)" }
    }
    $providers = @(Get-ChildItem -LiteralPath (Join-Path $root 'conpty') -Directory -Force)
    if ($providers.Count -ne 1) { throw 'Expected one provider and no staging directories' }
    $provider = $providers[0].FullName
    $manifest = Get-Content -LiteralPath (Join-Path $provider 'manifest.json') -Raw | ConvertFrom-Json
    if ($manifest.architecture -ne $providers[0].Name) { throw 'Architecture mismatch' }
    foreach ($name in 'conpty.dll', 'OpenConsole.exe') {
        $path = Join-Path $provider $name
        $record = $manifest.binaries | Where-Object name -eq $name
        if ((Get-FileHash -LiteralPath $path).Hash -ne $record.sha256) { throw "Invalid $name" }
        $signature = Get-AuthenticodeSignature -LiteralPath $path
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '^CN=Microsoft Corporation,') {
            throw "Unexpected signer: $name"
        }
    }
    foreach ($notice in 'licenses/LICENSE', 'licenses/NOTICE.md') {
        if (!(Get-Item -LiteralPath (Join-Path $provider $notice)).Length) { throw "Missing $notice" }
    }
    # A manually managed directory must not be mixed with the embedded pair.
    $dll = Join-Path $provider 'conpty.dll'
    Remove-Item -LiteralPath $dll
    & $copy --version | Out-Null
    if ($LASTEXITCODE -ne 0 -or (Test-Path -LiteralPath $dll)) { throw 'Existing provider modified' }
    Write-Host "Verified concurrent first launch and provider preservation: $($manifest.packageVersion)"
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
