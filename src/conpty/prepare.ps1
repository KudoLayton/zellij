# Windows build helper. No NuGet CLI or admin privileges required.
param([Parameter(Mandatory)][string]$Architecture)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

function Get-Sha256([IO.Stream]$Stream) {
    $hasher = [Security.Cryptography.SHA256]::Create()
    try { [BitConverter]::ToString($hasher.ComputeHash($Stream)).Replace('-', '') }
    finally { $hasher.Dispose() }
}
function Get-FileSha256([string]$Path) {
    $fileStream = [IO.File]::OpenRead($Path)
    try { Get-Sha256 $fileStream } finally { $fileStream.Dispose() }
}

$id = 'microsoft.windows.console.conpty'
$version = '1.25.261109001'
$sha256 = '3D77F535DF848E44225C2A8912AC844FECB23F3057732B639F3034B587496F09'
$name = "$id.$version.nupkg"
$url = "https://api.nuget.org/v3-flatcontainer/$id/$version/$name"
$rid = switch ($Architecture) {
    'x86_64' { 'x64' }
    'aarch64' { 'arm64' }
    'x86' { 'x86' }
    default { throw "Unsupported ConPTY target: $Architecture" }
}

$package = $env:ZELLIJ_CONPTY_NUPKG
if (!$package) {
    $package = Join-Path $env:OUT_DIR $name
    if (!(Test-Path -LiteralPath $package)) {
        $partial = "$package.partial"
        try {
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $partial -TimeoutSec 90
            if ((Get-FileSha256 $partial) -ne $sha256) {
                throw 'Downloaded ConPTY NuGet SHA-256 mismatch'
            }
            [IO.File]::Move($partial, $package)
        } finally {
            Remove-Item -LiteralPath $partial -Force -ErrorAction SilentlyContinue
        }
    }
}
# Keep the verified file open, denying writes until extraction is complete.
$stream = [IO.File]::OpenRead($package)
try {
    if ((Get-Sha256 $stream) -ne $sha256) {
        throw "ConPTY NuGet SHA-256 mismatch: $package"
    }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read)
    try {
        $files = [ordered]@{
            'conpty.dll' = "runtimes/win-$rid/native/conpty.dll"
            'OpenConsole.exe' = "build/native/runtimes/$rid/OpenConsole.exe"
        }
        $binaries = foreach ($file in $files.Keys) {
            $path = Join-Path $env:OUT_DIR $file
            [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($files[$file]), $path, $true)
            [ordered]@{ name = $file; sha256 = (Get-FileSha256 $path) }
        }
        $manifest = [ordered]@{
            architecture = $Architecture; sourceUrl = $url; packageVersion = $version
            packageSha256 = $sha256; binaries = $binaries
        } | ConvertTo-Json -Depth 4
        [IO.File]::WriteAllText((Join-Path $env:OUT_DIR 'manifest.json'), $manifest)
    } finally { $zip.Dispose() }
} finally { $stream.Dispose() }
