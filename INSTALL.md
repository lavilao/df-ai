# Instalación de df-ai Lua

## Requisitos

- Dwarf Fortress **53.18**, de 64 bits. El juego se obtiene por separado.
- Linux x86-64 o Windows x86-64.

Los paquetes completos incluyen **DFHack 53.18-r1**, df-ai, planos y el plugin
autolabor parcheado y compilado en GitHub. No requieren compilación local.
No se publica un paquete nativo para macOS.

## Instalar el release

1. Cierra el juego y haz una copia de los guardados y de tus plugins personalizados.
2. Descarga el paquete correspondiente de [Releases](https://github.com/lavilao/df-ai/releases/latest).
   Linux usa `df-ai-53.18-r1.1-Linux-64bit.tar.gz`. Windows usa
   `df-ai-53.18-r1.1-Windows-64bit.zip`.
3. Extrae el contenido directamente en la carpeta de Dwarf Fortress 53.18.
   Acepta reemplazar los archivos de DFHack. Deben quedar `hack/`,
   `df-ai-blueprints/` y `df-ai-docs/` dentro de la carpeta del juego.
4. Si tenías el antiguo mod en C++, elimina `hack/plugins/df-ai.plug.so` en Linux
   o `hack/plugins/df-ai.plug.dll` en Windows. Retira también las antiguas órdenes
   de inicio `enable df-ai` si necesitas revisar el guardado antes de activar Lua.
5. En Linux ejecuta `./dfhack` desde esa carpeta. En Windows inicia el juego
   normalmente. Abre la consola de DFHack y ejecuta `enable df-ai`.
6. Consulta el estado con `df-ai status`. Para detenerlo usa `disable df-ai`.

El bot puede conducir el inicio y la selección de embarque cuando se activa
desde el título. Si se activa dentro de una fortaleza, empieza a gestionarla.
Los guardados de DF 0.47.05 no son directamente compatibles con DF 53.18.

## Actualizar desde un paquete Lua anterior

Para pasar de DF 53.16 a 53.18, instala primero DF 53.18 en una carpeta nueva
y extrae allí el paquete `df-ai-53.18-r1.1` de tu plataforma. Copia los
guardados y `dfhack-config/df-ai.json` desde la instalación anterior; conserva
una copia intacta antes de abrirlos con el juego nuevo. No copies los binarios
de DFHack ni los plugins de la instalación anterior.

Extrae el paquete completo sobre la misma versión de DF con el juego cerrado.
El archivo `dfhack-config/df-ai.json` y los guardados existentes se conservan.
Si instalas otra versión de DFHack posteriormente, puede reemplazar el plugin
parcheado. Revisa [la nota de autolabor](docs/AUTOLABOR.md) antes de actualizar.
En el paquete distribuido esa nota está en `df-ai-docs/AUTOLABOR.md`.

## Cámara y ayuda en el juego

Abre `gui/launcher` y escribe `df-ai` para leer la ayuda. Las entradas `df-ai/…`
describen los módulos internos. Activa o desactiva el seguimiento con
`df-ai enable camera` o `df-ai disable camera`. La preferencia se guarda.

La cámara elige una unidad visible cada 2000 ticks y prioriza amenazas, combates
y ciudadanos según su trabajo. Una orden de ataque puede centrar la vista en el
objetivo. Si mueves la vista, el bot espera 2400 ticks antes de reanudar la
rotación. Respeta la unidad o el objeto que hayas seleccionado para seguir.

## Planificación

Las fortalezas nuevas reservan primero espacio subterráneo para los talleres
básicos, cocina, destilería, dormitorio y granja de alimentos. Si falta una sala,
el bot reintenta respetando el terreno. Los planos guardados conservan su
distribución. La automatización sigue teniendo limitaciones estratégicas.

## Verificación

El release publica `SHA256SUMS`. Cada paquete contiene además
`df-ai-docs/manifest.json` y `df-ai-docs/autolabor-build.json`, con sumas, versión,
código fuente y ejecución de GitHub usados para producir el plugin.
Las pruebas prolongadas documentadas corresponden a DF 53.16 Linux Classic;
no son una prueba prolongada de 53.18. Windows se compila y se comprueba en CI,
sin una prueba prolongada equivalente en juego.

## English quick start

Install Dwarf Fortress 53.18, 64-bit. With the game closed, extract the complete
Linux or Windows release archive into the game directory and allow DFHack files
to be replaced. DFHack 53.18-r1 and patched autolabor are included. No local
compilation is required. Remove any old native `df-ai.plug.so` or
`df-ai.plug.dll`, back up your saves, launch DFHack and run `enable df-ai`.
Use `df-ai status`, `disable df-ai` and the help in `gui/launcher`.
Do not mix the bundled binaries with other DF or DFHack versions.
