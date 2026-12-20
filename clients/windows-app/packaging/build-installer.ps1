<#
.SYNOPSIS
  Build the Freefall desktop app installer for Windows (one .exe, no admin rights).

.DESCRIPTION
  1. Stages the brain with the existing locked build (build-msi.ps1 -BrainOnly):
     the python.org embeddable Python (signature and SHA-256 checked) plus the
     hash-locked wheels of scripts\brain-lock-windows.txt, speech engine included.
  2. Adds the Microsoft C++ runtime that the speech engine (onnxruntime) needs,
     so the installed app does not depend on a Visual C++ Redistributable.
  3. Builds the app with the Tauri CLI and wraps it, with the brain next to
     the exe, into a per-user NSIS installer.

  It builds a file. It does not sign, upload or publish anything. The installer
  is not signed: Windows SmartScreen shows "Windows protected your PC" on first
  run (More info, then Run anyway) until it has a code-signing certificate.

.EXAMPLE
  pwsh clients/windows-app/packaging/build-installer.ps1 -HostPython python
#>
param(
  # A full Python 3.13 that runs pip (same minor version as the bundled one).
  [string] $HostPython = "python",
  # Reuse a brain already staged by an earlier run (faster when only the app changed).
  [switch] $SkipBrain
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Here = $PSScriptRoot
$App = (Resolve-Path -LiteralPath (Join-Path $Here "..")).Path
$Root = (Resolve-Path -LiteralPath (Join-Path $App "..\..")).Path
$Tauri = Join-Path $App "src-tauri"
$Out = Join-Path $Here "out"
$Stage = Join-Path $Root "clients\windows\packaging\out\stage"
$BrainSrc = Join-Path $Stage "brain"
$BrainDst = Join-Path $Tauri "brain"

Write-Host "1/4 brain (python and locked wheels)"
if (-not $SkipBrain) {
  & (Join-Path $Root "clients\windows\packaging\build-msi.ps1") -HostPython $HostPython -BrainOnly
}
$PyDir = Join-Path $BrainSrc "python"
if (-not (Test-Path -LiteralPath (Join-Path $PyDir "python.exe"))) { throw "no staged brain at $BrainSrc" }

Write-Host "2/4 Microsoft C++ runtime for the speech engine"
# onnxruntime needs msvcp140.dll, which the embeddable Python does not carry.
# These DLLs are Microsoft's redistributable app-local files; they must be
# Microsoft-signed or the build fails.
$System = Join-Path $env:SystemRoot "System32"
foreach ($Name in @("msvcp140.dll", "msvcp140_1.dll", "msvcp140_2.dll")) {
  $Src = Join-Path $System $Name
  if (-not (Test-Path -LiteralPath $Src)) {
    if ($Name -eq "msvcp140.dll") { throw "$Name is not in ${System}: install the Microsoft Visual C++ Redistributable (x64) on the build machine" }
    continue
  }
  $Sig = Get-AuthenticodeSignature -LiteralPath $Src
  if ($Sig.Status -ne "Valid" -or $Sig.SignerCertificate.Subject -notmatch "O=Microsoft Corporation") {
    throw "$Src is not signed by Microsoft Corporation ($($Sig.Status))"
  }
  Copy-Item -LiteralPath $Src -Destination $PyDir -Force
}
& (Join-Path $PyDir "python.exe") -I -B -c "import freefall, onnxruntime, onnx_asr; print('brain ok, speech engine ok')"
if ($LASTEXITCODE -ne 0) { throw "the staged brain does not import with its runtime" }

Write-Host "3/4 put the brain next to the app"
if (Test-Path -LiteralPath $BrainDst) { Remove-Item -LiteralPath $BrainDst -Recurse -Force }
Copy-Item -LiteralPath $BrainSrc -Destination $BrainDst -Recurse

Write-Host "4/4 installer (NSIS, per user)"
$Conf = Get-Content -Raw -LiteralPath (Join-Path $Tauri "tauri.conf.json") | ConvertFrom-Json
$Version = $Conf.version
# No build-machine paths in the binary (panic messages name the checkout and the
# cargo registry, which holds the user name); static C runtime, so the app runs
# without the Visual C++ Redistributable.
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
$PreviousRustFlags = $env:RUSTFLAGS
Push-Location -LiteralPath $App
try {
  $env:RUSTFLAGS = "--remap-path-prefix=$Root=freefall --remap-path-prefix=$CargoHome=cargo -C target-feature=+crt-static"
  cargo tauri build --ci --bundles nsis --config (Join-Path $Tauri "tauri.bundle.conf.json") -- --locked
  if ($LASTEXITCODE -ne 0) { throw "cargo tauri build failed" }
} finally {
  $env:RUSTFLAGS = $PreviousRustFlags
  Pop-Location
}

$Built = @(Get-ChildItem -LiteralPath (Join-Path $App "target\release\bundle\nsis") -Filter "*-setup.exe")
if ($Built.Count -ne 1) { throw "expected one installer, found $($Built.Count)" }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Setup = Join-Path $Out "Freefall-$Version-x64-setup.exe"
Copy-Item -LiteralPath $Built[0].FullName -Destination $Setup -Force
$Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $Setup).Hash
"$Hash  $(Split-Path -Leaf $Setup)" | Set-Content -Encoding ascii -LiteralPath "$Setup.sha256"
Write-Host "built $Setup ($([math]::Round((Get-Item -LiteralPath $Setup).Length / 1MB)) MB)"
Write-Host "sha256 $Hash"
Write-Host "Not signed and not published. Check it with: pwsh clients/windows-app/packaging/check-installer.ps1 -Setup `"$Setup`""
