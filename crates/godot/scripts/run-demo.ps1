# Runs the Godot demo of the Moyu engine extension.
#
#   pwsh -File crates/godot/scripts/run-demo.ps1                     # 2D scene, bundled demo project
#   pwsh -File crates/godot/scripts/run-demo.ps1 -Scene vn_3d        # 3D scene (occlusion)
#   pwsh -File crates/godot/scripts/run-demo.ps1 -SelfCheck          # automated checks
#   pwsh -File crates/godot/scripts/run-demo.ps1 -Project http://localhost:6023/index.json
#
# -Project runs another Mollu project: a directory with index.json, or the URL of a
# project's dev server. A dev server URL is the usual way to work on a project — the
# engine follows the same entry as `moyu run`, so saving a file reloads it, no build or
# packaging step in between.
#
# The script builds the extension, copies it into the demo project and starts Godot with
# the Forward+ Vulkan renderer the extension requires.

param(
    [string]$GodotExe = "",
    [string]$Scene = "vn_2d",
    [string]$Project = "",
    [switch]$SelfCheck,
    [switch]$VerboseLog
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
$demo = Join-Path $repo "crates/godot/demo"
Push-Location $repo
try {
    if (-not $GodotExe) {
        $candidates = Get-ChildItem -Path (Join-Path $repo "crates/godot/tools/godot") -Filter "Godot*.exe" -ErrorAction SilentlyContinue
        $probe = ($candidates | Where-Object { $_.Name -like "*_console.exe" } | Select-Object -First 1)
        if (-not $probe) { $probe = $candidates | Select-Object -First 1 }
        if ($probe) { $GodotExe = $probe.FullName }
    }
    if (-not $GodotExe -or -not (Test-Path $GodotExe)) {
        throw "Godot executable not found. Pass -GodotExe <path>, or put official Godot 4.7.2 win64 into crates/godot/tools/godot/."
    }

    Write-Host "[run-demo] building the engine extension ..." -ForegroundColor Cyan
    cargo build -p moyu_godot
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    $bin = Join-Path $demo "bin"
    New-Item -ItemType Directory -Force -Path $bin | Out-Null
    Copy-Item (Join-Path $repo "target/debug/moyu_godot.dll") (Join-Path $bin "moyu_godot.dll") -Force

    # Godot only reads .godot/extension_list.cfg; it does not scan for .gdextension files.
    $cfgDir = Join-Path $demo ".godot"
    New-Item -ItemType Directory -Force -Path $cfgDir | Out-Null
    Set-Content -Path (Join-Path $cfgDir "extension_list.cfg") -Value "res://moyu_godot.gdextension"

    $godotArgs = @(
        "--path", $demo,
        "--rendering-method", "forward_plus",
        "--rendering-driver", "vulkan",
        "res://scenes/$Scene.tscn"
    )
    $userArgs = @()
    if ($SelfCheck) { $userArgs += "--selfcheck" }
    if ($Project) { $userArgs += @("--project", $Project) }
    if ($userArgs.Count -gt 0) { $godotArgs += @("--"); $godotArgs += $userArgs }
    if ($VerboseLog) { $godotArgs += "--verbose" }

    Write-Host "[run-demo] launching Godot ($Scene) ..." -ForegroundColor Cyan
    $log = Join-Path $demo "$Scene-run-log.txt"
    & $GodotExe @godotArgs 2>&1 | Tee-Object -FilePath $log
    Write-Host "[run-demo] finished. Log: $log" -ForegroundColor Green
}
finally {
    Pop-Location
}
