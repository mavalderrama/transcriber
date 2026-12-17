# Solución de problemas

## Grabación

**No llega sonido.** Comprueba que algo esté sonando y que Transcriber tenga el permiso correspondiente en Ajustes del Sistema ›
Privacidad y seguridad. El aviso de la app tiene un botón que te lleva allí.

**macOS vuelve a pedir permisos.** Pasa al recompilar la app sin un certificado propio. Mira
[Firma](desarrollo/compilar.md#firma).

**La página dice que el enlace ya no sirve.** Cada enlace vale una vez y 2 minutos, y deja de servir al cerrar la app. Copia otro.

**La página dice que el navegador no permite compartir pestañas.** Puede ser una norma de tu empresa. Mira
[Si tu empresa administra el navegador](integraciones/chrome.md#si-tu-empresa-administra-el-navegador).

**La página no recibe audio.** Al elegir la pestaña, deja activado «Compartir también el audio de la pestaña». No sirve elegir una
ventana ni la pantalla entera, ni una pestaña silenciada.

**La extensión no encuentra la app.** Abre Transcriber y comprueba que no haya otra copia abierta. Si Chrome no deja instalarla, usa la
página.

**En una llamada no sale mi voz.** Mira la barra de grabación:
- Si dice «sin tu voz», pulsa el botón del micrófono. Si aparece un aviso, falta el permiso de Micrófono en Ajustes del Sistema ›
  Privacidad y seguridad.
- Si no dice nada de tu voz, la app que grabas no está usando el micrófono. Comprueba que elegiste la app de la llamada, y que no estás
  en silencio en ella.

**Sale repetido lo que dicen los demás, como si lo dijera yo.** Baja los altavoces o usa auriculares.

## Transcripción

**Faltan frases.** Si el audio mezcla idiomas, elige «Mientras se reproduce». Si no, prueba a fijar el idioma o usa un modelo
más preciso.

**Los hablantes salen mezclados.** Usa un modelo con [tiempos exactos](modelos.md#tiempos-por-palabra) y corrige los que fallen en
el [inspector](uso/hablantes.md).

**Va lento.** Comprueba que el modelo se ejecute en la GPU. En Ajustes › Rendimiento puedes medirlo.

## Nombres sugeridos

**Las llamadas siguen llamándose «Slack, 14:06».** Clic derecho › «Sugerir un nombre»: si no se puede, dice por qué. Lo habitual:
- Apple Intelligence está desactivado. Actívalo en Ajustes del Sistema › Apple Intelligence y Siri. No todas las Mac lo tienen.
- macOS todavía está descargando su modelo.
- Se habló muy poco, de nada en concreto, o en un idioma que Apple Intelligence no admite.

**El nombre no acierta.** Clic derecho › «Volver a…», o escribe el tuyo haciendo clic en el título.

## Modelos

**«Esa carpeta no está».** Conecta el disco donde la tenías o elige otra.

**La descarga se cortó.** Vuelve a pulsar «Descargar»: continúa donde se quedó.

**Un `.gguf` no se acepta.** No es un modelo de voz, o su tipo no lo admite transcribe.cpp 0.6.

## Apariencia

**La app no se ve bien con una skin.** Menú Visualización › Volver al estilo original, o abre la app con ⌥ pulsada.

**Mi skin no cambia.** Mira los avisos de Ajustes › Apariencia: dicen el archivo y la línea.

**Cambié un archivo de letra y sigue la anterior.** Reinicia la app: las letras no se pueden descargar de la memoria.

## Windows

**«Transcriber ya está abierto, pero no responde».** Ciérralo en el Administrador de tareas y ábrelo otra vez.

**Al grabar Teams no sale el texto de los demás.** Windows entrega su sonido prácticamente en silencio, y a los dos segundos de oírse algo
Transcriber pasa a grabar la salida por donde suena Teams. Si ni así aparece, comprueba que Teams suene por un dispositivo
normal (altavoces o auriculares), no solo por el teléfono, y prueba [Teams en el navegador](uso/transcribir.md) con la fuente «Pestaña».

**Se cierra o falla al transcribir con la GPU.** Elige CPU en Ajustes › Modelos y actualiza el controlador de la tarjeta gráfica.

El resto, en [Windows](windows.md).

## Obsidian

**El panel pide abrir Transcriber.** Tiene que estar abierto y con la API encendida en Ajustes › API y MCP.

**Un agente sale desactivado.** No está instalado, o está en una carpeta poco habitual, como las de nvm. Escribe en la Terminal `which claude` o
`which hermes` y copia el resultado en su casilla «Ruta», en Ajustes › Transcriber › Agentes. Si añadiste tú el agente, quítalo y vuelve a añadirlo
con la ruta completa en el comando.

**Hermes tarda mucho.** Depende de su modelo: con los que razonan, una petición puede llevar más de un minuto. Elige otro en el panel o en Hermes.

**El agente no pudo resumir.** El panel dice por qué; lo habitual es haber llegado al límite del plan o quedarse sin saldo. Pulsa «Reintentar», o
cambia de agente antes.

## API y MCP

| Respuesta | Motivo |
|---|---|
| No conecta | La app está cerrada, o la API está apagada en Ajustes › API y MCP |
| 401 | Falta la clave o se renovó |
| 403 al conectar | La petición viene de una página web o usa otro nombre de host |
| 403 al grabar | Se rechazó el aviso en pantalla o nadie respondió en 60 segundos |
| 409 | Ya hay una grabación en curso, o falta descargar el modelo |
