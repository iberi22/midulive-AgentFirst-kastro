# Agentes con OpenCode Go — Kastro (Agent-First)

Configuración lista para que tus agentes de IA (OpenCode con suscripción **OpenCode Go**) instalen, auto-configuren y operen Kastro al 100% en este PC. **Sin MCP**: todo es CLI del binario (`--json`) + IPC en vivo + scripts en `scripts/agent/`.

## Puesta en marcha (una vez)

1. Inicia sesión en OpenCode Go en OpenCode CLI: `opencode auth login` → selecciona **OpenCode Go**.
2. Copia `agents/opencode-go/opencode.json` a la raíz del repo (o a `~/.config/opencode/opencode.json` para uso global).
3. Modelos por rol:
   - **Ejecutor** (subagentes, tareas repetitivas): `opencode-go/muse-ember-1.1-free`.
   - **Planificador** (decisiones, supervisión): elige un modelo mayor en `opencode models opencode-go`.

## Flujo de operación del agente

1. Descubrir contrato exacto: `.\scripts\agent\canvas.ps1 schema` (o `kastro.exe schema --json`).
2. Estado actual: `.\scripts\agent\status.ps1`.
3. Auto-configuración desde OBS: `.\scripts\agent\configure-from-obs.ps1` (dry-run por defecto; `-Apply` para guardar).
4. Parametrizar el lienzo en vivo (horizontal o `--canvas vertical`):
   - `.\scripts\agent\canvas.ps1 scene set "Principal"`
   - `.\scripts\agent\canvas.ps1 source transform Camera --preset pip_br --opacity 1`
   - `.\scripts\agent\canvas.ps1 source effects Camera --mask rounded --radius 28 --border-width 3 --shadow true`
   - `.\scripts\agent\canvas.ps1 source props Banner --text "En vivo con Kastro"`
   - `.\scripts\agent\canvas.ps1 source patch Banner --patch-json '{"opacity":0.9}'`
5. Validar antes de emitir: `.\scripts\agent\canvas.ps1 preflight`.
6. Emitir y esperar conexión: `.\scripts\agent\start-stream.ps1 -WaitSeconds 30`.
7. Revisar logs si algo falla: `.\scripts\agent\logs.ps1 -Lines 100`.
8. Parar emisión: `.\scripts\agent\stop-stream.ps1` (recuerda que Kastro bloquea el cierre de ventana mientras está transmitiendo).

## Reglas duras para el agente

- **Jamás** imprimir, loguear ni versionar claves de streaming ni tokens: `--key` está prohibido; usa únicamente `--key-env <VAR>` o `--key-stdin`.
- Un solo proceso dueño del motor: si la GUI está abierta, los comandos CLI hablan con ella por IPC en vivo y reflejan los cambios al instante en el lienzo.
- Compilación solo en GitHub Actions (ver `AGENTS.md`): nada de `cargo build` en esta máquina.
