# Wrapper universal para parametrizar cualquier parte del lienzo, escenas,
# fuentes, efectos, transiciones, audio, vídeo, salida o destinos vía `--json`.
# Ejemplo:
#   .\scripts\agent\canvas.ps1 source transform Camera --canvas vertical --preset pip_br
#   .\scripts\agent\canvas.ps1 source effects Camera --mask circle --border-width 4 --shadow true
#   .\scripts\agent\canvas.ps1 schema

. "$PSScriptRoot\_common.ps1"
if ($args.Count -eq 0) {
    Invoke-KastroJson -CliArgs @('schema')
}
Invoke-KastroJson -CliArgs ([string[]]$args)
