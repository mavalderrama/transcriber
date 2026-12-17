# Compilar y firmar

Para Windows, mira [Windows](../windows.md#compilar).

## Requisitos

- macOS 26 o posterior, en un Mac con Apple Silicon.
- Command Line Tools (`xcode-select --install`). No hace falta Xcode.
- `brew install rustup cmake`. La versión de Rust está fijada en `rust-toolchain.toml`.

Si `cargo` no aparece, añade `$(brew --prefix rustup)/bin` al `PATH`.

## Paquete

```sh
scripts/bundle.sh      # dist/Transcriber.app
```

Incluye la app, el programa `transcriber-mcp` y la extensión de Chrome. La primera compilación tarda varios minutos, y `target/`
puede pasar de 20 GB; se vacía con `cargo clean`.

## Firma

Sin certificado se firma ad hoc, y macOS vuelve a pedir los permisos cada vez que la app cambia. Para evitarlo:

1. En Acceso a Llaveros, abre Asistente para Certificados › Crear un certificado.
2. Elige «Autofirmado (raíz)» y el tipo «Firma de código».
3. Compila con su nombre: `TRANSCRIBER_IDENTITY="Mi certificado" scripts/bundle.sh`.

Para repartir la app a otras personas haría falta una cuenta de Apple Developer y notarizarla; el script no lo hace.

## Variables de entorno

| Variable | Para qué |
|---|---|
| `TRANSCRIBER_HOME` | Otra carpeta de datos. Útil para probar sin tocar la tuya |
| `TRANSCRIBER_LANG` | Forzar el idioma de la interfaz: `es` o `en` |
| `TRANSCRIBER_API_PORT` | El puerto de la API, para la app, `transcriber-mcp` y el plugin de Obsidian |
| `TRANSCRIBER_IDENTITY` | El certificado con el que firma `bundle.sh` |

Las de capturas están en [Pruebas](pruebas.md#capturas-de-la-interfaz).

## Actualizar el catálogo de modelos

Al subir la versión de `transcribe-cpp`, cambia también `ENGINE` en `scripts/catalog.py` y ejecútalo. Regenera
`crates/engine/assets/catalog.json` y la tabla de [Modelos](../modelos.md); con `--docs`, solo la tabla.
