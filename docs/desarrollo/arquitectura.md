# Arquitectura

## Partes

| Parte | Qué hace |
|---|---|
| `crates/core` | Lógica pura, sin interfaz ni macOS: modo en vivo, cortes, hablantes, maquetación, exportación |
| `crates/audio` | Micrófonos, audio de apps, pestañas, lectura de archivos y reproducción. Lo de Windows, en `src/windows` |
| `crates/engine` | Modelos y su carpeta, reconocimiento, sesiones, historial y podcasts |
| `obsidian` | Plugin de Obsidian, en TypeScript. Usa la API; `agents/` conecta con Claude Code (`stream-json`) y con los que hablan ACP |
| `crates/translate` | Puente en Swift con la traducción de Apple y con el modelo de lenguaje de macOS, que sugiere los nombres |
| `crates/web` | La página para compartir una pestaña: servidor, sesiones y archivos |
| `crates/api` | API HTTP, servidor MCP y el programa `transcriber-mcp` |
| `crates/app` | La ventana, con GPUI. Lo que cambia entre sistemas está en `src/platform` |
| `extension` | La extensión de Chrome |

`core` no depende de ningún otro; `app` depende de todos.

## Del sonido al texto

1. Una fuente de `audio` entrega sonido mono a 16 kHz por un canal.
2. `engine/session.rs` lo transcribe en su propio hilo: `listen` en vivo, `run_ahead` para archivos enteros.
3. `core/live.rs` decide qué trozo transcribir y cuándo confirmarlo; `core/chunker.rs` corta los archivos en silencios.
4. `engine/recogniser.rs` ejecuta el modelo y `engine/words.rs` obtiene las palabras, según los tiempos que dé. La sesión solo conoce el rasgo `Recognise`, así que los tests usan un modelo simulado.
5. `core/speakers.rs` asigna cada frase a una voz.
6. El resultado queda en `Shared`, que la interfaz consulta. La interfaz nunca espera al modelo.

Cada modelo hace una inferencia a la vez, aunque haya varias transcripciones en curso.

### Llamadas

`audio/call.rs` añade el micrófono mientras la app capturada lo usa. Mantiene las dos pistas a la par, aunque sus relojes difieran, y
resta de la del usuario lo que sale por los altavoces (AEC3 de WebRTC, con `sonora`). `session::listen` transcribe cada pista por su
lado con el mismo modelo, y `core/call.rs` las ordena por tiempo y descarta los ecos que queden. Se guarda la mezcla.
Qué app usa el micrófono lo dice Core Audio en macOS, y en Windows sus sesiones de audio.

`engine/device.rs` dice con qué se puede transcribir. En Windows, el motor va en bibliotecas aparte, una por generación de procesadores y
otra para Vulkan, y se cargan las que sirven. `files::claim` evita que dos copias de la app escriban en la misma biblioteca.

## La app

| Archivo | Papel |
|---|---|
| `workspace.rs` | Ventana principal: biblioteca, qué se muestra y qué está en curso |
| `document.rs` | Una transcripción, con su reproductor y su guardado |
| `hub.rs` | Descargar, añadir y cargar modelos, para todas las ventanas |
| `browser.rs` | Abrir la página, darle los colores en uso y recibir sus pestañas |
| `outside.rs` | Lo que piden otros programas, y el aviso de grabación |
| `settings.rs` | Ajustes, compartidos por todas las ventanas |
| `themes.rs` | Leer temas de gpui-kit, Base16 y Base24 |
| `skins.rs` | Leer, crear, empaquetar e instalar skins, y seguir sus carpetas |
| `transcript.rs` | Dibujo del texto |
| `ui/theme.rs` | Lo que resulta del tema y la skin (`Look`): colores, tamaños, espacio y disposición |
| `ui/` | Pantallas. No llevan colores ni tamaños de letra propios |

## El aspecto

`theme::apply` es el único sitio donde se decide. Parte de la base, aplica el tema y los cambios de la skin, y comprueba el contraste de
cada texto (`settle`). Una pantalla nueva debe pedir sus medidas a `theme::space`, `type_size`, `row` y `corner`.

Una skin es solo datos. Se lee entera en memoria con las mismas comprobaciones venga de la carpeta, de un zip o de la propia app.

## La API

Las rutas (`http.rs`) y las herramientas MCP (`tools.rs`) llaman a las mismas funciones de `ops.rs`. Todas las peticiones pasan por
una sola comprobación, `door`. Las lecturas van directas al historial; lo que cambia algo se pide a la app por un canal (`Call`).

## La página del navegador

Un solo WebSocket lleva el sonido hacia la app y el texto hacia la página. El servidor lee la transcripción en curso de `Shared`, igual
que la ventana, y solo envía los párrafos que cambian. Cada sesión ve únicamente lo que empezó.

## Decisiones

- **GPUI en lugar de una webview:** la interfaz se dibuja en la GPU y no es una página web.
- **Dos motores:** transcribe.cpp para reconocer voz y ONNX Runtime para las huellas de voz.
- **Salida con `_exit`:** al cerrar, la app guarda todo y termina sin los manejadores de salida, porque el motor aborta si hay
  modelos cargados.
- **Una función privada de macOS:** `audio/apps.rs` usa `responsibility_get_pid_responsible_for_pid` para saber a qué app
  pertenece cada proceso de audio. No hay equivalente público, y una versión futura de macOS podría cambiarla.
- **Windows no entrega el sonido de todas las apps:** con Teams, el *process loopback* da ruido de ±1, sin la marca de
  silencio. Por debajo de -66 dB (`HUSH`) no cuenta como sonido. `audio/src/windows/apps.rs` mide cada segundo el nivel
  de las sesiones de la app (`IAudioMeterInformation`). Si dos veces seguidas suena sin que llegue nada, pasa al
  *loopback* de la salida donde suena más fuerte, que trae también lo demás que suene ahí.

## De dónde viene

`core` porta a Rust buena parte de Earshot (Apache 2.0). El detalle está en [NOTICE](../../NOTICE).
