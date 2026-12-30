# Build and run a demo scene, optionally with a local project or dev server URL.
param(
    [string]$GodotExe,
    [string]$Scene = 'vn_2d',
    [string]$Project,
    [switch]$VerboseLog
)

. "$PSScriptRoot/prepare-demo.ps1" -GodotExe $GodotExe
if ($VerboseLog) { $godotArgs += '--verbose' }
$godotArgs += "res://scenes/$Scene.tscn"
if ($Project) { $godotArgs += @('--', '--project', $Project) }

& $GodotExe @godotArgs 2>&1 | Tee-Object -FilePath "$demo/$Scene-run-log.txt"
exit $LASTEXITCODE
