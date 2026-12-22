param(
    [int]$Lines = 80
)

. "$PSScriptRoot\_common.ps1"
Invoke-KastroJson -CliArgs @('logs', 'tail', '--lines', "$Lines")
