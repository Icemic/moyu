# Shared by the interactive launcher and the regression tests.
param([string]$GodotExe)

$ErrorActionPreference = 'Stop'
$godot = Split-Path -Parent $PSScriptRoot
$demo = Join-Path $godot 'demo'
if (!$GodotExe) {
    $GodotExe = Get-ChildItem "$godot/tools/godot/Godot*.exe" |
        Sort-Object { $_.Name -notlike '*_console.exe' } |
        Select-Object -First 1 -ExpandProperty FullName
}
if (!$GodotExe -or !(Test-Path -LiteralPath $GodotExe -PathType Leaf)) {
    throw 'Pass -GodotExe or put official Godot 4.7.2 win64 in crates/godot/tools/godot/.'
}
$GodotExe = (Resolve-Path -LiteralPath $GodotExe).Path

Push-Location "$godot/../.."
try {
    cargo build --locked -p moyu_godot
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    New-Item -ItemType Directory -Force -Path "$demo/bin", "$demo/.godot" | Out-Null
    Copy-Item 'target/debug/moyu_godot.dll' "$demo/bin/" -Force
    # Godot loads extensions from this list without an editor import pass.
    Set-Content "$demo/.godot/extension_list.cfg" 'res://moyu_godot.gdextension'
} finally {
    Pop-Location
}
$godotArgs = @('--path', $demo, '--rendering-method', 'forward_plus', '--rendering-driver', 'vulkan')
