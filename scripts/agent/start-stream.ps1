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
$out = & $bin @argsList
$code = $LASTEXITCODE
Write-Output $out
if ($code -ne 0 -or $WaitSeconds -le 0) {
    exit $code
}

$deadline = (Get-Date).AddSeconds($WaitSeconds)
while ((Get-Date) -lt $deadline) {
    Start-Sleep -Seconds 2
    $raw = & $bin status --json
    if ($LASTEXITCODE -ne 0) { continue }
    $st = $raw | ConvertFrom-Json
    $dests = $st.data.engine.destinations
    if ($dests -and ($dests | Where-Object { $_.state -eq 'live' }).Count -gt 0) {
        Write-Output $raw
        exit 0
    }
}
exit 124
