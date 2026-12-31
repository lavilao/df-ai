# Corrección incluida de autolabor

## Por qué se conserva

La prueba de supervivencia en Linux Classic reprodujo un cierre de DFHack
53.16-r3 al cargar una fortaleza. El cálculo de labores consultaba un taller
inexistente o el primer filtro de materiales de un trabajo que ya no tenía
filtros. La corrección comprueba ambos casos y devuelve `unit_labor::NONE`.
Los demás trabajos siguen siendo evaluados por el motor de labores.

El mod df-ai de `main` se ejecuta en Lua. El parche nativo de la dependencia
DFHack se conserva como archivo de diferencias.

## Versiones y procedencia

- Base compatible con Dwarf Fortress 53.18 y DFHack 53.18-r1.
- Código fuente de DFHack fijado al commit
  `ba18683bd981e223209a18a34cb615552d24b56a`.
- Parche activo en `packaging/patches/autolabor-53.18-r1.patch`, seleccionado
  por `packaging/dfhack.json`. Se conserva el parche original de 53.16 como
  evidencia histórica en `test/live_logs/autolabor-53.16-r3.patch`.
- Traza original en `test/live_logs/autolabor-53.16-r3-crash.txt`.
- Corrección equivalente incorporada al desarrollo de DFHack el 19 de diciembre
  de 2026 en el commit `96eedd893a149d56a3f6e5ba94b7de0300327309`.
  La versión estable 53.18-r1, publicada el 17 de diciembre de 2026, la precede
  y todavía necesita el parche.

El paquete incorpora el plugin compilado en GitHub Actions para Linux x86-64
o Windows x86-64. El resto de DFHack procede del archivo oficial 53.18-r1, cuyo
SHA-256 se verifica antes del empaquetado. Se conservan las licencias originales.
Esta distribución modificada la publica df-ai.

`df-ai-docs/autolabor-build.json` identifica la plataforma, el commit de df-ai,
el código fuente de DFHack, el parche, el binario y la ejecución de GitHub.
`df-ai-docs/manifest.json` contiene las sumas de los archivos del paquete.
El parche también se distribuye en `df-ai-docs/`.

## Uso y actualizaciones

No hay que compilar localmente. Extrae el paquete completo correspondiente al
sistema operativo sobre Dwarf Fortress 53.18 con el juego cerrado y acepta
reemplazar los archivos de DFHack, incluido autolabor. Haz una copia previa
de tus guardados y de cualquier plugin personalizado.

Las actualizaciones de DFHack, incluida una actualización automática de Steam,
pueden sustituir el plugin. Evita mezclar estos binarios con otra versión de
DF o DFHack. Para usar una versión posterior se debe comprobar primero su
compatibilidad y si ya incluye la corrección.

Cambiar entre los motores legacy y modern no garantiza evitar el fallo, puesto
que comparten parte del cálculo. Desactivar la gestión de labores cambia la
automatización del mod. Por eso el release conserva la corrección.

## Compilación y comprobaciones en GitHub

El workflow `.github/workflows/build.yml` valida Lua y JSON, aplica el parche
sobre el commit fijado y compila el objetivo `autolabor` con CMake. Linux usa
Ubuntu 22.04 y GCC 11. Windows usa Windows Server 2022 y MSVC 2022.
La instalación de CMake ajusta las rutas de bibliotecas del plugin.

Cada ejecución en `main` produce ambos paquetes en sus artefactos. Los tags
que coinciden con la versión de `packaging/dfhack.json` publican los paquetes
y `SHA256SUMS` después de pasar todas las comprobaciones.

La prueba prolongada documentada usó DF 53.16 Linux Classic y requirió una recuperación
tras un cierre anterior. La compilación y la validación del archivo de Windows
no equivalen a una prueba prolongada dentro del juego en Windows.
