param(
  [string]$Output = "portable",
  [switch]$DownloadDependencies,
  [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$out = [System.IO.Path]::GetFullPath((Join-Path $root $Output))
$releaseExe = Join-Path $root "src-tauri\target\release\yt-dlp-gui.exe"
$sourceBin = Join-Path $root "bin"
$portableBin = Join-Path $out "bin"

if (-not $SkipBuild) {
  Write-Host "Building release bundle..."
  Push-Location $root
  try {
    npm run tauri build
  } finally {
    Pop-Location
  }
}

if (-not (Test-Path -LiteralPath $releaseExe)) {
  throw "Release executable was not produced: $releaseExe"
}

New-Item -ItemType Directory -Force -Path $out | Out-Null
New-Item -ItemType Directory -Force -Path $portableBin | Out-Null
Copy-Item -LiteralPath $releaseExe -Destination (Join-Path $out "yt-dlp-gui.exe") -Force
Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination (Join-Path $out "README.md") -Force

Get-ChildItem -LiteralPath $sourceBin -File | ForEach-Object {
  Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $portableBin $_.Name) -Force
}

# The repository snapshot used for development may keep yt-dlp.exe at its
# root. Copy that file as a convenience when bin/ does not contain it yet.
foreach ($tool in @("yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe")) {
  $fromBin = Join-Path $sourceBin $tool
  $fromRoot = Join-Path $root $tool
  $source = if (Test-Path -LiteralPath $fromBin) { $fromBin } elseif (Test-Path -LiteralPath $fromRoot) { $fromRoot } else { $null }
  if ($null -ne $source) {
    Copy-Item -LiteralPath $source -Destination (Join-Path $portableBin $tool) -Force
  }
}

function Get-GitHubHeaders {
  return @{
    Accept = "application/vnd.github+json"
    "User-Agent" = "yt-dlp-gui-portable-builder"
  }
}

function Assert-Sha256 {
  param(
    [string]$Path,
    [AllowNull()][string]$Digest,
    [string]$Name
  )
  if ([string]::IsNullOrWhiteSpace($Digest) -or -not $Digest.StartsWith("sha256:", [System.StringComparison]::OrdinalIgnoreCase)) {
    return
  }
  $expected = $Digest.Substring(7).ToLowerInvariant()
  $actual = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actual -ne $expected) {
    throw "SHA-256 validation failed for $Name. Expected $expected, got $actual."
  }
}

function Download-GitHubAsset {
  param(
    [object]$Asset,
    [string]$Destination
  )
  Write-Host "Downloading $($Asset.name)..."
  Invoke-WebRequest -Headers (Get-GitHubHeaders) -Uri $Asset.browser_download_url -OutFile $Destination
  Assert-Sha256 -Path $Destination -Digest $Asset.digest -Name $Asset.name
}

function Find-ZipTool {
  param(
    [string]$Directory,
    [string]$Name
  )
  $tool = Get-ChildItem -LiteralPath $Directory -Recurse -File -Filter $Name | Select-Object -First 1
  if ($null -eq $tool) {
    throw "$Name was not found in the downloaded archive."
  }
  return $tool.FullName
}

function Download-GitHubDependencies {
  $headers = Get-GitHubHeaders
  $downloads = Join-Path $out ".downloads-$([guid]::NewGuid().ToString('N'))"
  $extract = Join-Path $downloads "extract"
  New-Item -ItemType Directory -Force -Path $downloads | Out-Null
  try {
    $ytRelease = Invoke-RestMethod -Headers $headers -Uri "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest"
    $ytAsset = $ytRelease.assets | Where-Object { $_.name -ieq "yt-dlp.exe" } | Select-Object -First 1
    if ($null -eq $ytAsset) { throw "yt-dlp.exe was not found in the latest GitHub release." }
    $ytPath = Join-Path $downloads "yt-dlp.exe"
    Download-GitHubAsset -Asset $ytAsset -Destination $ytPath
    Copy-Item -LiteralPath $ytPath -Destination (Join-Path $portableBin "yt-dlp.exe") -Force

    $ffmpegRelease = Invoke-RestMethod -Headers $headers -Uri "https://api.github.com/repos/BtbN/FFmpeg-Builds/releases/latest"
    $ffmpegAsset = $ffmpegRelease.assets | Where-Object {
      $_.name -ieq "ffmpeg-master-latest-win64-gpl.zip"
    } | Select-Object -First 1
    if ($null -eq $ffmpegAsset) { throw "The Windows x64 GPL FFmpeg archive was not found." }
    $ffmpegZip = Join-Path $downloads "ffmpeg.zip"
    Download-GitHubAsset -Asset $ffmpegAsset -Destination $ffmpegZip
    $ffmpegExtract = Join-Path $extract "ffmpeg"
    Expand-Archive -LiteralPath $ffmpegZip -DestinationPath $ffmpegExtract -Force
    Copy-Item -LiteralPath (Find-ZipTool -Directory $ffmpegExtract -Name "ffmpeg.exe") -Destination (Join-Path $portableBin "ffmpeg.exe") -Force
    Copy-Item -LiteralPath (Find-ZipTool -Directory $ffmpegExtract -Name "ffprobe.exe") -Destination (Join-Path $portableBin "ffprobe.exe") -Force

    $denoRelease = Invoke-RestMethod -Headers $headers -Uri "https://api.github.com/repos/denoland/deno/releases/latest"
    $denoAsset = $denoRelease.assets | Where-Object {
      $_.name -ieq "deno-x86_64-pc-windows-msvc.zip"
    } | Select-Object -First 1
    if ($null -eq $denoAsset) { throw "The Windows x64 Deno archive was not found." }
    $denoZip = Join-Path $downloads "deno.zip"
    Download-GitHubAsset -Asset $denoAsset -Destination $denoZip
    $denoExtract = Join-Path $extract "deno"
    Expand-Archive -LiteralPath $denoZip -DestinationPath $denoExtract -Force
    Copy-Item -LiteralPath (Find-ZipTool -Directory $denoExtract -Name "deno.exe") -Destination (Join-Path $portableBin "deno.exe") -Force
  } finally {
    if (Test-Path -LiteralPath $downloads) {
      Remove-Item -LiteralPath $downloads -Recurse -Force
    }
  }
}

if ($DownloadDependencies) {
  Download-GitHubDependencies
}

Write-Host "Portable directory created: $out"
if ($DownloadDependencies) {
  Write-Host "Included yt-dlp.exe, ffmpeg.exe, ffprobe.exe and deno.exe from GitHub Releases."
} else {
  Write-Host "Place yt-dlp.exe, ffmpeg.exe, ffprobe.exe and optional deno.exe in $out\bin"
}
