# Transcriber

App nativa de macOS, en Rust, que transcribe en la propia Mac. También funciona en Windows: lo que cambia está en
[docs/windows.md](docs/windows.md). Las partes del código están en
[docs/desarrollo/arquitectura.md](docs/desarrollo/arquitectura.md).

## Documentación: siempre al día

**Todo cambio de funcionalidad actualiza su documentación en el mismo commit.** Vale para lo nuevo, lo que cambia y lo que se quita.
Un cambio sin su documentación no está terminado.

| Si cambia… | Actualiza |
|---|---|
| Lo que se ve o se hace en la app | La guía de `docs/uso/` y, si es un atajo, `docs/uso/atajos.md` |
| La API o el MCP | `docs/integraciones/api.md` y `mcp.md`, y las descripciones de `crates/api/src/tools.rs` y `ops.rs`, que son lo que lee el LLM |
| La captura en el navegador | `docs/integraciones/chrome.md` |
| El plugin de Obsidian, o algo de la API que use | `docs/integraciones/obsidian.md` |
| Los enlaces `transcriber://` | `docs/integraciones/enlaces.md` |
| Los modelos | `docs/modelos.md` |
| El formato de skins | `docs/skins.md` y `docs/skin.schema.json` |
| Qué se graba, se guarda o sale de la Mac, o un permiso | `docs/privacidad.md` y `docs/uso/primeros-pasos.md` |
| Un error o un límite que alguien puede encontrarse | `docs/problemas.md` |
| Una función principal | La lista de `README.md` |
| Las partes del código, los tests o la compilación | `docs/desarrollo/` |

Antes de terminar, busca en `docs/` y `README.md` lo que el cambio haya dejado desactualizado, no solo lo que falte.

## Tests: siempre con TDD

Es obligatorio: [.claude/rules/tdd.md](.claude/rules/tdd.md).

## Al terminar: limpiar

Borra los archivos temporales y de compilación que ya no hagan falta: [.claude/rules/limpieza.md](.claude/rules/limpieza.md).

## Comandos

```sh
cargo test --workspace
node --test crates/web/tests/*.test.mjs
(cd obsidian && npm ci && npm run check && npm test)
cargo clippy --workspace --all-targets
cargo fmt --check
scripts/bundle.sh            # deja la app en dist/Transcriber.app
scripts/obsidian.sh          # deja el plugin en dist/transcriber-obsidian.zip
```
