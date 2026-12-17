# Obsidian

Un plugin lleva tus llamadas a [Obsidian](https://obsidian.md) como notas, y un agente las resume y responde a tus preguntas ahí mismo. El
agente lo eliges tú y lo cambias con un clic: Claude Code, Hermes o cualquiera que hable [ACP](https://agentclientprotocol.com).

Solo para Obsidian en Mac, 1.8.7 o posterior. En el móvil verás las notas, pero no el panel.

## Instalar

1. En Transcriber, enciende la API en Ajustes › API y MCP. El plugin encuentra la clave solo.
2. Descarga **[transcriber-obsidian.zip](https://github.com/mavalderrama/transcriber/releases/latest/download/transcriber-obsidian.zip)** y ábrelo.
   Sale una carpeta llamada `transcriber`.
3. En Obsidian, ve a Ajustes › Complementos comunitarios y pulsa «Activar complementos comunitarios».
4. En la misma página, junto a «Complementos instalados», pulsa el icono de la carpeta. Se abre en el Finder: mueve ahí la carpeta `transcriber`.
5. Pulsa el botón de recargar, al lado, y enciende «Transcriber».
6. Cierra los ajustes y abre el panel con el icono de la onda, a la izquierda.

El plugin usa el idioma de Obsidian, también en los apartados y propiedades de las notas. Si vas a cambiarlo, hazlo antes de importar.

Para resumir y preguntar necesitas un [agente](#el-agente) con tu propia cuenta. Sin él, el plugin importa las llamadas igualmente.

**Actualizar:** repite los pasos 2 y 4, reemplaza la carpeta y reinicia Obsidian. Tus ajustes están dentro, en `data.json`: si el Finder pregunta, elige
combinar, o copia ese archivo a la carpeta nueva.

**Desde el código**, con Node.js instalado, esto lo genera y lo instala en tu bóveda, conservando los ajustes:

```sh
scripts/obsidian.sh "/ruta/a/tu/boveda"
```

## Importar llamadas

| Modo | Qué hace |
|---|---|
| **A mano** | Pulsa una llamada para crear su nota. Con ✓, abre la que ya existe |
| **Todas** | Las nuevas se importan solas al terminar |
| **Por carpeta** | Igual, solo las de las carpetas de Transcriber que marques |

Los modos automáticos solo traen lo que termine después de activarlos, con Obsidian y Transcriber abiertos; tardan uno o dos minutos. Una nota que
borres no vuelve sola.

Cada llamada crea dos notas en `Transcriber/<carpeta>/`: la principal, con el resumen y sitio para tus apuntes, y otra con **todo lo que se dijo**,
con quién habla y cuándo. Puedes moverlas y cambiarles el nombre.

## El agente

| | Claude Code | Hermes | Otro |
|---|---|---|---|
| Qué necesita | `claude` instalado y con la sesión iniciada | `hermes` instalado y configurado | El comando que lo inicia en modo ACP, en los ajustes del plugin |
| Qué gasta | Los límites de tu plan | Lo que cobre el proveedor de su modelo | Depende del agente |
| A dónde va el texto | Anthropic | El proveedor que tengas en Hermes; a nadie si el modelo es local | Depende del agente |

- **Resumir:** al importar, o con «Resumir» y «Rehacer resumen». Las llamadas muy cortas no se resumen solas. Puedes desactivarlo o cambiar las
  instrucciones en los ajustes.
- **Preguntar:** escribe abajo. El agente recibe la nota que tengas abierta y, si es de una llamada, lo que se dijo. «Insertar en la nota» añade la
  respuesta al final.
- **Comparar:** «Preguntar a Hermes» repite la pregunta al otro agente.
- **Modelo:** el que elijas en el panel vale solo para esa conversación. Los resúmenes usan el habitual de cada agente.

El plugin busca Claude Code y Hermes en las carpetas donde suelen instalarse, para cualquier usuario del Mac, y usa la cuenta que tengas en ellos. Los
ajustes dicen dónde los encontró. Si los tienes en otro sitio, escribe ahí su ruta; vacía, los busca solo. Si la ruta está mal, el agente sale desactivado: no
se usa otro en su lugar.

Si el agente falla o llegas a un límite, se detiene todo, nada se pierde y puedes reintentar, también con otro. Nunca cambia de agente por su cuenta.

### Qué se le envía

Las instrucciones del resumen, que puedes ver y cambiar en los ajustes del plugin, y la transcripción marcada como texto citado. Si las cambias, pide
los apartados con `##`. En el chat se envían la nota abierta y tu pregunta. El texto exacto se arma en `obsidian/src/summary.ts`.

Los resúmenes con Claude no dejan registro; sus conversaciones quedan en `~/.claude/projects/`. Hermes guarda todo en su historial:
`hermes sessions list --all`.

## Tus cambios se respetan

El plugin solo reemplaza lo que escribió él, entre dos marcas `%% transcriber… %%` que no se ven en modo lectura. Si lo has cambiado, por ejemplo
marcando una tarea, pregunta antes. Si borras una marca, lo da por tuyo y no lo toca.

«Actualizar» trae lo que haya cambiado en Transcriber, como el nombre de un hablante.

## Privacidad

- **El texto de las llamadas sale de tu Mac hacia el proveedor del agente.** Se te pregunta una vez por cada destino. En modo automático, después
  de aceptar, cada llamada nueva se envía sin volver a preguntar. Si son de trabajo, confirma antes que puedes compartirlas.
- Si sincronizas tus notas con iCloud, Obsidian Sync u otro servicio, también salen de tu Mac.
- La clave de Transcriber no se guarda en Obsidian.
- **Al resumir, el agente está aislado:** Claude no tiene herramientas, y Hermes funciona sin su memoria y solo con la de hacer preguntas. Si un agente
  intenta usar otra, se detiene. Aun así, Hermes guarda la conversación en su historial.
- **Al preguntar, el agente puede leer tus notas**, no solo la abierta. Claude no puede cambiar nada. Hermes conserva su memoria y sus herramientas,
  incluida la terminal: pide permiso para editar archivos, y lo verás en el panel, pero puede ejecutar otras órdenes sin preguntar, según su
  configuración.
- Lo que alguien diga en una llamada podría intentar dar órdenes al agente. Por eso llega marcado como contenido citado y la respuesta se limpia: no puede
  cargar imágenes de internet ni ejecutar código de otros plugins. Reduce el riesgo, pero no lo elimina.
