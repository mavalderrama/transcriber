# Limpiar al terminar

**Al terminar cada feature o arreglo, borra los archivos temporales y de compilación que ya no hagan falta.** Es parte del trabajo, como los
tests y la documentación. `target` puede pasar de 30 GB, y cada worktree tiene la suya.

## Cuándo

Con los tests en verde y lo pedido entregado. Si lo siguiente va a usar esa compilación, o hay una en marcha, al acabar eso.

## Qué se borra

| Qué | Cuándo |
|---|---|
| Tus archivos de prueba: audios, capturas, registros, copias de la app, carpetas `TRANSCRIBER_HOME` | Siempre |
| Los procesos que hayas iniciado | Siempre, antes que sus archivos |
| `target/release` | Cuando la app ya esté en `dist` |
| `target/debug` y `target/<otro sistema>` | Cuando nada más los vaya a usar |
| `target` de un worktree | Al terminar con él |
| El worktree y las ramas temporales, también las de GitHub | Con su trabajo ya incorporado y sin cambios pendientes |

## Qué no se toca

- `dist`, donde está la app que se usa.
- `~/Library/Application Support/Transcriber`: las transcripciones, los modelos y los ajustes.
- Cambios sin commit, y lo que no hayas creado tú o no sepas qué es: pregunta.

## Cómo

1. Mira qué hay y cuánto ocupa (`du -sh`), y que nada lo esté usando (`lsof +D`).
2. Borra por su ruta exacta, sin patrones amplios. Nada de `git clean`.
3. Di qué has borrado y cuánto espacio queda.
