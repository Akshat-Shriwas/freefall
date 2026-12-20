"""The Windows desktop app installer: static checks of what it is built from.

Nothing here runs Windows. The installer itself is built, installed, started
and removed on a Windows runner by .github/workflows/windows-app.yml
(clients/windows-app/packaging/check-installer.ps1).
"""

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "clients" / "windows-app"
TAURI = APP / "src-tauri"
PACKAGING = APP / "packaging"


def text(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def test_the_bundle_overlay_ships_the_brain_per_user_with_the_license():
    bundle = json.loads(text(TAURI / "tauri.bundle.conf.json"))["bundle"]
    assert bundle["resources"] == {"brain": "brain"}
    assert bundle["windows"]["nsis"]["installMode"] == "currentUser"  # no administrator rights
    assert (TAURI / bundle["licenseFile"]).resolve() == (ROOT / "LICENSE").resolve()


def test_the_base_config_needs_no_brain_so_dev_builds_and_checks_work():
    base = json.loads(text(TAURI / "tauri.conf.json"))
    assert "resources" not in base["bundle"]


def test_the_app_looks_for_the_brain_where_the_installer_puts_it():
    # The overlay copies brain\ next to the exe; brain.rs starts brain\python\python.exe.
    brain_rs = text(TAURI / "src" / "brain.rs")
    assert '.join("brain").join("python").join("python.exe")' in brain_rs
    assert "-I" in brain_rs and "freefall.cli" in brain_rs


def test_the_build_script_stages_the_locked_brain_and_builds_nsis_with_a_static_runtime():
    script = text(PACKAGING / "build-installer.ps1")
    assert "build-msi.ps1" in script and "-BrainOnly" in script
    assert "--bundles nsis" in script and "-- --locked" in script
    assert "crt-static" in script  # runs without the Visual C++ Redistributable
    # onnxruntime's runtime comes from Microsoft-signed files only.
    assert "msvcp140.dll" in script and "O=Microsoft Corporation" in script
    assert not re.search(r"Invoke-Expression|\biex\b|DownloadString", script)


def test_build_msi_stays_the_same_build_unless_asked_for_the_brain_only():
    script = text(ROOT / "clients" / "windows" / "packaging" / "build-msi.ps1")
    assert "[switch] $BrainOnly" in script
    # The early return sits after the brain's import checks and before the MSI steps.
    assert script.index("local-stt ok") < script.index("if ($BrainOnly) {\n  Write-Host") < script.index(
        'Write-Host "4/4 MSI'
    )
    assert "if (-not $BrainOnly) {" in script  # only the client build is skipped


def test_the_installed_app_is_checked_at_the_per_user_install_dir():
    check = text(PACKAGING / "check-installer.ps1")
    conf = json.loads(text(TAURI / "tauri.conf.json"))
    assert conf["productName"] == "Freefall" and 'Join-Path $env:LOCALAPPDATA "Freefall"' in check
    for needle in ("onnxruntime", "speech-model status", "uninstall.exe", "needs-runtime"):
        assert needle in check


def test_the_workflow_pins_its_actions_reads_only_and_runs_both_scripts():
    wf = text(ROOT / ".github" / "workflows" / "windows-app.yml")
    uses = re.findall(r"uses:\s*(\S+)", wf)
    assert uses and all(re.fullmatch(r".+@[0-9a-f]{40}", u) for u in uses), uses
    assert re.search(r"^permissions:\n  contents: read$", wf, re.M)
    assert "build-installer.ps1" in wf and "check-installer.ps1" in wf
    assert "if-no-files-found: error" in wf


def test_build_outputs_are_not_committed():
    ignore = text(ROOT / ".gitignore")
    for path in ("clients/windows-app/packaging/out/", "clients/windows-app/src-tauri/brain/"):
        assert path in ignore
