<#
.SYNOPSIS
  Builds the Microsoft Store package of Koda FX: an .msix (plus an .msixupload when symbols are
  available) made with the Windows SDK's MakePri and MakeAppx.

.DESCRIPTION
  1. `npm run tauri build -- --no-bundle` in app/  -> target/release/koda-fx.exe (no installer)
  2. Package layout in target/release/msix/layout: the executable, AppxManifest.xml filled from
     packaging/msix/identity.json and tauri.conf.json, Store logos drawn from the app icon, and
     resources.pri (MakePri) so Windows picks the right logo scale.
  3. MakeAppx pack -> target/release/bundle/msix/KodaFX_<version>_x64.msix
  4. If target/release/koda_fx.pdb exists: KodaFX_<version>_x64.msixupload (the .msix plus an
     .appxsym with the symbols, used by Partner Center for crash reports).
  5. With -CertificatePath: SignTool signs the .msix for LOCAL sideload testing only. Packages
     uploaded to the Store are left unsigned: the Store signs them.

  The Store rejects version 0.x: the first number of the package version must not be 0. Bump
  the app version (tauri.conf.json and Cargo.toml) to 1.0.0 or later before a Store upload, or
  pass -Version for a local test.

.PARAMETER SkipApp
  Reuse target/release/koda-fx.exe (an app build takes ~28 min from scratch).

.PARAMETER Version
  Package version as major.minor.patch (the fourth number is always 0, reserved for the Store).
  Defaults to the version in app/src-tauri/tauri.conf.json.

.PARAMETER CertificatePath
  A .pfx made by scripts/new-msix-test-cert.ps1 to sign the package for local testing.

.PARAMETER CertificatePassword
  Password of the .pfx, if it has one.

.EXAMPLE
  ./scripts/build-msix.ps1
  ./scripts/build-msix.ps1 -SkipApp -CertificatePath target/msix-test-cert/KodaFX-LocalTest.pfx
#>
param(
  [switch]$SkipApp,
  [string]$Version,
  [string]$CertificatePath,
  [string]$CertificatePassword
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$app = Join-Path $root "app"
$template = Join-Path $root "packaging/msix/AppxManifest.xml"
$identityFile = Join-Path $root "packaging/msix/identity.json"
$iconFile = Join-Path $app "src-tauri/icons/icon.png"
$appExe = Join-Path $root "target/release/koda-fx.exe"
$appPdb = Join-Path $root "target/release/koda_fx.pdb"
$licences = Join-Path $app "src-tauri/licences/THIRD-PARTY-LICENSES.txt"
$work = Join-Path $root "target/release/msix"
$layout = Join-Path $work "layout"
$outDir = Join-Path $root "target/release/bundle/msix"

function Invoke-Step([string]$name, [scriptblock]$command) {
  Write-Host "==> $name" -ForegroundColor Cyan
  & $command
  if ($LASTEXITCODE -ne 0) { throw "$name failed (exit code $LASTEXITCODE)" }
}

# The newest Windows SDK that has the tool, x64 build.
function Find-SdkTool([string]$name) {
  $kits = Join-Path ${env:ProgramFiles(x86)} "Windows Kits/10/bin"
  $found = Get-ChildItem -Path $kits -Directory -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match '^10\.' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName "x64/$name" } |
    Where-Object { Test-Path -LiteralPath $_ } |
    Select-Object -First 1
  if (-not $found) {
    throw "$name not found. Install the Windows SDK (winget install Microsoft.WindowsSDK.10.0.26100)."
  }
  $found
}

function ConvertTo-XmlText([string]$text) { [System.Security.SecurityElement]::Escape($text) }

# --- Inputs ------------------------------------------------------------------------------------
$config = Get-Content -LiteralPath (Join-Path $app "src-tauri/tauri.conf.json") -Raw | ConvertFrom-Json
$identity = Get-Content -LiteralPath $identityFile -Raw | ConvertFrom-Json
if (-not $Version) { $Version = $config.version }
if ($Version -notmatch '^(\d+)\.(\d+)\.(\d+)$') { throw "Version must be major.minor.patch, got '$Version'." }
foreach ($part in 1..3) {
  if ([int]$Matches[$part] -gt 65535) { throw "Each version number must be at most 65535." }
}
$packageVersion = "$Version.0"
if ([int]$Matches[1] -eq 0) {
  Write-Warning "Version $packageVersion starts with 0: fine for local tests, rejected by the Store."
}
$isLocalIdentity = $identity.identityName -like "*.LocalTest"
if ($isLocalIdentity) {
  Write-Warning "packaging/msix/identity.json still holds the local-test identity; replace it with the Partner Center values before uploading."
}

