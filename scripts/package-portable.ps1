param(
  [string]$Output = "portable"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$out = [System.IO.Path]::GetFullPath((Join-Path $root $Output))
$releaseExe = Join-Path $root "src-tauri\target\release\yt-dlp-gui.exe"
$sourceBin = Join-Path $root "bin"

Write-Host "Building release bundle..."
Push-Location $root
try {
  npm run tauri build
} finally {
  Pop-Location
}

if (-not (Test-Path -LiteralPath $releaseExe)) {
  throw "Release executable was not produced: $releaseExe"
}

New-Item -ItemType Directory -Force -Path $out | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $out "bin") | Out-Null
Copy-Item -LiteralPath $releaseExe -Destination (Join-Path $out "yt-dlp-gui.exe") -Force

Get-ChildItem -LiteralPath $sourceBin -File | ForEach-Object {
  Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $out "bin\$($_.Name)") -Force
}

# The repository snapshot used for development may keep yt-dlp.exe at its
# root. Copy that file as a convenience when bin/ does not contain it yet.
foreach ($tool in @("yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe")) {
  $fromBin = Join-Path $sourceBin $tool
  $fromRoot = Join-Path $root $tool
  $source = if (Test-Path -LiteralPath $fromBin) { $fromBin } elseif (Test-Path -LiteralPath $fromRoot) { $fromRoot } else { $null }
  if ($null -ne $source) {
    Copy-Item -LiteralPath $source -Destination (Join-Path $out "bin\$tool") -Force
  }
}

Write-Host "Portable directory created: $out"
Write-Host "Place yt-dlp.exe, ffmpeg.exe, ffprobe.exe and optional deno.exe in $out\bin"
