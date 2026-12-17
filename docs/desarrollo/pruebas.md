# Pruebas

```sh
cargo test --workspace
node --test crates/web/tests/*.test.mjs
(cd obsidian && npm ci && npm run check && npm test)
cargo clippy --workspace --all-targets
cargo fmt --check
```

## Cómo se trabaja: TDD

Todo feature y todo arreglo empieza por un test que falla; después va el código que lo hace pasar. Si algo no tiene tests, se añaden antes de
cambiarlo. La regla completa está en [`.claude/rules/tdd.md`](../../.claude/rules/tdd.md).

## Qué cubren

| Dónde | Qué prueba |
|---|---|
| `crates/core` | Modo en vivo, cortes, hablantes, maquetación, pausas, exportación, la onda, los nombres sugeridos y las frases repetidas por el eco de una llamada |
| `crates/audio` | Remuestreo, lectura de archivos, reproductor, el servidor de pestañas y las llamadas: cuándo se incluye tu voz, eco y relojes distintos |
| `crates/engine` | Descargas, carpeta de modelos, catálogo, historial, podcasts y la transcripción en curso, con un modelo simulado: los dos lados de una llamada, parar, cancelar y continuar |
| `crates/web/tests` | La página: claves, orígenes, sonido, texto y cierre de sesiones |
| `crates/web/tests/worklet.test.mjs` | Cómo entrega el navegador el sonido de la pestaña, con la página y con la extensión |
| `obsidian/tests` | El plugin: la API, las notas, la importación automática, la cola y los agentes, con programas simulados |
| `crates/api/tests` | El servidor entero: seguridad, rutas y MCP por HTTP y stdio |
| `crates/app/src/{themes,skins}.rs` | Formatos, errores con su línea y archivos hostiles |
| `crates/app/src/ui/theme.rs` | Que todo se lea en todos los temas |
| `crates/app/src/tests.rs` | Clics y teclado sobre una ventana simulada, incluidos el aviso de grabación y tu voz en las llamadas. Los principales se repiten con cada skin |
| `crates/app/src/tests/actions.rs` | Exportar, borrar, reproducir, hablantes, archivos, podcasts y los ajustes, incluidos encender la API, renovar su clave y lo que se copia para conectar |
| `crates/app/src/tests/folders.rs` | Carpetas, arrastrar y nombres sugeridos, con un modelo simulado |
| `crates/app/src/tests/programs.rs` | Lo que hace la app cuando un programa le pide transcribir, seguir o cancelar una tarea, poner nombres o detener una grabación |
| `crates/app/src/translation.rs` | Qué frases se traducen y qué pasa con cada respuesta de macOS |
| `crates/translate/tests` | Traducción y nombres con los modelos reales de macOS; se saltan si no están |
| `crates/audio/src/windows` | En Windows: a qué app pertenece cada proceso (Teams y sus vistas web, Chrome y sus ayudantes), lo que se pide a Windows para escuchar una app, cuándo no entrega nada y por qué salida suena la app, la lectura de archivos y el reproductor |
| `crates/app/src/platform/windows.rs` | En Windows: los textos y atajos, la hora local, el idioma y las fuentes |

Algunas solo se ejecutan si se piden:

| Variable | Qué añade |
|---|---|
| `TRANSCRIBER_SCHEMES=<copia de tinted-theming/schemes>` | Leer y comprobar todos los esquemas publicados |
| `TRANSCRIBER_ONLINE=1` | Descargar temas de GitHub |
| `TRANSCRIBER_TIMES=1` | Medir cuánto tarda en dibujarse una hora de texto |
| `TRANSCRIBER_WRITE=1` | Regenerar `docs/skin.schema.json` |

Ningún test abre el micrófono, graba la Mac, hace sonar nada ni usa tus datos. Por eso **hay que probar a mano**, antes de cada versión:

