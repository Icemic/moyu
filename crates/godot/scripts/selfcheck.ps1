# Run each bundled scene in a fresh Godot process (one Moyu runtime per process).
[CmdletBinding()]
param(
    [string]$GodotExe,
    [switch]$GpuValidation,
    [ValidateRange(1, 600)][int]$TimeoutSeconds = 30
)

. "$PSScriptRoot/prepare-demo.ps1" -GodotExe $GodotExe
$godotArgs += @('--script', "$PSScriptRoot/selfcheck.gd")
if ($GpuValidation) { $godotArgs += '--gpu-validation' }

foreach ($scene in 'vn_2d', 'vn_3d') {
    $log = "$demo/.godot/$scene-selfcheck.log"
    $start = [System.Diagnostics.ProcessStartInfo]::new($GodotExe)
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    foreach ($arg in $godotArgs + @('--', $scene)) { $start.ArgumentList.Add($arg) }
    if ($GpuValidation) { $start.Environment['VK_KHRONOS_VALIDATION_VALIDATE_SYNC'] = 'true' }

    # Drain both pipes during the run, including validation output during shutdown.
    $process = [System.Diagnostics.Process]::Start($start)
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    $timeout = !$process.WaitForExit($TimeoutSeconds * 1000)
    if ($timeout) { $process.Kill($true); $process.WaitForExit() }
    $text = $stdout.Result + "`n" + $stderr.Result
    Set-Content -LiteralPath $log -Value $text
    Write-Host "[selfcheck] $scene exit=$($process.ExitCode) log=$log"
    if ($timeout) { throw "$scene timed out after $TimeoutSeconds seconds" }
    if ($process.ExitCode -ne 0) { Write-Host $text; exit $process.ExitCode }

    # The 2D test deliberately starts a second engine and checks its start_failed signal.
    $errors = $text -split '\r?\n' | Where-Object { $_ -match 'ERROR:|\bERROR\s|panicked|VUID-|SYNC-HAZARD' }
    if ($scene -eq 'vn_2d') {
        $errors = $errors | Where-Object { $_ -notmatch 'ERROR: the moyu engine could not start: this process already runs a moyu engine$' }
    }
    if ($errors) { throw "$scene reported errors:`n$($errors -join "`n")" }
    if ($GpuValidation -and $text -notmatch '- Synchronization') { throw 'Vulkan synchronization validation inactive' }
    if (!$text.Contains('[selfcheck] complete')) { throw "$scene exited before completing the checks" }
    Write-Host "[selfcheck] $scene passed"
}
