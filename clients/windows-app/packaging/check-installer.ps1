<#
.SYNOPSIS
  Install the Freefall app silently for this user, check it, and remove it.

.DESCRIPTION
  Used by CI on a Windows runner, and safe to run on a test PC. It checks that
  the installer puts the app and the brain in place, that the bundled Python
  imports the brain and the speech engine, that the app starts and stays up,
  and that the uninstaller removes everything it installed.
#>
param(
  [Parameter(Mandatory)] [string] $Setup
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Dir = Join-Path $env:LOCALAPPDATA "Freefall"
if (Test-Path -LiteralPath $Dir) { throw "$Dir already exists: remove Freefall before this check" }

Write-Host "install"
$P = Start-Process -FilePath $Setup -ArgumentList "/S" -Wait -PassThru
if ($P.ExitCode -ne 0) { throw "the installer exited with $($P.ExitCode)" }

try {
  $Exe = @(Get-ChildItem -LiteralPath $Dir -Filter "*.exe" | Where-Object { $_.Name -notmatch "^uninstall" })
  if ($Exe.Count -ne 1) { throw "expected the app exe in $Dir, found $($Exe.Count): $($Exe.Name -join ', ')" }
  $Python = Join-Path $Dir "brain\python\python.exe"
  if (-not (Test-Path -LiteralPath $Python)) { throw "the brain is not installed: $Python" }

  Write-Host "brain and speech engine import"
  & $Python -I -B -c "import freefall, onnxruntime, onnx_asr, numpy; print('imports ok')"
  if ($LASTEXITCODE -ne 0) { throw "the installed brain does not import" }
  # The brain's own CLI, as the app calls it: it must not say the runtime is missing.
  $Status = (& $Python -I -B -m freefall.cli speech-model status) -join "`n"
  Write-Host $Status
  if ($Status -match "needs-runtime|unavailable") { throw "on-device speech is not available in the installed brain: $Status" }

  Write-Host "the app starts and stays up"
  $App = Start-Process -FilePath $Exe[0].FullName -ArgumentList "--background" -PassThru
  Start-Sleep -Seconds 10
  if ($App.HasExited) { throw "the app exited at once with code $($App.ExitCode)" }
  Stop-Process -Id $App.Id -Force
} finally {
  Write-Host "uninstall"
  $Un = Join-Path $Dir "uninstall.exe"
  if (Test-Path -LiteralPath $Un) { Start-Process -FilePath $Un -ArgumentList "/S" -Wait | Out-Null }
}

$Deadline = (Get-Date).AddSeconds(60)
while ((Test-Path -LiteralPath (Join-Path $Dir "brain")) -and (Get-Date) -lt $Deadline) { Start-Sleep -Seconds 2 }
if (Test-Path -LiteralPath (Join-Path $Dir "brain")) { throw "the uninstaller left the brain in $Dir" }
Write-Host "installer check passed"
