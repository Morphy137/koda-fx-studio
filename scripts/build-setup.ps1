<#
.SYNOPSIS
  Builds the Koda FX installers: the plain NSIS installer and the branded "Koda FX Setup".

.DESCRIPTION
  0. scripts/generate-licences.mjs  -> the third-party licence file bundled with the app
     (needs `cargo install --locked cargo-about --features cli` and `npm ci` in app/)
  1. `npm run tauri build` in app/  -> target/release/bundle/nsis/Koda FX_<v>_x64-setup.exe
  2. `npm run build:setup` in app/  -> app/build-setup (the wizard's UI)
  3. cargo build of tools/setup (profile `release-setup`) with the NSIS installer embedded
     -> target/release/bundle/setup/Koda FX Setup <v>.exe

.PARAMETER SkipApp
  Reuse the NSIS installer already in target/release/bundle/nsis (the app build takes ~28 min
  from scratch).

.EXAMPLE
  ./scripts/build-setup.ps1
  ./scripts/build-setup.ps1 -SkipApp
#>
param([switch]$SkipApp)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$app = Join-Path $root "app"
$version = (Get-Content (Join-Path $app "src-tauri/tauri.conf.json") -Raw | ConvertFrom-Json).version

# The three places that carry the version must agree (see "Versioning and releases" in AGENTS.md).
$cargoManifest = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($cargoManifest -notmatch '(?ms)^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"') {
  throw "No [workspace.package] version in Cargo.toml"
}
$cargoVersion = $Matches[1]
$packageVersion = (Get-Content (Join-Path $app "package.json") -Raw | ConvertFrom-Json).version
if ($cargoVersion -ne $version -or $packageVersion -ne $version) {
  throw "Version mismatch: Cargo.toml $cargoVersion, tauri.conf.json $version, app/package.json $packageVersion"
}

$nsis = Join-Path $root "target/release/bundle/nsis/Koda FX_${version}_x64-setup.exe"
$appExe = Join-Path $root "target/release/koda-fx.exe"
$outDir = Join-Path $root "target/release/bundle/setup"
$output = Join-Path $outDir "Koda FX Setup $version.exe"

function Invoke-Step([string]$name, [scriptblock]$command) {
  Write-Host "==> $name" -ForegroundColor Cyan
  & $command
  if ($LASTEXITCODE -ne 0) { throw "$name failed (exit code $LASTEXITCODE)" }
}

Push-Location $app
try {
  if (-not $SkipApp) {
    Invoke-Step "Third-party licences" { node (Join-Path $root "scripts/generate-licences.mjs") }
    Invoke-Step "Koda FX NSIS installer" { npm run tauri build -- --config src-tauri/tauri.licences.conf.json }
  }
  if (-not (Test-Path -LiteralPath $nsis)) { throw "NSIS installer not found: $nsis" }
  Invoke-Step "Setup UI" { npm run build:setup }
} finally {
  Pop-Location
}

$env:KODA_SETUP_PAYLOAD = $nsis
$env:KODA_SETUP_APP_EXE = $appExe
try {
  Push-Location $root
  Invoke-Step "Koda FX Setup" { cargo build --profile release-setup -p koda-fx-setup --features custom-protocol }
} finally {
  Pop-Location
  Remove-Item Env:KODA_SETUP_PAYLOAD, Env:KODA_SETUP_APP_EXE -ErrorAction SilentlyContinue
}

New-Item -ItemType Directory -Force -Path $outDir | Out-Null
Copy-Item -LiteralPath (Join-Path $root "target/release-setup/koda-fx-setup.exe") -Destination $output -Force

$mib = { param($path) "{0:N2} MiB" -f ((Get-Item -LiteralPath $path).Length / 1MB) }
Write-Host ""
Write-Host "NSIS installer : $nsis ($(& $mib $nsis))" -ForegroundColor Green
Write-Host "Koda FX Setup  : $output ($(& $mib $output))" -ForegroundColor Green
