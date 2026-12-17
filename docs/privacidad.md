# Privacidad y almacenamiento

## Qué sale de tu Mac

El audio y las transcripciones se procesan en tu Mac, y la app no tiene telemetría. Los nombres sugeridos también: los hace el modelo de
lenguaje de macOS en tu Mac, sin usar la nube de Apple. Solo usa internet cuando tú:

| Acción | Con quién conecta |
|---|---|
| Descargas o buscas un modelo | Hugging Face |
| Buscas un podcast | El directorio de Apple y el servidor del podcast |
| Añades una skin o un tema desde un enlace | El sitio que indiques, como GitHub |
| Descargas un idioma de traducción | Apple, a través de macOS |

Con el plugin de [Obsidian](integraciones/obsidian.md#privacidad), el texto de las llamadas que resumas va al proveedor del agente que elijas.

**Excepción importante:** si conectas un LLM en la nube por [MCP](integraciones/mcp.md), como Claude, lo que lea de tus
transcripciones va a su proveedor.

## Qué se guarda

En `~/Library/Application Support/Transcriber` (en Windows, `%APPDATA%\Transcriber`):

| Elemento | Contenido |
|---|---|
| `models/` | Modelos, salvo que elijas otra carpeta |
| `models.json` | La carpeta elegida y los modelos que añadiste |
| `history/` | Transcripciones y grabaciones (`.json`, `.txt`, `.wav`), y tus carpetas (`folders.json`) |
| `podcasts/` | Episodios descargados |
| `voices.json` | Voces con nombre |
| `themes/`, `skins/` | Temas y skins que añadas o crees |
| `settings.json` | Ajustes |
| `api-key` | Clave de la API; solo la puede leer tu usuario |
| `in-use` | Vacío. En Windows, evita abrir la app dos veces |

Nada de esto se cifra aparte: lo protege tu cuenta de macOS y FileVault, si lo usas.

## Lo que suena en otras apps

Con «App o sistema» se graba solo la app elegida. En Windows, si la app no entrega su sonido, como Teams, se graba la salida
por donde suena: también otras apps y los avisos que suenen ahí mientras tanto. Ver [Windows](windows.md#transcribir-una-reunión-de-teams).

## Tu micrófono

Se escucha cuando grabas con la fuente «Micrófono» y, al grabar una app o una pestaña, solo mientras esa app lo usa, como en una llamada.
Siempre se ve en la barra de grabación y en el indicador de macOS o de Windows. Se puede desactivar en Ajustes › General.

## Quién puede entrar

La app solo escucha en tu propia Mac (`127.0.0.1`):

- **Puerto 47815, la página para compartir una pestaña:** se abre al usarla y pide una clave de un solo uso. Solo muestra lo que se
  transcribe desde ella.
- **Puerto 47813, la extensión de Chrome:** solo si la usas. Acepta únicamente a la extensión, con su código.
- **Puerto 47814, API y MCP:** apagado por defecto. Exige la clave y rechaza las peticiones de páginas web.

Ningún programa puede empezar a grabar por la API sin que lo aceptes en pantalla.

## Borrarlo todo

Sal de la app y borra la carpeta anterior. Si elegiste otra carpeta de modelos, bórrala también.
