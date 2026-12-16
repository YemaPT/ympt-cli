$ErrorActionPreference = 'Stop'
$fixture = if ($env:YMPT_BIN) { $env:YMPT_BIN } else { (Resolve-Path 'target/debug/ympt.exe').Path }
$tool = 'msvc'
$version = 'v' + (& $fixture --version).Split(' ')[1]
$dir = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$env:YMPT_MINISIGN_PUBLIC_KEY = if ($version -match '-') { 'unused-preview-key' } else { '' }
function Invoke-WebRequest {
    param([string]$Uri, [switch]$UseBasicParsing, [int]$TimeoutSec, [string]$OutFile)
    if ($TimeoutSec -le 0) { throw 'No timeout' }
    $base = "https://github.com/YemaPT/ympt-cli/releases/download/$version"
    $name = "ympt-windows-x64-$tool.zip"
    if ($Uri -eq "$base/SHA256SUMS") {
        Set-Content -LiteralPath $OutFile -Value "$expectedHash  $name" -Encoding ascii
    } elseif ($Uri -eq "https://mirror.invalid/$base/$name") {
        Copy-Item -LiteralPath $fixtureZip -Destination $OutFile
    } else { throw "Unexpected URL $Uri" }
}
try {
    $null = New-Item -ItemType Directory -Path $dir
    $fixtureZip = Join-Path $dir 'fixture.zip'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::Open($fixtureZip, 'Create')
    try { $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $fixture, 'ympt.exe') }
    finally { $zip.Dispose() }
    $expectedHash = (Get-FileHash -LiteralPath $fixtureZip -Algorithm SHA256).Hash
    $params = @{ Version = $version; InstallDir = $dir; Mirror = 'https://mirror.invalid' }
    & ./install.ps1 @params
    & ./install.ps1 @params
    $tool = 'gnu'
    $params.Toolchain = $tool
    & ./install.ps1 @params
    $expectedHash = '0' * 64
    try {
        & ./install.ps1 @params
        throw 'Accepted a broken checksum'
    } catch {
        if ($_.Exception.Message -ne 'Invalid SHA-256') { throw }
    }
    if ((Get-FileHash (Join-Path $dir 'ympt.exe')).Hash -ne (Get-FileHash $fixture).Hash) {
        throw 'Lost previous installation'
    }
} finally {
    if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
}
