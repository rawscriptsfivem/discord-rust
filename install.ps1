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

# Prefetch Vencord web build so the first launch does not block on download
$vcDir = Join-Path $env:LOCALAPPDATA 'DiscordRust\vencord'
New-Item -ItemType Directory -Force $vcDir | Out-Null
$vcBase = 'https://github.com/Vendicated/Vencord/releases/download/devbuild'
foreach ($name in @('browser.js', 'browser.css')) {
    $dest = Join-Path $vcDir $name
    Write-Output "Vencord: $name"
    Invoke-WebRequest -Uri "$vcBase/$name" -OutFile $dest -UseBasicParsing
}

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
