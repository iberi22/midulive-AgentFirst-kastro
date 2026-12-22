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

# Entrecomilla un argumento con las reglas de Windows (CommandLineToArgvW). Windows
# PowerShell 5.1 pierde las comillas de un JSON si se lo pasa él mismo al .exe.
function ConvertTo-NativeArgument {
    param([AllowEmptyString()][string]$Value)
    if ($Value -ne '' -and $Value -notmatch '[\s"]') { return $Value }
    $escaped = $Value -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

# Ejecuta kastro.exe, espera a que termine y devuelve su stdout (UTF-8) y su código.
# Con `& kastro.exe` PowerShell no espera: es una app de ventana (windows_subsystem).
# stdin y stderr se heredan, así que `--key-stdin` y los avisos siguen funcionando.
function Invoke-Kastro {
    param([Parameter(Mandatory)][string]$Bin, [Parameter(Mandatory)][AllowEmptyString()][string[]]$CliArgs)
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $Bin
    $start.Arguments = ($CliArgs | ForEach-Object { ConvertTo-NativeArgument $_ }) -join ' '
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = New-Object System.Text.UTF8Encoding $false
    $start.WorkingDirectory = (Get-Location -PSProvider FileSystem).ProviderPath
    $process = [System.Diagnostics.Process]::Start($start)
    $text = $process.StandardOutput.ReadToEnd()
    $process.WaitForExit()
    [pscustomobject]@{ Text = $text.TrimEnd(); Code = $process.ExitCode }
}

# Escribe la respuesta en UTF-8, también cuando stdout está redirigido, y termina.
function Exit-Kastro {
    param([AllowEmptyString()][string]$Text, [int]$Code)
    $previous = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
        if ($Text) { Write-Output $Text }
    } finally {
        [Console]::OutputEncoding = $previous
    }
    exit $Code
}

function Invoke-KastroJson {
    param([Parameter(Mandatory)][AllowEmptyString()][string[]]$CliArgs)
    $allArgs = @($CliArgs)
    if ($allArgs -notcontains '--json') {
        $allArgs += '--json'
    }
    $result = Invoke-Kastro -Bin (Resolve-KastroBin) -CliArgs $allArgs
    Exit-Kastro -Text $result.Text -Code $result.Code
}