- Micrófono, una app y todo el sistema.
- Una llamada real, con auriculares y sin ellos: que la barra diga «también tu voz» y que el botón la quite.
- Una pestaña en Chrome, con la página y con la extensión.
- El plugin en Obsidian: importar, resumir, preguntar y conceder o denegar un permiso, con Claude Code y con Hermes.
- Los permisos de macOS, al aceptarlos y al rechazarlos.
- En Windows: una reunión real de Teams (con la app abierta antes y después de empezar), una app que se cierra y se vuelve a
  abrir mientras graba, todo el sistema, el micrófono, la reproducción a otra velocidad y abrir la app desde
  `transcriber-mcp.exe`.
  Que tu voz entre en la llamada y el botón la quite, que abrir la app dos veces muestre la misma ventana, y que transcriba con la
  CPU y con la GPU. Que el zip se abra en un equipo sin herramientas de desarrollo. Que no se ofrezca sugerir un nombre.
  Con Teams, que a los dos segundos de oírse a alguien pase a grabar la salida, por altavoces y por auriculares Bluetooth,
  y que una app que sí entrega su sonido (Chrome con un vídeo) no lo haga.

## Probar sin la interfaz

Los modelos se buscan en `TRANSCRIBER_HOME`, o en tu carpeta de datos si no la defines.

```sh
cargo run --release -p transcriber-engine --example download -- parakeet-ultra/Q8_0
cargo run --release -p transcriber-engine --example transcribe -- parakeet-ultra/Q8_0 audio.m4a ahead gpu es
```

| Ejemplo | Qué hace |
|---|---|
| `engine`: `download` | Descarga o importa un modelo y lo mide |
| `engine`: `transcribe` | Transcribe un archivo, en vivo o de una vez. Necesita también el modelo `voice` |
| `engine`: `folder` | Cambia la carpeta de modelos |
| `engine`: `podcast` | Busca un podcast |
| `engine`: `call` | Transcribe dos archivos como los dos lados de una llamada |
| `audio`: `apps` | Lista las fuentes disponibles |
| `audio`: `tab` | Envía un archivo a la app como si fuera la extensión |

## Capturas de la interfaz

Con la función `snapshot`, la app guarda una imagen de su ventana y se cierra:

```sh
cargo build --release -p transcriber --features snapshot
TRANSCRIBER_HOME=/tmp/prueba TRANSCRIBER_SNAPSHOT=captura.png target/release/transcriber audio.m4a
```

| Variable | Efecto |
|---|---|
| `TRANSCRIBER_OPEN=1` | Abre la transcripción más reciente |
| `TRANSCRIBER_NAME=1` | Pide un nombre para la más reciente, con el modelo real |
| `TRANSCRIBER_SEARCH=texto` | Busca en la biblioteca |
| `TRANSCRIBER_SETTINGS=n` | Captura los ajustes en esa página, contando desde 0 |
| `TRANSCRIBER_SNAPSHOT_EDIT=1` | Con los ajustes en la página 1, abre el editor de la skin en uso |
| `TRANSCRIBER_SNAPSHOT_SIZE=800x520` | Tamaño de la ventana principal |
| `TRANSCRIBER_SNAPSHOT_TALL=1000` | Alto de la ventana de ajustes |
| `TRANSCRIBER_SNAPSHOT_DIALOG` | `podcast`, `delete` o `consent`: abre ese diálogo |
| `TRANSCRIBER_LISTEN=demo` | Muestra una grabación simulada; no escucha nada |
| `TRANSCRIBER_VOICE` | Con la anterior: `heard`, `out` o `denied`, como en una llamada |
| `TRANSCRIBER_INVITE=n` | Escribe n enlaces de la página, para probarla en un navegador |
| `TRANSCRIBER_LISTEN=n` | **Graba de verdad** el sonido del sistema y captura a los n segundos |
| `TRANSCRIBER_LISTEN=tab` | Espera una pestaña y captura al terminar |

`scripts/bundle.sh` compila sin esta función, así que la app final no la incluye.
