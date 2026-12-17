# Windows

Transcriber también funciona en Windows 10 (versión 2004 o posterior) y Windows 11, en equipos x64. Es la misma app: las
mismas fuentes, modelos, hablantes, biblioteca, temas, skins, API y MCP.

## Instalar

1. Descarga `Transcriber-windows.zip` del último build de [Actions](https://github.com/mavalderrama/transcriber/actions/workflows/ci.yml) (o de
   [Releases](https://github.com/mavalderrama/transcriber/releases), si lo hay) y descomprímelo donde quieras.
2. Abre `Transcriber.exe`. Windows SmartScreen puede avisar de que la app no está firmada: pulsa «Más información» ›
   «Ejecutar de todas formas».

No hace falta instalar nada más ni dar permisos especiales para capturar otras apps.

## Transcribir una reunión de Teams

1. Entra en la reunión en la app de Microsoft Teams.
2. En Transcriber, pulsa «Nueva transcripción» (Ctrl+N), elige la fuente **App o sistema** y, en la lista, **Microsoft
   Teams**. Las apps que están sonando aparecen primero.
3. Pulsa «Empezar a grabar» (Ctrl+R). El texto aparece mientras hablan; Teams se sigue oyendo con normalidad.

Así se capta lo que se oye por Teams, es decir, a los demás: tu propia voz no pasa por los altavoces y no aparece. En
macOS, «Incluir mi voz en las llamadas» la añade; en Windows todavía no existe. Si también la quieres, usa la fuente Micrófono
con los altavoces en lugar de auriculares, que capta a todos con algo menos de calidad.

Funciona igual con cualquier otra app (Zoom, Meet en Chrome, Spotify…). Una app incluye los procesos que lanza, así que el
audio de las vistas web de Teams cuenta como Teams. Si cierras y vuelves a abrir la app mientras grabas, la captura la sigue.

## Diferencias con macOS

| | macOS | Windows |
|---|---|---|
| Captura de apps | Core Audio | WASAPI, por proceso |
| Archivos | Lo que abra macOS | MP3, AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis, MKV/WebM. **No** Opus: ni las notas de voz de WhatsApp ni muchos WebM |
| GPU | Metal | Vulkan, si se compila con `FEATURES=vulkan`; si no, la CPU |
| Traducción | La de Apple | No disponible: el menú no aparece |
| Tu voz en las llamadas | Sí | No: el ajuste no aparece y el micrófono no se abre |
| Nombres sugeridos para las grabaciones | Con el modelo de Apple | No: el ajuste no aparece y se quedan con su nombre |
| Enlaces `transcriber://` | Sí | No |
| Atajos | ⌘ | Ctrl (barra lateral Ctrl+B, detalles Ctrl+Shift+I, pantalla completa F11) |
| Datos | `~/Library/Application Support/Transcriber` | `%APPDATA%\Transcriber` |
| Volver al aspecto original | Mantener ⌥ al abrir | Mantener Mayús al abrir |

## Compilar

Necesitas:

- [Rust](https://rustup.rs). La versión está fijada en `rust-toolchain.toml`.
- Visual Studio Build Tools con «Desarrollo para el escritorio con C++».
- [CMake](https://cmake.org/download/).
- Para la GPU, el [Vulkan SDK](https://vulkan.lunarg.com/).

```powershell
./scripts/bundle.ps1                    # dist\Transcriber y dist\Transcriber-windows.zip
$env:FEATURES = "vulkan"; ./scripts/bundle.ps1   # con GPU por Vulkan
```

La carpeta lleva la app, `transcriber-mcp.exe` y la extensión de Chrome. Para el MCP, usa la ruta de
`transcriber-mcp.exe`; la app la muestra en Ajustes › API y MCP.

El workflow `.github/workflows/ci.yml` comprueba el formato, pasa clippy y las pruebas en Windows y en macOS, y deja el zip de
Windows como artefacto en cada pull request.
