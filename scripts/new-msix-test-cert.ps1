<#
.SYNOPSIS
  Creates a self-signed code-signing certificate to sideload a locally built Koda FX .msix.

.DESCRIPTION
  FOR LOCAL PACKAGE TESTING ONLY. Never use it for drivers, never ship it, never upload a
  package signed with it (the Microsoft Store signs uploaded packages itself).

  The certificate's subject must equal the Publisher in packaging/msix/identity.json, so it is
  read from there. Output, under target/msix-test-cert/ (ignored by Git):
    KodaFX-LocalTest.pfx  private key, to pass to build-msix.ps1 -CertificatePath
    KodaFX-LocalTest.cer  public certificate, to trust on this machine before installing

  Trusting the certificate (once, elevated PowerShell):
    Import-Certificate -FilePath target/msix-test-cert/KodaFX-LocalTest.cer `
      -CertStoreLocation Cert:\LocalMachine\TrustedPeople

  Removing it after testing (elevated PowerShell), see docs/microsoft-store.md:
    Get-ChildItem Cert:\LocalMachine\TrustedPeople, Cert:\CurrentUser\My |
      Where-Object FriendlyName -eq "Koda FX MSIX local test" | Remove-Item

.PARAMETER Password
  Password for the .pfx (optional; the file stays under target/).
#>
param([string]$Password)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$identity = Get-Content -LiteralPath (Join-Path $root "packaging/msix/identity.json") -Raw | ConvertFrom-Json
$outDir = Join-Path $root "target/msix-test-cert"
$friendlyName = "Koda FX MSIX local test"

New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$cert = New-SelfSignedCertificate `
  -Type Custom `
  -Subject $identity.publisher `
  -KeyUsage DigitalSignature `
  -FriendlyName $friendlyName `
  -CertStoreLocation "Cert:\CurrentUser\My" `
  -NotAfter (Get-Date).AddMonths(6) `
  -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")

$pfx = Join-Path $outDir "KodaFX-LocalTest.pfx"
$cer = Join-Path $outDir "KodaFX-LocalTest.cer"
$securePassword = if ($Password) {
  ConvertTo-SecureString -String $Password -AsPlainText -Force
} else {
  [System.Security.SecureString]::new()
}
Export-PfxCertificate -Cert $cert -FilePath $pfx -Password $securePassword | Out-Null
Export-Certificate -Cert $cert -FilePath $cer | Out-Null

Write-Host "Certificate : $($cert.Subject) ($($cert.Thumbprint))" -ForegroundColor Green
Write-Host "PFX         : $pfx" -ForegroundColor Green
Write-Host "CER         : $cer (import into LocalMachine\TrustedPeople to install the test package)" -ForegroundColor Green