$makeAppx = Find-SdkTool "makeappx.exe"
$makePri = Find-SdkTool "makepri.exe"

# --- 1. Application ----------------------------------------------------------------------------
if (-not $SkipApp) {
  Push-Location $app
  try {
    Invoke-Step "Third-party licences" { node (Join-Path $root "scripts/generate-licences.mjs") }
    Invoke-Step "Koda FX release build (no installer)" { npm run tauri build -- --no-bundle }
  } finally {
    Pop-Location
  }
}
if (-not (Test-Path -LiteralPath $appExe)) { throw "Application not found: $appExe" }

if (-not (Test-Path -LiteralPath $licences)) {
  Invoke-Step "Third-party licences" { node (Join-Path $root "scripts/generate-licences.mjs") }
}

# --- 2. Layout ---------------------------------------------------------------------------------
Write-Host "==> Package layout" -ForegroundColor Cyan
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
$assets = Join-Path $layout "Assets"
New-Item -ItemType Directory -Force -Path $assets | Out-Null
Copy-Item -LiteralPath $appExe -Destination (Join-Path $layout "koda-fx.exe")
# Licence texts travel with the binary (MIT for Koda FX, notices for its dependencies).
foreach ($notice in "LICENSE", "THIRD_PARTY_NOTICES.md") {
  $path = Join-Path $root $notice
  if (Test-Path -LiteralPath $path) { Copy-Item -LiteralPath $path -Destination $layout }
  else { Write-Warning "$notice not found: the package ships without it." }
}
# The app opens this one from Settings > About.
Copy-Item -LiteralPath $licences -Destination $layout

$tokens = @{
  "{{IDENTITY_NAME}}"          = ConvertTo-XmlText $identity.identityName
  "{{PUBLISHER}}"              = ConvertTo-XmlText $identity.publisher
  "{{PUBLISHER_DISPLAY_NAME}}" = ConvertTo-XmlText $identity.publisherDisplayName
  "{{DISPLAY_NAME}}"           = ConvertTo-XmlText $identity.displayName
  "{{DESCRIPTION}}"            = ConvertTo-XmlText $config.bundle.shortDescription
  "{{VERSION}}"                = $packageVersion
}
$manifest = Get-Content -LiteralPath $template -Raw
foreach ($token in $tokens.Keys) { $manifest = $manifest.Replace($token, $tokens[$token]) }
if ($manifest -match '\{\{[A-Z_]+\}\}') { throw "Unfilled manifest token: $($Matches[0])" }
[System.IO.File]::WriteAllText((Join-Path $layout "AppxManifest.xml"), $manifest, [System.Text.UTF8Encoding]::new($false))

# Logos: the app icon centred on a transparent canvas. `Fill` is the share of the shorter side
# the icon takes (tiles keep a margin, list icons do not). Scales above the 512 px source are
# skipped; Windows scales the nearest one.
Add-Type -AssemblyName System.Drawing
$source = [System.Drawing.Image]::FromFile($iconFile)
function Save-Logo([string]$path, [int]$width, [int]$height, [double]$fill) {
  $bitmap = New-Object System.Drawing.Bitmap $width, $height
  $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
  try {
    $graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $graphics.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $graphics.Clear([System.Drawing.Color]::Transparent)
    $side = [int][math]::Round([math]::Min($width, $height) * $fill)
    $graphics.DrawImage($source, [int](($width - $side) / 2), [int](($height - $side) / 2), $side, $side)
    $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  } finally {
    $graphics.Dispose()
    $bitmap.Dispose()
  }
}
$logos = @(
  @{ Name = "Square44x44Logo"; Width = 44; Height = 44; Fill = 1.0 },
  @{ Name = "Square71x71Logo"; Width = 71; Height = 71; Fill = 0.66 },
  @{ Name = "Square150x150Logo"; Width = 150; Height = 150; Fill = 0.66 },
  @{ Name = "Square310x310Logo"; Width = 310; Height = 310; Fill = 0.66 },
  @{ Name = "Wide310x150Logo"; Width = 310; Height = 150; Fill = 0.66 },
  @{ Name = "StoreLogo"; Width = 50; Height = 50; Fill = 1.0 },
  @{ Name = "SplashScreen"; Width = 620; Height = 300; Fill = 0.66 }
)
try {
  foreach ($logo in $logos) {
    foreach ($scale in 100, 125, 150, 200, 400) {
      $width = [int][math]::Round($logo.Width * $scale / 100)
      $height = [int][math]::Round($logo.Height * $scale / 100)
      if ($scale -gt 100 -and [math]::Min($width, $height) * $logo.Fill -gt $source.Width) { continue }
      Save-Logo (Join-Path $assets "$($logo.Name).scale-$scale.png") $width $height $logo.Fill
    }
  }
  # Taskbar, Start list and File Explorer icons, plated and unplated.
  foreach ($size in 16, 24, 32, 48, 256) {
    foreach ($suffix in "", "_altform-unplated") {
      Save-Logo (Join-Path $assets "Square44x44Logo.targetsize-$size$suffix.png") $size $size 1.0
    }
  }
} finally {
  $source.Dispose()
}

