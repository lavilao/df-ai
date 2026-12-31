# C++ y Lua después de diez minutos reales

Ambas fortalezas se ejecutaron en paralelo el 31 de diciembre de 2026. Las tablas conservan las existencias iniciales y finales. La variación incluye producción, consumo y materiales incorporados a edificios. Una reserva mayor por sí sola no demuestra una estrategia mejor.

Lua terminó con 128 bebidas, 30 comidas preparadas, tres camas y cuatro talleres. C++ terminó con 52 bebidas, 19 comidas preparadas, ninguna cama y cinco talleres. Ambas tenían siete ciudadanos vivos. Lua acumuló más bebida, comida preparada, madera y piedra en esta ejecución. C++ tenía un taller adicional y dos mecanismos. Ninguna produjo barras de metal. El alojamiento quedó por debajo de una cama por ciudadano en ambas.

## Medición

* C++ usó DF Classic 0.47.05, DFHack 0.47.05-r8 y el complemento de la publicación 0.47.05-r8 de lavilao/df-ai. El comando ai version identificó df-ai 0.47.05-r1-102-g701ea36e. El SHA-256 del complemento fue 1a7a1fd83dbfb4921ec0148f3c5cf07fc007c2adcf2c0fdde08eb87e76f35458.
* Lua usó DF Classic 53.16, DFHack 53.16-r3 y los scripts de 7f7a2c2. Los hashes exactos se conservan en [comparacion-10min.json](comparacion-10min.json).
* Las peticiones de inicio y final se enviaron concurrentemente a los puertos RPC de cada partida. El controlador usó un reloj monotónico y programó el final a los 600 segundos de la primera petición de inicio. Se registró una muestra por minuto con [live_resources.lua](../live_resources.lua). Los procesos quedaron detenidos al terminar.
* Ambos buscadores solicitaron un sitio de 3×2, Savagery=0 y ausencia de acuíferos. Ambas partidas tenían cámara y sonido desactivados, FPS_CAP=100 y G_FPS_CAP=20. C++ eligió Prepare Carefully y Lua eligió Play now. Se conservaron las provisiones que eligió cada versión.

| Versión | Inicio | Final | Segundos entre muestras | Ticks de simulación | Días del juego |
| --- | --- | --- | --- | --- | --- |
| C++ 0.47.05 | 31/12/2026 11:24:13 UTC | 31/12/2026 11:34:14 UTC | 601 | 41833 | 34.86 |
| Lua 53.16 | 31/12/2026 11:24:13 UTC | 31/12/2026 11:34:14 UTC | 601 | 40106 | 33.42 |

El intervalo entre las peticiones de inicio y final fue de 600,015 segundos en C++ y 600,005 en Lua. Cada petición tardó entre 0,75 y 1,04 segundos en completarse. Las marcas de las muestras tienen resolución de un segundo y ambas muestran 601 segundos transcurridos. No se añadieron minutos de generación del mundo ni de preparación del plano al intervalo cronometrado.

## Existencias y capacidad instalada

| Medida | C++ inicial | C++ final | Cambio C++ | Lua inicial | Lua final | Cambio Lua |
| --- | --- | --- | --- | --- | --- | --- |
| Ciudadanos vivos | 7 | 7 | +0 | 7 | 7 | +0 |
| Camas terminadas | 0 | 0 | +0 | 0 | 3 | +3 |
| Talleres terminados | 0 | 5 | +5 | 0 | 4 | +4 |
| Bebidas | 60 | 52 | -8 | 60 | 128 | +68 |
| Comidas preparadas | 0 | 19 | +19 | 0 | 30 | +30 |
| Plantas | 15 | 14 | -1 | 30 | 15 | -15 |
| Carne | 15 | 0 | -15 | 15 | 0 | -15 |
| Pescado crudo y preparado | 15 | 10 | -5 | 15 | 0 | -15 |
| Huevos | 0 | 0 | +0 | 0 | 0 | +0 |
| Queso | 0 | 0 | +0 | 0 | 0 | +0 |
| Semillas | 30 | 26 | -4 | 30 | 39 | +9 |
| Troncos | 0 | 0 | +0 | 62 | 244 | +182 |
| Piedras y menas | 0 | 25 | +25 | 0 | 84 | +84 |
| Barras de metal | 0 | 0 | +0 | 0 | 0 | +0 |
| Bloques | 0 | 0 | +0 | 0 | 4 | +4 |
| Mecanismos | 0 | 2 | +2 | 0 | 0 | +0 |

Los datos por minuto están en [C++](recursos-cpp-10min.tsv) y [Lua](recursos-lua-10min.tsv).

## Alcance del resultado

* Fue una ejecución por versión, en mundos, terrenos y versiones de Dwarf Fortress distintos. C++ empezó en el año 250, tick 16801. Lua empezó en el año 5, tick 19028, unos 1,86 días después del desembarco nominal. Lua ya tenía 62 troncos y 30 plantas. C++ tenía cero troncos y 15 plantas. El resto de equipo y oficios tampoco se normalizó.
* Diez minutos reales permiten comparar el resultado de estas dos ejecuciones con su velocidad efectiva de simulación. Las versiones avanzaron diferentes cantidades de tiempo del juego. Esta medición combina estrategia, rendimiento, pausas y diferencias entre mundos.
* El equipo tenía dos procesadores lógicos. Compartían CPU las dos partidas, el ensayo independiente de supervivencia y otros procesos del entorno. No se detuvieron esos procesos. C++ utilizó X11 con Xvfb y Lua utilizó SDL dummy. Los límites de FPS no garantizan el mismo rendimiento efectivo.
* El observador suma las unidades de cada pila. Excluye objetos eliminados, marcados para borrar, de comerciantes e incorporados a edificios o construcciones. Incluye objetos reservados, prohibidos y marcados para tirar. Las cifras describen existencias físicas y pueden incluir materiales inaccesibles. Las plantas no son todas comestibles. Las piedras incluyen menas. Las barras excluyen jabón y otros materiales no metálicos.
* Las camas y talleres cuentan edificios terminados. No prueban que un dormitorio tenga propietario o que un taller esté produciendo. Los ciudadanos se cuentan vivos al observarlos. La comparación no incluye un registro individual de muertes.
* El observador solo lee inventarios y edificios. Los comandos prepare, start y finish controlan la pausa. No cambian recursos, órdenes, trabajos ni el reloj de simulación.

## Repetición

Copiar test/live_resources.lua a hack/scripts/live_resources.lua en cada instalación y usar directorios de registro nuevos. Ejecutar live_resources prepare antes de activar el bot. Esperar a que ambos mapas estén cargados y preparados. Registrar live_resources start en ambas partidas al mismo tiempo, tomar muestras con etiquetas minute_1 a minute_9 y registrar live_resources finish al cumplirse 600 segundos medidos con un reloj monotónico. Conservar las provisiones iniciales, las versiones y las diferencias de configuración junto al resultado.

El recuento y el control de pausa tienen pruebas con mocks en [test_live_resources.lua](../test_live_resources.lua). La misma versión del observador se ejecutó además en los dos DFHack reales durante esta medición. Pasaron las ocho suites de Lua, incluida la nueva del observador. Después de registrar el resultado se solicitaron guardados en ambas instalaciones y se verificó la presencia de world.sav. Los procesos de la comparación se cerraron para liberar recursos. Esos guardados posteriores no sustituyen las muestras del final cronometrado.
