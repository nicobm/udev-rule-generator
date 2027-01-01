# Reglas del port

Correcciones y acuerdos que cada unidad nueva debe respetar.

1. Los textos visibles se copian exactamente del original en español; el
   inglés sale de `tools/i18n-es-en.json` mediante `gen-i18n`
   (`tools/src/bin/gen_i18n.rs`). No se inventan cadenas nuevas.
2. La CLI mantiene los códigos de salida de Python: `0` correcto, `1` error de
   ejecución (mensaje `error: …` en stderr), `2` error de argumentos (uso +
   `udev-rule-generator: error: …`), `130` cancelado con Ctrl+C.
3. `--help` debe ser idéntico al de argparse, incluido el corte de línea
   (`COLUMNS`, ayuda en la columna 24) y los metavars traducidos.
4. En la lógica, un error es `Err(String)` con el mensaje ya traducido; nunca
   `panic!`, `unwrap` o `expect` en una ruta que en Python lanza una excepción.
5. El mapa de archivos ordenado (`FileMap`/`StringMap` sobre `IndexMap`) se usa
   donde el orden llega a un archivo, a la salida o a una comparación.
6. Los archivos persistidos conservan el formato de Python: JSON con
   indentación de 2 espacios y salto final, sin escapar Unicode.
7. `Host::run` lee stdout y stderr en hilos separados: un pipe lleno no debe
   bloquear al proceso hijo (esto causaba un timeout de 40 s con
   `udevadm info --export-db`).
8. La GUI nunca modifica el sistema sin pasar por `privileged` (pkexec/helper),
   y las operaciones lentas van en un hilo con `util::spawn_job`.
9. Las pruebas diferenciales comparan contra el original; un fallo se arregla
   en el port, no en el caso.
10. En la GUI, el interruptor de cada fila es siempre el último `suffix` del
    `AdwActionRow`: cualquier botón (carpeta, alias, ocultar) va antes. Así
    todos los toggles de la derecha quedan en la misma columna
    (x=664..709 con GTK 4.24/libadwaita 1.10). El interruptor maestro usa
    `margin_end(14)` para alinearse con esa columna.
11. `AdwPreferencesGroup` no expone sus filas: para vaciarlo hay que guardar
    las filas que se agregaron y llamar a `remove()` con cada una.
    `first_child()` devuelve su caja interna y provoca un bucle de avisos.
