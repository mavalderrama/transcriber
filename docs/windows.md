# Windows

Transcriber también funciona en Windows 10 (versión 2004 o posterior) y Windows 11, en equipos x64. Es la misma app: las
mismas fuentes, modelos, hablantes, biblioteca, temas, skins, API y MCP.

## Instalar

1. Descarga **[Transcriber-windows.zip](https://github.com/mavalderrama/transcriber/releases/latest/download/Transcriber-windows.zip)** y
   descomprime la carpeta entera donde quieras.
2. Abre `Transcriber.exe`. Windows SmartScreen puede avisar de que la app no está firmada: pulsa «Más información» ›
   «Ejecutar de todas formas».

No hace falta instalar nada más ni dar permisos especiales para capturar otras apps. El zip lleva lo que necesita: no muevas
`Transcriber.exe` fuera de su carpeta.

El procesador tiene que ser x64. El motor elige al abrirse la versión que mejor le va, y usa la tarjeta gráfica si tiene un
controlador con Vulkan. En Ajustes › Modelos se ve qué hay, y se puede elegir la CPU si la GPU da problemas.

Si abres Transcriber cuando ya está abierto, aparece la ventana que ya tenías.

## Transcribir una reunión de Teams

1. Entra en la reunión en la app de Microsoft Teams.
2. En Transcriber, pulsa «Nueva transcripción» (Ctrl+N), elige la fuente **App o sistema** y, en la lista, **Microsoft
   Teams**. Las apps que están sonando aparecen primero.
3. Pulsa «Empezar a grabar» (Ctrl+R). El texto aparece mientras hablan; Teams se sigue oyendo con normalidad.

**También se incluye tu voz**, solo mientras Teams usa el micrófono. Se ve en la barra de grabación, y ahí la puedes quitar. Para
no incluirla nunca, desactiva «Incluir mi voz en las llamadas» en Ajustes › General. Cómo funciona, en
[Llamadas](uso/transcribir.md#llamadas).

Si la barra dice «sin tu voz» aunque no la hayas quitado, Windows no deja usar el micrófono: activa «Permitir que las
aplicaciones de escritorio accedan al micrófono» en Configuración › Privacidad y seguridad › Micrófono.

Funciona igual con cualquier otra app (Zoom, Meet en Chrome, Spotify…). Una app incluye los procesos que lanza, así que el
audio de las vistas web de Teams cuenta como Teams. Si cierras y vuelves a abrir la app mientras grabas, la captura la sigue.

**Si Windows no entrega el sonido de la app, se graba la salida donde suena.** Windows da el sonido de cada app por separado,
pero el de las llamadas de Teams llega prácticamente en silencio. Cuando Windows indica que la app está sonando y en dos segundos no llega
nada, Transcriber pasa a grabar el altavoz o los auriculares por donde suena. Desde ese momento se graba **todo lo que suena
en esa salida**, también otras apps y los avisos. Al elegir la app y en el aviso de grabación de un LLM se
recuerda, pero la barra de grabación todavía no dice cuándo pasa. Si la app cambia de salida, la captura la sigue. Con «Todo el sistema» pasa
lo mismo, y entonces también entra lo que reproduce Transcriber.

## Diferencias con macOS

| | macOS | Windows |
|---|---|---|
| Captura de apps | Core Audio | WASAPI, por proceso; la salida entera si una app, como Teams, no entrega su sonido |
| Archivos | Lo que abra macOS | MP3, AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis, MKV/WebM. **No** Opus: ni las notas de voz de WhatsApp ni muchos WebM |
| GPU | Metal | Vulkan, si el equipo lo tiene; si no, la CPU |
| Traducción | La de Apple | No disponible: el menú no aparece |
| Tu voz en las llamadas | Sí | Sí |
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
- Para la GPU, el [Vulkan SDK](https://vulkan.lunarg.com/). Sin él, la app compila igual y solo usa la CPU.

```powershell
./scripts/bundle.ps1          # dist\Transcriber y dist\Transcriber-windows.zip
./scripts/check-windows.ps1   # que no le falte nada para abrirse en un Windows sin nada instalado
```

La carpeta lleva la app, `transcriber-mcp.exe`, la extensión de Chrome, las bibliotecas del motor y las de Visual C++, y un `LEEME.txt` (`scripts/LEEME.txt`) con los requisitos y cómo abrirla. Para el MCP, usa la ruta de
`transcriber-mcp.exe`; la app la muestra en Ajustes › API y MCP.

El workflow `.github/workflows/ci.yml` comprueba el formato, pasa clippy y las pruebas en Windows y en macOS, y deja el zip de
Windows como artefacto en cada pull request.
