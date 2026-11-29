<#
  Packages the ByteRush browser extension for the stores.

    powershell -ExecutionPolicy Bypass -File scripts\package-extension.ps1

  Output (in dist\):
    byterush-extension-chrome-<version>.zip    Chrome Web Store / Edge Add-ons
    byterush-extension-firefox-<version>.zip   addons.mozilla.org

  The source manifest is the Chromium one (service worker), so the unpacked folder loads in
  Chrome, Edge and Helium without warnings. The Firefox package gets background scripts
  instead; load that zip for Firefox.
#>
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root "extension"
$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Force $dist | Out-Null

# Files shipped in the package; anything else in the folder is left out.
$files = @(
  "background.js", "shared.js", "popup.html", "popup.js", "options.html", "options.js", "style.css",
  "icons/icon-16.png", "icons/icon-32.png", "icons/icon-48.png", "icons/icon-128.png"
)
foreach ($f in $files) {
  if (-not (Test-Path (Join-Path $src $f))) { throw "Missing extension file: $f" }
}

$manifestText = [System.IO.File]::ReadAllText((Join-Path $src "manifest.json"))
$version = ($manifestText | ConvertFrom-Json).version

function New-Package([string]$target, [string]$manifestJson) {
  $zipPath = Join-Path $dist "byterush-extension-$target-$version.zip"
  if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
  $zip = [System.IO.Compression.ZipFile]::Open($zipPath, [System.IO.Compression.ZipArchiveMode]::Create)
  try {
    # Forward slashes in entry names: the stores reject backslash paths.
    $entry = $zip.CreateEntry("manifest.json", [System.IO.Compression.CompressionLevel]::Optimal)
    $w = New-Object System.IO.StreamWriter($entry.Open(), (New-Object System.Text.UTF8Encoding($false)))
    $w.Write($manifestJson); $w.Dispose()
    foreach ($f in $files) {
      [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
        $zip, (Join-Path $src $f), $f, [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
    }
  } finally {
    $zip.Dispose()
  }
  Get-Item $zipPath
}

# Chrome / Edge: service worker only, no Firefox-specific keys.
$chrome = $manifestText | ConvertFrom-Json
$chrome.background = [ordered]@{ service_worker = "background.js" }
$chrome.PSObject.Properties.Remove("browser_specific_settings")
New-Package "chrome" ($chrome | ConvertTo-Json -Depth 10)

# Firefox: background scripts (event page) plus the add-on id and data-collection declaration.
$firefox = $manifestText | ConvertFrom-Json
$firefox.background = [ordered]@{ scripts = @("shared.js", "background.js") }
$firefox.browser_specific_settings.gecko | Add-Member -NotePropertyName data_collection_permissions `
  -NotePropertyValue ([ordered]@{ required = @("none") }) -Force
New-Package "firefox" ($firefox | ConvertTo-Json -Depth 10)
