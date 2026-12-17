# Transcribir

Pulsa «Nueva transcripción» (⌘N) y elige una fuente.

## Fuentes

### Micrófono
Elige el micrófono y pulsa «Empezar a grabar» (⌘R).

### App o sistema
Captura lo que suena en una app concreta o en toda la Mac. El sonido se sigue oyendo. Con un navegador, capta todas sus
pestañas a la vez; para una sola, usa la fuente siguiente. En Windows, para una reunión de Teams, mira
[Windows](../windows.md#transcribir-una-reunión-de-teams).

### Pestaña de Chrome
Pulsa «Abrir en Chrome», elige la pestaña en la página que se abre y mira cómo aparece el texto. Los detalles, en [Chrome](../integraciones/chrome.md).

### Archivo
Elige uno o varios (⌘O), o arrástralos a la ventana. Sirve cualquier audio o vídeo que macOS sepa abrir.

- **Lo más rápido posible:** transcribe el archivo entero y luego lo reproduces.
- **Mientras se reproduce:** mejor si el audio mezcla idiomas, porque de la otra forma el modelo puede saltarse frases.

### Podcast
En «Archivo», pulsa «Buscar un podcast…». Escribe un nombre, o pega la dirección de un feed o de un episodio, y pulsa Intro. Los resultados
salen ahí mismo.

## Llamadas

Al grabar una llamada de Slack, Google Meet, Zoom o similares con «App o sistema» o «Pestaña», **también se incluye tu voz**. No hay que
configurar nada: si la app que grabas está usando el micrófono, Transcriber lo escucha también, solo mientras dura.

- Tus frases salen como «Yo». Puedes poner tu nombre en Ajustes › General.
- La barra de grabación dice «también tu voz». El botón del micrófono, a su lado, la quita o la vuelve a incluir.
- Para no incluirla nunca, desactiva «Incluir mi voz en las llamadas» en Ajustes › General.
- La primera vez, macOS pide permiso para el micrófono. Windows no pregunta: se permite en su [configuración](../windows.md).

**Silenciarte en la llamada no siempre te silencia en Transcriber.** Algunas apps siguen usando el micrófono mientras estás en silencio.
Para decir algo que no quieras grabar, usa el botón de Transcriber.

**Mejor con auriculares.** Sin ellos también funciona, porque se resta lo que sale por los altavoces, pero si habláis a la vez y los
altavoces están altos, pueden perderse palabras tuyas.

Avisa siempre a los demás de que estás transcribiendo.

## Opciones

| Opción | Qué hace |
|---|---|
| Idioma | Detectado o fijo. La lista depende del modelo |
| Modelo | El modelo, y si se ejecuta en la GPU o en la CPU |
| Distinguir hablantes | Separa las voces. Mira [Hablantes](hablantes.md) |
| Quitar muletillas y repeticiones | Solo aparece con modelos que lo admiten, como los de Cohere |

## Mientras graba

- El texto gris todavía puede cambiar. Se confirma tras un segundo de silencio.
- Puedes abrir otra transcripción; la grabación sigue en «En curso».
- Solo puede haber una grabación a la vez, pero sí varios archivos transcribiéndose.
- Para terminar, pulsa «Detener» (⌘R). La grabación se guarda con la transcripción, y recibe un
  [nombre según lo que se dijo](biblioteca.md#nombres-sugeridos).
