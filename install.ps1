[CmdletBinding()]
param(
    [string]$Version = 'latest',
    [switch]$NoModifyPath,
    [switch]$AddToPath,
    [string]$InstallDir = (Join-Path $HOME '.local\bin'),
    [string]$Mirror = $env:YMPT_MIRROR,
    [string]$PublicKey = $env:YMPT_MINISIGN_PUBLIC_KEY,
    [ValidateSet('msvc','gnu')][string]$Toolchain = 'msvc'
)
$ErrorActionPreference = 'Stop'
if ($AddToPath -and $NoModifyPath) { throw 'Choose only one PATH option' }
$InstallDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($InstallDir)
if ($InstallDir.Contains(';')) { throw 'InstallDir cannot contain a semicolon' }
function Add-YmptPath([string]$Current, [string]$Directory) {
    foreach ($item in ($Current -split ';')) {
        $expanded = [Environment]::ExpandEnvironmentVariables($item.Trim().Trim('"'))
        if ($expanded.TrimEnd('\') -ieq $Directory.TrimEnd('\')) { return $Current }
    }
    if (!$Current) { return $Directory }
    return "$Directory;$Current"
}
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
$keepBackup = $false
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
    if (Test-Path -LiteralPath $target) {
        $backup = Join-Path $work "previous.exe"
        try {
            [IO.File]::Replace($exe, $target, $backup)
        } catch {
            if (Test-Path -LiteralPath $backup) {
                try {
                    if (!(Test-Path -LiteralPath $target)) { [IO.File]::Move($backup, $target) }
                } catch {
                    $keepBackup = $true
                    throw "Restore the previous binary manually from $backup"
                }
            }
            throw "Cannot replace $target. Stop ympt daemon, close other ympt processes and check write permissions."
        }
    } else { [IO.File]::Move($exe,$target) }
    if (!$NoModifyPath -and ($AddToPath -or $InstallDir.TrimEnd('\') -ieq (Join-Path $HOME '.local\bin'))) {
        $env:Path = Add-YmptPath $env:Path $InstallDir
        try {
            $current = [Environment]::GetEnvironmentVariable('Path','User')
            $updated = Add-YmptPath $current $InstallDir
            if ($current -cne $updated) {
                [Environment]::SetEnvironmentVariable('Path', $updated, 'User')
            }
        } catch {
            [Console]::Error.WriteLine("Could not persist user PATH. Add $InstallDir manually.")
        }
    }
    Write-Output "Installed $actual to $target"
} finally {
    if (!$keepBackup) { Remove-Item -LiteralPath $work -Recurse -Force }
}
