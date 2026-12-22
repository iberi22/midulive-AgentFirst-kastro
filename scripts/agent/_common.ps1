# Helper compartido por los scripts agénticos de Kastro en Windows.
# Resuelve `kastro.exe` en este orden:
#   1. $env:KASTRO_BIN
#   2. %LOCALAPPDATA%\Programs\Kastro\kastro.exe
#   3. Último artefacto descargado en dist\download\**\kastro.exe
#   4. `kastro.exe` en PATH

$ErrorActionPreference = 'Stop'

function Resolve-KastroBin {
    if ($env:KASTRO_BIN -and (Test-Path -LiteralPath $env:KASTRO_BIN)) {
        return $env:KASTRO_BIN
    }
    $installed = Join-Path $env:LOCALAPPDATA 'Programs\Kastro\kastro.exe'
    if (Test-Path -LiteralPath $installed) {
        return $installed
    }
    $repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
    $dlDir = Join-Path $repoRoot 'dist\download'
    if (Test-Path -LiteralPath $dlDir) {
        $found = Get-ChildItem -Path $dlDir -Filter 'kastro.exe' -Recurse -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending |
            Select-Object -First 1
        if ($found) {
            return $found.FullName
        }
    }
    $cmd = Get-Command 'kastro.exe' -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }
    throw 'No se encontró kastro.exe. Instálalo o define $env:KASTRO_BIN.'
}

function Invoke-KastroJson {
    param([Parameter(Mandatory)][string[]]$CliArgs)
    $bin = Resolve-KastroBin
    $allArgs = @($CliArgs)
    if ($allArgs -notcontains '--json') {
        $allArgs += '--json'
    }
    # kastro.exe release es una app de ventana (windows_subsystem): PowerShell solo
    # espera a que termine, y solo rellena $LASTEXITCODE, si su salida va por un pipe.
    # El pipe decodifica el texto, así que se fija UTF-8, que es lo que escribe Kastro.
    $previous = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
        & $bin @allArgs | ForEach-Object { $_ }
        $code = $LASTEXITCODE
    } finally {
        [Console]::OutputEncoding = $previous
    }
    exit $code
}