$priConfig = Join-Path $work "priconfig.xml"
Invoke-Step "Resource index (MakePri)" {
  & $makePri createconfig /cf $priConfig /dq en-US /pv 10.0.0 /o | Out-Null
  if ($LASTEXITCODE -ne 0) { return }
  & $makePri new /pr $layout /cf $priConfig /mn (Join-Path $layout "AppxManifest.xml") /of (Join-Path $layout "resources.pri") /o | Out-Null
}

# --- 3. Package --------------------------------------------------------------------------------
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$baseName = "KodaFX_${Version}_x64"
$msix = Join-Path $outDir "$baseName.msix"
Invoke-Step "Package (MakeAppx)" { & $makeAppx pack /d $layout /p $msix /o /h SHA256 | Out-Null }

# --- 4. Upload file with symbols ---------------------------------------------------------------
$upload = $null
if (Test-Path -LiteralPath $appPdb) {
  Write-Host "==> Upload file (.msixupload with symbols)" -ForegroundColor Cyan
  $symbols = Join-Path $work "symbols"
  New-Item -ItemType Directory -Force -Path $symbols | Out-Null
  Copy-Item -LiteralPath $appPdb -Destination (Join-Path $symbols "koda-fx.pdb")
  $appxsym = Join-Path $work "$baseName.appxsym"
  Compress-Archive -Path (Join-Path $symbols "*") -DestinationPath "$appxsym.zip" -Force
  Move-Item -LiteralPath "$appxsym.zip" -Destination $appxsym -Force
  $uploadStage = Join-Path $work "upload"
  New-Item -ItemType Directory -Force -Path $uploadStage | Out-Null
  Copy-Item -LiteralPath $msix, $appxsym -Destination $uploadStage
  $upload = Join-Path $outDir "$baseName.msixupload"
  Compress-Archive -Path (Join-Path $uploadStage "*") -DestinationPath "$upload.zip" -Force
  Move-Item -LiteralPath "$upload.zip" -Destination $upload -Force
}

# --- 5. Local test signature -------------------------------------------------------------------
if ($CertificatePath) {
  $signTool = Find-SdkTool "signtool.exe"
  $signArgs = @("sign", "/fd", "SHA256", "/f", (Resolve-Path -LiteralPath $CertificatePath).Path)
  if ($CertificatePassword) { $signArgs += @("/p", $CertificatePassword) }
  Invoke-Step "Local test signature (SignTool)" { & $signTool @signArgs $msix }
  Write-Warning "The signed .msix is for local testing. Upload the unsigned build (run again without -CertificatePath)."
}

$mib = { param($path) "{0:N2} MiB" -f ((Get-Item -LiteralPath $path).Length / 1MB) }
Write-Host ""
Write-Host "MSIX package : $msix ($(& $mib $msix))" -ForegroundColor Green
if ($upload) { Write-Host "Store upload : $upload ($(& $mib $upload))" -ForegroundColor Green }
Write-Host "Layout       : $layout (Add-AppxPackage -Register for a quick test in Developer Mode)" -ForegroundColor Green
