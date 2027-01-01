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

Los paquetes de reglas externos (`.zip`/`.tar.gz`) se eligen como archivos
locales en la GUI; la aplicación no accede a la red ni descarga código remoto.
La aplicación se ejecuta de forma nativa, sin sandbox, y no reenvía comandos a
otro entorno.

## Ejecución de comandos

Todos los comandos externos se lanzan con una lista de argumentos, sin shell
del sistema. No se usa `sh -c`, `pgrep`, `dbus-send`, `gsettings`, `fc-list`,
`fc-match`, `curl` ni `notify-send`. Los únicos procesos externos son:

- `udevadm` (`info`, `control --reload-rules`, `trigger` acotado a
  `input`/`hidraw`/`usb`/`hid`, y `monitor`), con argumentos fijos o validados.
- `pkexec` para la autenticación polkit; ejecuta el propio binario Rust con
  `--helper` o `--helper-write-sysfs`.
- `restorecon` opcional en sistemas SELinux.
- `lsusb` opcional para detectar power switching por puerto.
- `stdbuf` opcional para el monitor de udev.

La escritura en sysfs (`authorized`, `disable`) pasa por
`--helper-write-sysfs`, que solo acepta rutas bajo `/sys/bus/usb/devices/` con
atributo `authorized` o `disable` y valor `0` o `1`. El escaneo USB, la lectura
de `/proc/*/comm` para detectar Steam y la escritura de archivos de reglas se
hacen con `std::fs` en Rust. Las notificaciones de escritorio se envían por
D-Bus con `zbus`.

La operación privilegiada que requiere varios pasos se concentra en el propio
binario `udev-rule-generator-gui`, que con `--helper` aplica acciones ya
validadas (`install`, `remove`, `hid-bind`, `hid-unbind`, `usb-rebind`). La
aplicación no construye shell en tiempo de ejecución: copia ese binario Rust a
un directorio temporal privado, lo ejecuta con `pkexec` y borra el directorio
al terminar.

## Reportes de seguridad

Si encontrás una vulnerabilidad, abrí un issue privado o escribí a través de
<https://github.com/nicobm/udev-rule-generator/issues>. Incluí la versión, la
distribución y los pasos para reproducir el problema.
