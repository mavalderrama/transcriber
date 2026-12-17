# Transcriber

App nativa de macOS y Windows que transcribe en tu equipo, sin enviar el audio a ningún servidor. Está escrita en Rust y basada en
[Earshot](https://github.com/rjwittams/earshot).

- **Fuentes:** micrófono, una app o todo el sistema, una sola pestaña de Chrome, archivos de audio o vídeo y podcasts.
- **Llamadas:** en Slack, Meet o Zoom se transcribe a todos, también a ti, con tu nombre en cada frase tuya.
- **Orden:** carpetas para tus transcripciones, y un nombre sugerido según lo que se dijo en cada llamada.
- **Modelos:** Cohere Transcribe 2, Whisper, Parakeet y otros, en GPU o CPU, en la carpeta que elijas.
- **Resultado:** hablantes con nombre, tiempos por palabra, traducción, subtítulos y búsqueda en todo lo transcrito.
- **Aspecto:** temas y skins que cualquiera puede crear, en formatos que ya usan otras apps.
- **Obsidian:** tus llamadas como notas, resumidas por Claude Code, Hermes o el agente que elijas.
- **Integraciones:** servidor MCP para Claude y otros, y una API para tus scripts.

## Descargar

**[Descargar Transcriber para macOS](https://github.com/mavalderrama/transcriber/releases/latest/download/Transcriber.zip)**
(unos 31 MB). Necesita macOS 26 o posterior y un Mac con Apple Silicon.

1. Abre el zip y mueve `Transcriber.app` a Aplicaciones.
2. Intenta abrirla. macOS la bloqueará porque no está notarizada por Apple.
3. Ve a Ajustes del Sistema › Privacidad y seguridad y pulsa «Abrir igualmente».

Todas las versiones están en [Releases](https://github.com/mavalderrama/transcriber/releases).

**¿Usas Obsidian?** Descarga también el [plugin](https://github.com/mavalderrama/transcriber/releases/latest/download/transcriber-obsidian.zip) y sigue
[su guía](docs/integraciones/obsidian.md#instalar).

**[Descargar Transcriber para Windows](https://github.com/mavalderrama/transcriber/releases/latest/download/Transcriber-windows.zip)**
(unos 62 MB). Necesita Windows 10 (2004 o posterior) u 11, x64. Cómo abrirla y transcribir una reunión de Teams, en [Windows](docs/windows.md).

## Compilar

```sh
brew install rustup cmake
scripts/bundle.sh            # deja la app en dist/Transcriber.app
```

Necesita macOS 26 o posterior, un Mac con Apple Silicon y las Command Line Tools. Sigue en
[Primeros pasos](docs/uso/primeros-pasos.md).

## Documentación

### Usar la app
| Guía | Qué explica |
|---|---|
| [Primeros pasos](docs/uso/primeros-pasos.md) | La primera vez, los permisos y las partes de la ventana |
| [Transcribir](docs/uso/transcribir.md) | Cada fuente, las llamadas y las opciones de transcripción |
| [Leer, traducir y exportar](docs/uso/leer-y-exportar.md) | Vistas, reproducción, traducción y formatos |
| [Hablantes](docs/uso/hablantes.md) | Poner nombres, corregir y reconocer voces |
| [Biblioteca](docs/uso/biblioteca.md) | Carpetas, nombres sugeridos, buscar, renombrar, borrar y retomar |
| [Apariencia](docs/uso/apariencia.md) | Temas y skins: elegir, crear y compartir |
| [Atajos](docs/uso/atajos.md) | Todos los atajos de teclado |

### Modelos y datos
| Guía | Qué explica |
|---|---|
| [Modelos](docs/modelos.md) | Cuál elegir, cómo añadir otros y cambiar la carpeta |
| [Privacidad y almacenamiento](docs/privacidad.md) | Qué sale de tu Mac, qué se guarda y dónde |
| [Solución de problemas](docs/problemas.md) | Qué hacer cuando algo no va |

### Conectar con otros programas
| Guía | Qué explica |
|---|---|
| [Chrome](docs/integraciones/chrome.md) | Capturar una sola pestaña, sin instalar nada o con la extensión |
| [Obsidian](docs/integraciones/obsidian.md) | Tus llamadas como notas, con un agente que las resume |
| [MCP](docs/integraciones/mcp.md) | Usar Transcriber desde Claude, Cursor y otros |
| [API](docs/integraciones/api.md) | Usarlo desde tus scripts |
| [Enlaces](docs/integraciones/enlaces.md) | Enlaces `transcriber://` con ajustes |

### Personalizar
| Guía | Qué explica |
|---|---|
| [Crear una skin](docs/skins.md) | El formato completo, ejemplos y cómo publicarla |

### Desarrollo
| Guía | Qué explica |
|---|---|
| [Compilar y firmar](docs/desarrollo/compilar.md) | Requisitos, paquete, firma y variables de entorno |
| [Windows](docs/windows.md) | Instalar, transcribir Teams, diferencias con macOS y compilar |
| [Arquitectura](docs/desarrollo/arquitectura.md) | Las partes del código y cómo se comunican |
| [Pruebas](docs/desarrollo/pruebas.md) | Tests, capturas de la interfaz y herramientas |

## Licencia

Apache 2.0. Los componentes y modelos de terceros están en [NOTICE](NOTICE).
