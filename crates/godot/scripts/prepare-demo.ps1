# Shared by the interactive launcher and the regression tests.
param([string]$GodotExe, [switch]$Release)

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
    $build = if ($Release) { 'release' } else { 'debug' }
    $profile = if ($Release) { 'release' } else { 'dev' }
    cargo build --locked -p moyu_godot --profile $profile
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    $addon = "$demo/addons/moyu"
    New-Item -ItemType Directory -Force -Path "$addon/bin", "$demo/.godot" | Out-Null
    Copy-Item "target/$build/moyu_godot.dll" "$addon/bin/moyu.windows.x86_64.dll" -Force
    Copy-Item 'LICENSE.txt' $addon -Force
    $fonts = 'packages/gallery/assets/fonts'
    $demoFonts = "$demo/moyu-project/assets/fonts"
    New-Item -ItemType Directory -Force -Path $demoFonts | Out-Null
    Copy-Item "$fonts/SourceHanSansCN-VF.otf", "$fonts/LICENSE-SourceHanSans.txt" $demoFonts -Force
    # Direct scene launches bypass the editor's initial extension scan.
    Set-Content "$demo/.godot/extension_list.cfg" 'res://addons/moyu/moyu.gdextension'
} finally {
    Pop-Location
}
$godotArgs = @('--path', $demo, '--rendering-method', 'forward_plus', '--rendering-driver', 'vulkan')
