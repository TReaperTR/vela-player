# Vela — kaynak koddan derleme ve paketleme betiği (Windows)
# Kullanım:  powershell -ExecutionPolicy Bypass -File scripts\package.ps1
param(
    [switch]$SkipSetup,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { $version = '1.0.0' }

$requiredBins = @('mpv.exe', 'mpv.com', 'd3dcompiler_43.dll', 'ffmpeg.exe', 'ffprobe.exe')
$missingBins = $requiredBins | Where-Object { -not (Test-Path (Join-Path $root "resources\bin\$_")) }

if (-not $SkipSetup -and $missingBins.Count -gt 0) {
    Write-Host "[Vela] Oynatma araçları indiriliyor (eksik: $($missingBins -join ', '))..."
    & (Join-Path $PSScriptRoot 'setup-windows.ps1') -Force
    $missingBins = $requiredBins | Where-Object { -not (Test-Path (Join-Path $root "resources\bin\$_")) }
}
if ($missingBins.Count -gt 0) {
    throw "Gerekli araçlar eksik: resources\bin\$($missingBins -join ', resources\bin\'). İnternet bağlantısıyla scripts\setup-windows.ps1 -Force çalıştırın."
}

if (-not $SkipBuild) {
    Write-Host '[Vela] Sürüm derlemesi yapılıyor (cargo build --release)...'
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Sürüm derlemesi başarısız oldu.' }
}

$exe = Join-Path $root 'target\release\vela.exe'
if (-not (Test-Path $exe)) { throw "Derlenmiş oynatıcı bulunamadı: $exe" }

$dist = Join-Path $root 'dist\Vela'
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force -Path $dist | Out-Null
Copy-Item $exe (Join-Path $dist 'vela.exe')
Copy-Item (Join-Path $root 'LICENSE') (Join-Path $dist 'LICENSE.txt') -Force
Copy-Item (Join-Path $root 'README.md') (Join-Path $dist 'README.md') -Force

# Oynatma araçları (mpv, ffmpeg, ffprobe)
$binOut = Join-Path $dist 'resources\bin'
New-Item -ItemType Directory -Force -Path $binOut | Out-Null
foreach ($name in @('mpv.exe', 'mpv.com', 'd3dcompiler_43.dll', 'ffmpeg.exe', 'ffprobe.exe')) {
    $source = Join-Path $root "resources\bin\$name"
    if (-not (Test-Path $source)) { throw "Gerekli araç eksik: resources\bin\$name (önce scripts\setup-windows.ps1 çalıştırın)" }
    Copy-Item $source (Join-Path $binOut $name) -Force
}

# Arayüz arka planı
$uiOut = Join-Path $dist 'resources\ui'
New-Item -ItemType Directory -Force -Path $uiOut | Out-Null
Copy-Item (Join-Path $root 'resources\ui\app-bg.png') (Join-Path $uiOut 'app-bg.png') -Force

# Örnek koleksiyon: yalnızca çalışması için gereken dosyalar (SVG kaynakları pakete girmez)
$demoRoot = Join-Path $root 'resources\demo'
$demoOut = Join-Path $dist 'resources\demo'
New-Item -ItemType Directory -Force -Path (Join-Path $demoOut 'art') | Out-Null
Copy-Item (Join-Path $demoRoot 'manifest.json') (Join-Path $demoOut 'manifest.json') -Force
Get-ChildItem $demoRoot -Recurse -File | Where-Object { $_.Extension -in @('.mkv', '.srt') -and $_.FullName -notmatch '\\art\\' } | ForEach-Object {
    $rel = $_.FullName.Substring($demoRoot.Length).TrimStart('\')
    $target = Join-Path $demoOut $rel
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
    Copy-Item $_.FullName $target -Force
}
Get-ChildItem (Join-Path $demoRoot 'art') -Filter '*.png' | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $demoOut "art\$($_.Name)") -Force
}

$zipPath = Join-Path $root "dist\Vela-$version-win64.zip"
if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
Compress-Archive -Path (Join-Path $dist '*') -DestinationPath $zipPath -CompressionLevel Optimal
$sizeMb = [math]::Round((Get-Item $zipPath).Length / 1MB, 1)
Write-Host "[Vela] Paket hazır: $zipPath ($sizeMb MB)"
