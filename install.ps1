$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'DiscordRust\build' }
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'Build fehlgeschlagen' }

Get-Process discord-rust -ErrorAction SilentlyContinue | Stop-Process -Force

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$exe = Join-Path $dist 'discord-rust.exe'
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\discord-rust.exe') $exe -Force

$shell = New-Object -ComObject WScript.Shell
$targets = @(
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Discord Rust.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'Discord Rust.lnk')
)
foreach ($lnkPath in $targets) {
    $lnk = $shell.CreateShortcut($lnkPath)
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $dist
    $lnk.IconLocation = "$exe,0"
    $lnk.Description = 'Discord Rust'
    $lnk.Save()
    Write-Output "Verknuepfung: $lnkPath"
}
Write-Output "Installiert: $exe"
