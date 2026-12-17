# API

API JSON en `http://127.0.0.1:47814/v1`. Se activa en Ajustes › API y MCP y solo funciona con la app abierta. La descripción
completa, en OpenAPI 3.1, está en `/v1/openapi.json`.

## Autenticación

Todas las peticiones llevan la clave, que se copia en esa misma página:

```sh
KEY=$(cat ~/Library/Application\ Support/Transcriber/api-key)
curl -H "Authorization: Bearer $KEY" "http://127.0.0.1:47814/v1/transcripts?limit=5"
```

## Rutas

### Transcripciones
| Ruta | Qué hace |
|---|---|
| `GET /v1/transcripts` | Lista o busca: `query`, `speaker`, `folder`, `after`, `before`, `limit` (máx. 100), `offset` |
| `GET /v1/transcripts/{id}` | Lee: `format` (`text`, `srt`, `json`), `from`, `to`, `offset` |
| `PATCH /v1/transcripts/{id}` | Cambia el título: `{"title": "…"}` |
| `PUT /v1/transcripts/{id}/folder` | La mueve a una carpeta que ya exista: `{"folder": "Acme"}`. Con `""`, la saca de la suya |
| `GET /v1/folders` | Tus carpetas y cuántas transcripciones tiene cada una |
| `PUT /v1/transcripts/{id}/speakers/{number}` | Pone nombre a un hablante: `{"name": "…"}` |

`folder` es el nombre exacto de una carpeta, sin distinguir mayúsculas ni acentos. Cada transcripción indica la suya. Las carpetas solo se crean,
renombran y borran en la app.

`after` y `before` van en segundos desde 1970; `from` y `to`, en segundos del audio. Si la respuesta trae `next_offset`, pide la
página siguiente con ese `offset`.

### Transcribir archivos
| Ruta | Qué hace |
|---|---|
| `POST /v1/jobs` | Empieza: `{"path": "/ruta/completa.m4a", "language": "es"}` |
| `GET /v1/jobs/{id}` | Estado: `running`, `done`, `failed` o `cancelled` |
| `DELETE /v1/jobs/{id}` | Cancela |

`language` es opcional. La ruta tiene que ser completa; en Windows, como `C:\\Users\\ana\\reunion.m4a` (en JSON, cada `\` va
doble). Las tareas se olvidan al cerrar la app; las transcripciones no.

### Grabar
| Ruta | Qué hace |
|---|---|
| `GET /v1/sources` | Micrófonos y apps |
| `POST /v1/recording` | Pide grabar: `{"source": "microphone"}`, `"system"`, o `"app"` con su `id` |
| `DELETE /v1/recording` | Detiene la grabación que inició un programa |

`POST /v1/recording` espera a que alguien responda al aviso en pantalla, hasta 60 segundos. Dale margen a tu cliente.

- **En una llamada también se graba tu voz**, si grabas su app o todo el sistema. Tus frases salen como «Yo», o con el nombre que pongas,
  y el aviso en pantalla lo dice. Se desactiva en Ajustes › General. Mira [Llamadas](../uso/transcribir.md#llamadas).
- Una pestaña no se puede iniciar desde la API: [se elige en el navegador](chrome.md).

### Modelos
| Ruta | Qué hace |
|---|---|
| `GET /v1/models` | Modelos descargados y sus idiomas |

## Errores

Devuelven `{"error": "…"}` con el código HTTP correspondiente. Los habituales están en
[Solución de problemas](../problemas.md#api-y-mcp).

## Ejemplo completo

```sh
URL=http://127.0.0.1:47814/v1
AUTH="Authorization: Bearer $KEY"

JOB=$(curl -s -H "$AUTH" -H "Content-Type: application/json" \
  -d '{"path": "/Users/ana/reunion.m4a"}' $URL/jobs | jq -r .id)

while [ "$(curl -s -H "$AUTH" $URL/jobs/$JOB | jq -r .state)" = running ]; do sleep 2; done

ID=$(curl -s -H "$AUTH" $URL/jobs/$JOB | jq -r .transcript_id)
curl -s -H "$AUTH" "$URL/transcripts/$ID?format=srt" | jq -r .content > reunion.srt
```
