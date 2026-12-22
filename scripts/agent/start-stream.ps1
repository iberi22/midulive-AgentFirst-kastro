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
while ($true) {
    $status = Invoke-Kastro -Bin $bin -CliArgs @('status', '--json')
    # Una respuesta que llega pasado el plazo no cuenta como éxito.
    $left = ($deadline - (Get-Date)).TotalMilliseconds
    if ($status.Code -eq 0) {
        $last = $status.Text
        $dests = ($last | ConvertFrom-Json).data.engine.destinations
        if ($left -ge 0 -and @($dests | Where-Object { $_.state -eq 'live' }).Count -gt 0) {
            Exit-Kastro -Text $last -Code 0
        }
    }
    if ($left -le 0) { break }
    Start-Sleep -Milliseconds ([int][Math]::Min(2000, [Math]::Max(1, $left)))
}
Exit-Kastro -Text $last -Code 124
