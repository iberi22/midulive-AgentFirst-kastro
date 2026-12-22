param(
    [string]$ProfileName = '',
    [string]$SceneCollection = '',
    [string]$Scene = '',
    [switch]$Apply,
    [switch]$NoSecrets
)

. "$PSScriptRoot\_common.ps1"
$cli = @('import-obs', '--json')
if ($ProfileName) { $cli += @('--profile', $ProfileName) }
if ($SceneCollection) { $cli += @('--scene-collection', $SceneCollection) }
if ($Scene) { $cli += @('--scene', $Scene) }
if ($NoSecrets) { $cli += '--no-secrets' }
if (-not $Apply) { $cli += '--dry-run' }

Invoke-KastroJson -CliArgs $cli
