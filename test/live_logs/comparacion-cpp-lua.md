# df-ai en C++ y Lua durante la primera primavera

La [comparación de diez minutos reales](comparacion-10min.md) corresponde a otras dos fortalezas ejecutadas en paralelo y conserva sus recursos iniciales y finales. Este documento compara la primera primavera mediante tiempo del juego.

En estas dos fortalezas la cámara siguió a los siete fundadores con la misma cadencia. Al entrar en verano, C++ tenía seis camas más. Lua tenía dos talleres más y 80 bebidas más. Cada versión se ejecutó una vez en un mundo distinto, por lo que estas diferencias describen las partidas y no permiten atribuir una ventaja al lenguaje ni al algoritmo.

## Partidas y medición

* C++ en DF Classic 0.47.05 para Linux de 64 bits con DFHack 0.47.05-r8. Se usó el binario [df-ai.plug.so de la publicación 0.47.05-r8](https://github.com/lavilao/df-ai/releases/tag/0.47.05-r8) y sus planos. El SHA-256 del complemento fue `1a7a1fd83dbfb4921ec0148f3c5cf07fc007c2adcf2c0fdde08eb87e76f35458`. El comando `ai version` identificó la compilación como 0.47.05-r1-102-g701ea36e. El bot generó un mundo, buscó el sitio y eligió «Prepare Carefully» en el año 250.
* Lua en DF Classic 53.16 para Linux con DFHack 53.16-r3 y los scripts de fb3bba8. Se usó el primer mundo ya generado y el buscador eligió el sitio (96,163) en el año 5. El bot seleccionó «Play now». Se descartó una ejecución interrumpida antes de terminar la primavera y se volvió a iniciar desde el menú con los scripts definitivos.
* Ambos asentamientos eran de 3×2 y comenzaron en el tick 16800 con siete ciudadanos. No se normalizaron el terreno, los oficios, el equipamiento, las opciones del buscador ni los planos. Se comparó tiempo del juego, sin medir rendimiento de CPU.

Para repetir la observación, copiar [live_compare.lua](../live_compare.lua) a hack/scripts en cada instalación, empezar con un archivo df-ai-compare.tsv vacío, ejecutar `live_compare` una sola vez y activar el bot con `enable df-ai`. La cámara debe estar habilitada. Se puede iniciar el observador con el mapa abierto. En C++ se inició en el tick 21771 y en Lua estaba activo desde el menú. Se guardaron los datos hasta el tick 100900 en [C++](comparacion-cpp-0.47.05.tsv) y [Lua](comparacion-lua-53.16.tsv).

Cada fila empieza por año, tick y evento. Las filas `daily` contienen ciudadanos vivos, camas terminadas, talleres terminados, bebidas, comidas preparadas y órdenes del gestor. Se suman las pilas de DRINK y FOOD del mapa, salvo objetos eliminados o marcados para borrar. El recuento incluye existencias reservadas y excluye ingredientes crudos. Las órdenes pendientes no miden la producción terminada.

Cada día dura 1200 ticks. Hay 67 días comunes con índice de 18 a 84, ambos incluidos, tomando la parte entera del tick dividido por 1200. La primera muestra difiere en 171 ticks entre versiones y el resto en 71.

| Día | Versión | Habitantes | Camas | Talleres | Bebidas | Comidas | Órdenes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 18 | C++ | 7 | 0 | 2 | 60 | 0 | 35 |
| 18 | Lua | 7 | 0 | 0 | 60 | 0 | 26 |
| 28 | C++ | 7 | 2 | 2 | 60 | 0 | 34 |
| 28 | Lua | 7 | 0 | 1 | 60 | 0 | 26 |
| 42 | C++ | 7 | 6 | 4 | 53 | 0 | 37 |
| 42 | Lua | 7 | 2 | 7 | 103 | 30 | 26 |
| 56 | C++ | 7 | 9 | 6 | 49 | 0 | 37 |
| 56 | Lua | 7 | 3 | 7 | 109 | 29 | 26 |
| 70 | C++ | 7 | 11 | 7 | 69 | 32 | 36 |
| 70 | Lua | 7 | 5 | 9 | 123 | 21 | 26 |
| 84 | C++ | 7 | 11 | 7 | 64 | 33 | 47 |
| 84 | Lua | 7 | 5 | 9 | 144 | 32 | 26 |

## Cámara y ayuda

Las filas `camera` guardan el ID seguido y el trabajo observado al cambiar de unidad, con muestreo cada 100 ticks. Un guion indica que no había trabajo en ese instante. Entre los ticks 21771 y 100800, excluidos los extremos y la lectura inicial de C++, se registraron 39 cambios por versión. Los 38 intervalos fueron de 2000 ticks en ambas. Ninguna selección repitió una de las tres anteriores. C++ siguió 14 veces la siembra y 7 la excavación Dig. Lua siguió 3 veces la siembra y 19 la excavación Dig.

El código original de [camera.cpp](../../camera.cpp) prioriza grandes amenazas, conflictos y ciudadanos según su actividad. No requiere una orden nueva para cambiar de objetivo. Las partidas confirman la rotación en condiciones ordinarias. La selección en combate, la omisión de objetivos ocultos y la prioridad de las tareas médicas se verificaron con pruebas unitarias.

Después de la medición se abrió gui/launcher en la fortaleza Lua. [live_launcher.lua](../live_launcher.lua) comprobó el panel de ayuda de df-ai y los 13 módulos. Se leyó además el texto en pantalla para df-ai y df-ai/camera. La orden de desactivar la cámara liberó la unidad 133 y al reactivarla siguió a la 129. Al simular la cancelación del seguimiento nativo en el tick 112680 se observó el estado de control manual y la siguiente selección en la muestra 115200.

## Seguimiento posterior en Lua

En el tick 106066 había cinco dormitorios asignados y el taller de mecánica registraba 21 usos. Dos dormitorios reservados seguían esperando excavación tras varios reintentos. En el tick 143400 se verificaron nueve zonas con el propietario previsto, incluidas esas dos. Llegaron cuatro migrantes y murió un fundador. El juego informó de un derrumbe en (19,58,179) en el tick 131738 y del hallazgo de la unidad 135 aplastada en (18,57,174) en el tick 132705. Estos avisos no identifican qué originó el derrumbe. La partida de supervivencia de los issues #7 y #8 es independiente.
