[CmdletBinding()]
param(
    [string]$Version = 'latest',
    [string]$InstallDir = (Join-Path $HOME '.local\bin'),
    [string]$Mirror = $env:YMPT_MIRROR,
    [string]$PublicKey = $env:YMPT_MINISIGN_PUBLIC_KEY,
    [ValidateSet('msvc','gnu')][string]$Toolchain = 'msvc'
)
$ErrorActionPreference = 'Stop'
# Read the native machine type even in an emulated x64 PowerShell process.
$machine = Get-ItemPropertyValue -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment' -Name PROCESSOR_ARCHITECTURE
$arch = switch ($machine) {
    'AMD64' { 'x64' }
    'ARM64' { 'arm64' }
    default { throw 'Requires x64 or ARM64 Windows' }
}
if ($arch -eq 'arm64' -and $Toolchain -eq 'gnu') { throw 'Windows ARM64 requires MSVC' }
if ($Version -notmatch '^(latest|v\d+\.\d+\.\d+(-[a-z0-9.-]+)?)$') { throw 'Invalid version' }
if ($Mirror) {
    if ($Mirror -notmatch '^https://') { throw 'Mirror must use HTTPS' }
    $Mirror = $Mirror.TrimEnd('/') + '/'
}
$repo = 'https://github.com/YemaPT/ympt-cli/releases'
$base = if ($Version -eq 'latest') { "$repo/latest/download" } else { "$repo/download/$Version" }
$name = "ympt-windows-$arch-$Toolchain.zip"
$null = New-Item -ItemType Directory -Force -Path $InstallDir
$work = Join-Path $InstallDir ([guid]::NewGuid().ToString())
$null = New-Item -ItemType Directory -Path $work
function Get-YmptAsset([string]$Url,[string]$Destination) {
    Invoke-WebRequest -Uri $Url -UseBasicParsing -TimeoutSec 180 -OutFile $Destination
}
try {
    $sums = Join-Path $work 'SHA256SUMS'
    if ($PublicKey -and $Version -notmatch '-') {
        Get-YmptAsset "$Mirror$base/SHA256SUMS" $sums
        Get-YmptAsset "$Mirror$base/SHA256SUMS.minisig" "$sums.minisig"
        & minisign -Vm $sums -P $PublicKey
        if ($LASTEXITCODE -ne 0) { throw 'Signature verification failed' }
        $line = Get-Content -LiteralPath $sums -TotalCount 1
        if ($line -notmatch '^# ympt (v\d+\.\d+\.\d+)$') { throw 'Missing signed version' }
        if ($Version -ne 'latest' -and $Version -ne $Matches[1]) { throw 'Wrong signed version' }
        $Version = $Matches[1]
        $base = "$repo/download/$Version"
    } else {
        Get-YmptAsset "$base/SHA256SUMS" $sums
    }
    $pattern = '^([a-fA-F0-9]{64})  ' + [regex]::Escape($name) + '$'
    $entries = @(Get-Content -LiteralPath $sums | Where-Object { $_ -match $pattern })
    if ($entries.Count -ne 1) { throw 'Missing or duplicate checksum' }
    $expected = $entries[0].Substring(0,64)
    $archive = Join-Path $work $name
    Get-YmptAsset "$Mirror$base/$name" $archive
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash -ne $expected) { throw 'Invalid SHA-256' }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $exe = Join-Path $work 'ympt.exe'
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $files = @($zip.Entries | Where-Object { $_.FullName -ceq 'ympt.exe' })
        if ($files.Count -ne 1 -or $files[0].Length -gt 64MB) { throw 'Invalid ympt.exe entry' }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($files[0], $exe)
    } finally { $zip.Dispose() }
    $actual = & $exe --version
    if ($LASTEXITCODE -ne 0 -or $actual -notmatch '^ympt \d+\.\d+\.\d+(-[a-z0-9.-]+)?$') { throw 'Invalid executable' }
    if ($Version -ne 'latest' -and $actual -ne "ympt $($Version.Substring(1))") { throw 'Wrong executable version' }
    $target = Join-Path $InstallDir 'ympt.exe'
    if (Test-Path -LiteralPath $target) { [IO.File]::Replace($exe,$target,(Join-Path $work "previous.exe")) }
    else { [IO.File]::Move($exe,$target) }
    Write-Output "Installed $actual to $target"
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
