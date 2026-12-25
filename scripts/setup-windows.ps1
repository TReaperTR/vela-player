# Vela — Windows oynatma araçlarını indirme betiği
# mpv (shinchiro günlük yapıları) + ffmpeg/ffprobe (gyan.dev) indirir ve
# resources\bin klasörüne koyar. Yönetici izni gerekmez.
# Kullanım:  powershell -ExecutionPolicy Bypass -File scripts\setup-windows.ps1 [-Force]
param([switch]$Force)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root 'resources\bin'
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) 'vela-setup'
New-Item -ItemType Directory -Force -Path $bin, $tmp | Out-Null

$mpvUrl = 'https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-x86_64-20261210-git-afd386480c.7z'
$sevenUrl = 'https://www.7-zip.org/a/7zr.exe'
$ffmpegUrl = 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip'

function Get-RemoteFile([string]$url, [string]$destination) {
    if ((Test-Path $destination) -and -not $Force) { return }
    Write-Host "  indiriliyor: $url"
    & curl.exe -L --fail --retry 3 --retry-delay 2 -sS -o $destination $url
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $destination)) { throw "İndirilemedi: $url" }
}

# 1) mpv (video oynatma motoru)
$mpvFiles = @('mpv.exe', 'mpv.com', 'd3dcompiler_43.dll')
$mpvMissing = $mpvFiles | Where-Object { -not (Test-Path (Join-Path $bin $_)) }
if ($Force -or $mpvMissing.Count -gt 0) {
    $seven = Join-Path $tmp '7zr.exe'
    $mpvArchive = Join-Path $tmp 'mpv.7z'
    Get-RemoteFile $sevenUrl $seven
    Get-RemoteFile $mpvUrl $mpvArchive
    $mpvOut = Join-Path $tmp 'mpv'
    if (Test-Path $mpvOut) { Remove-Item -Recurse -Force $mpvOut }
    & $seven x $mpvArchive "-o$mpvOut" -y | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'mpv arşivi açılamadı.' }
    foreach ($name in @('mpv.exe', 'mpv.com', 'd3dcompiler_43.dll')) {
        Copy-Item (Join-Path $mpvOut $name) (Join-Path $bin $name) -Force
    }
    Write-Host '[Vela] mpv hazır.'
}

# 2) ffmpeg + ffprobe (medya bilgisi, gömülü altyazı çıkarma)
if ($Force -or -not (Test-Path (Join-Path $bin 'ffmpeg.exe')) -or -not (Test-Path (Join-Path $bin 'ffprobe.exe'))) {
    $ffZip = Join-Path $tmp 'ffmpeg.zip'
    Get-RemoteFile $ffmpegUrl $ffZip
    $ffOut = Join-Path $tmp 'ffmpeg'
    if (Test-Path $ffOut) { Remove-Item -Recurse -Force $ffOut }
    Expand-Archive -Path $ffZip -DestinationPath $ffOut -Force
    $ff = Get-ChildItem $ffOut -Recurse -Filter 'ffmpeg.exe' | Select-Object -First 1
    $fp = Get-ChildItem $ffOut -Recurse -Filter 'ffprobe.exe' | Select-Object -First 1
    if (-not $ff -or -not $fp) { throw 'ffmpeg arşivinde beklenen araçlar bulunamadı.' }
    Copy-Item $ff.FullName (Join-Path $bin 'ffmpeg.exe') -Force
    Copy-Item $fp.FullName (Join-Path $bin 'ffprobe.exe') -Force
    Write-Host '[Vela] ffmpeg ve ffprobe hazır.'
}

Write-Host "[Vela] Oynatma araçları hazır: $bin"
