# Seguridad en udev-rule-generator

udev-rule-generator necesita privilegios para escribir reglas en
`/etc/udev/rules.d` y para recargar udev. Este documento explica exactamente
qué se ejecuta y con qué garantías.

## Qué hace la aplicación

- Lee información de `/sys`, `/proc` y `udevadm` para detectar mandos.
- Genera archivos `.rules` de udev a partir de datos del dispositivo.
- Instala o elimina esos archivos con `pkexec` (polkit pide autorización) o
  directamente cuando la aplicación ya corre como root.
- Recarga udev con `udevadm control --reload-rules` y sus `trigger`.

No descarga ni ejecuta código remoto. La aplicación se ejecuta de forma nativa,
sin sandbox, y no reenvía comandos a otro entorno.

## Ejecución de comandos

Todos los comandos externos se lanzan con una lista de argumentos, sin
`shell=True` y sin `os.system`. `udevadm`, `restorecon`, `chmod` y `pkexec`
reciben argumentos fijos o valores que antes se validan con expresiones
regulares y listas blancas (`VID`/`PID` hexadecimales, nombres de driver,
interfaces USB y nombres de archivo de regla).

La operación privilegiada que requiere varios pasos se concentra en el propio
binario `udev-rule-generator`, que con `--helper` aplica acciones ya validadas
(`install`, `remove`, `hid-bind`, `hid-unbind`, `usb-rebind`). La aplicación no
construye shell en tiempo de ejecución: copia ese binario Rust a un directorio
temporal privado, los ejecuta con `pkexec` y borra el directorio al terminar.

## Reportes de seguridad

Si encontrás una vulnerabilidad, abrí un issue privado o escribí a través de
<https://github.com/nicobm/udev-rule-generator/issues>. Incluí la versión, la
distribución y los pasos para reproducir el problema.
