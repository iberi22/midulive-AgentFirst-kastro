param(
    [switch]$ConfirmPreflight,
    [int]$WaitSeconds = 0
)

. "$PSScriptRoot\_common.ps1"
$bin = Resolve-KastroBin

$argsList = @('stream', 'start', '--json')
if ($ConfirmPreflight) {
    $argsList += '--confirm-preflight'
}
$result = Invoke-Kastro -Bin $bin -CliArgs $argsList
if ($result.Code -ne 0 -or $WaitSeconds -le 0) {
    Exit-Kastro -Text $result.Text -Code $result.Code
}

# Un solo objeto JSON en stdout: el último estado leído, tanto si llega a `live` como si no.
$last = $result.Text
$deadline = (Get-Date).AddSeconds($WaitSeconds)
while (($left = ($deadline - (Get-Date)).TotalMilliseconds) -gt 0) {
    Start-Sleep -Milliseconds ([int][Math]::Min(2000, [Math]::Max(1, $left)))
    $status = Invoke-Kastro -Bin $bin -CliArgs @('status', '--json')
    if ($status.Code -ne 0) { continue }
    $last = $status.Text
    if ((Get-Date) -gt $deadline) { break }
    $dests = ($last | ConvertFrom-Json).data.engine.destinations
    if (@($dests | Where-Object { $_.state -eq 'live' }).Count -gt 0) {
        Exit-Kastro -Text $last -Code 0
    }
}
Exit-Kastro -Text $last -Code 124
