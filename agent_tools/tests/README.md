# Tests heredados de la implementación original

Estos archivos son la suite de pruebas de la versión Python que se usó como
referencia para portar la aplicación a Rust. Se conservan como documentación
del comportamiento esperado, pero **no se pueden ejecutar** sin el código
original (`core` y `gui`), que ya no está en el repositorio.

La suite vigente es `agent_tools/test_build.py`, que prueba el binario de Rust
contra las salidas grabadas en `agent_tools/golden/cli.json`.
