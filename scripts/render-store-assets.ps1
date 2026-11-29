<#
  Renders the store images from store\src\*.html with headless Microsoft Edge.

    powershell -ExecutionPolicy Bypass -File scripts\render-store-assets.ps1

  Output goes to store\assets\. The app and extension captures used by the pages live in
  store\src\captures\; replace them to refresh the screenshots.
#>
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root "store\src"
$out = Join-Path $root "store\assets"
New-Item -ItemType Directory -Force $out | Out-Null

$edge = @(
  "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
  "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw "Microsoft Edge not found" }

# page -> (output file, width, height)
$jobs = @(
  @("1-hero.html", "screenshot-1-hero-1280x800.png", 1280, 800),
  @("2-capture.html", "screenshot-2-capture-1280x800.png", 1280, 800),
  @("3-popup.html", "screenshot-3-popup-1280x800.png", 1280, 800),
  @("4-context-menu.html", "screenshot-4-context-menu-1280x800.png", 1280, 800),
  @("5-privacy.html", "screenshot-5-privacy-1280x800.png", 1280, 800),
  @("promo-small.html", "promo-small-440x280.png", 440, 280),
  @("marquee.html", "promo-marquee-1400x560.png", 1400, 560)
)

foreach ($j in $jobs) {
  $page, $file, $w, $h = $j
  $target = Join-Path $out $file
  if (Test-Path $target) { Remove-Item $target }
  $profile = Join-Path $env:TEMP ("byterush-render-" + [guid]::NewGuid())
  $url = "file:///" + ((Join-Path $src $page) -replace '\\', '/')
  & $edge --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 `
    --user-data-dir="$profile" --virtual-time-budget=3000 --window-size="$w,$h" `
    --screenshot="$target" $url 2>$null
  for ($i = 0; $i -lt 60 -and -not (Test-Path $target); $i++) { Start-Sleep -Milliseconds 250 }
  Start-Sleep -Milliseconds 500
  Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
  if (Test-Path $target) { "rendered $file" } else { "FAILED $file" }
}
