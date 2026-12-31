# Tres años de supervivencia en DF 53.16

El ensayo alcanzó el año 8, tick 16800, desde el año 5, tick 16800. Son 1008 días de Dwarf Fortress. La fortaleza sobrevivió con cuatro bajas registradas. La prueba permite cerrar la validación de duración del issue #8 y deja problemas de estrategia documentados.

## Condiciones y límites

* DF Classic 53.16 y DFHack 53.16-r3. Scripts de df-ai del commit aea852087d3d7b31f459377c0c87437bd4f2f703. Los 14 hashes instalados coincidieron al finalizar con los del inicio. Los cambios posteriores del repositorio no se incorporaron a esta partida.
* Mismo mundo y sitio (96,163), siete fundadores. Este registro pertenece a la repetición. No suma los 504 días del ensayo anterior.
* La ejecución tuvo interrupciones. La primera recuperación volvió del año 7, tick 112800, al autoguardado del tick 100800. Después del reinicio del servidor, la segunda volvió del tick 259200 al tick 201600. Una interrupción del turno terminó el tercer tramo en el tick 396000. Se volvió al autoguardado del tick 302400. Se excluyeron los 10, 48 y 78 días repetidos de la serie unida. Los archivos originales permanecen en los directorios recovery de la instalación de prueba y el primer tramo de 752 días también está en el historial Git, commit a17ff82. La última continuación solicitó guardados adicionales cada diez días del juego para limitar pérdidas ante otra interrupción.
* Se corrigió localmente un SIGSEGV del plugin nativo autolabor al consultar filtros de materiales vacíos. Se reconstruyó el plugin desde DFHack 53.16-r3, commit 0bf381cc1615656acf756e6e67573fffca715125. El [parche](autolabor-53.16-r3.patch) y la [traza](autolabor-53.16-r3-crash.txt) están conservados. La conclusión de tres años corresponde a esta dependencia parcheada. El paquete original de DFHack no completó el ensayo.
* El límite gráfico se redujo de 50 a 5 FPS durante el año 5, tick 290622. Se restableció a 5 FPS al reanudar. El límite de simulación siguió en 1500 FPS. La máquina compartía CPU con otros procesos. No se alteraron recursos, órdenes ni el reloj del juego para ayudar a la fortaleza.
* Hay 1007 muestras diarias para 1009 instantes esperados. Faltan las del año 7, ticks 202800 y 204000, porque enable df-ai reanudó el juego antes de instalar el observador en la segunda recuperación. Esas reservas no se interpolaron. Las demás muestras están alineadas a días de 1200 ticks y no se repiten.
* Al terminar se escribió el informe, se desactivó el bot y se solicitó pausa y guardado en el tick 16802. La última muestra analizada corresponde al tick 16800. Los observadores, hashes, recuperaciones y el control de finalización están descritos en el [manifiesto](supervivencia-53.16-repeticion.json).

## Estado en los aniversarios

| Días | Ciudadanos | Alimentos sin preparar | Comidas | Bebidas | Camas | Tareas generales | Mobiliario | Bloqueadas | Órdenes del gestor |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 336 | 18 | 13 | 47 | 101 | 18 | 10 | 214 | 220 | 31 |
| 672 | 25 | 66 | 56 | 121 | 27 | 8 | 168 | 174 | 34 |
| 1008 | 52 | 594 | 72 | 181 | 39 | 9 | 169 | 175 | 72 |

La primera instantánea se tomó antes del recuento de existencias y contiene ceros transitorios. Al día siguiente se observaron las provisiones iniciales de 30 alimentos y 60 bebidas. Excluida esa primera instantánea, el mínimo diario fue de 20 alimentos y comidas en conjunto y 45 bebidas. Estos recuentos proceden de stocks.count_free del bot y no sustituyen una auditoría de acceso físico a cada objeto.

## Migraciones, nacimiento y bajas

Se observaron 57 identificadores distintos, incluidos los siete fundadores, una niña nacida en la fortaleza y 49 altas de otros ciudadanos asociadas a las llegadas de migrantes. La niña, unidad 364, nació en el año 7, tick 66596, y apareció en la muestra del tick 67200. El registro del juego confirma el nacimiento. La tabla cuenta las altas observadas por estación y conserva el nacimiento separado.

| Año | Estación | Altas posteriores a los fundadores | Nacimientos incluidos |
| --- | --- | --- | --- |
| 5 | Verano | 7 | 0 |
| 5 | Otoño | 5 | 0 |
| 6 | Primavera | 3 | 0 |
| 6 | Verano | 3 | 0 |
| 6 | Otoño | 4 | 0 |
| 7 | Primavera | 14 | 1 |
| 7 | Verano | 8 | 0 |
| 7 | Otoño | 6 | 0 |

| Unidad | Primera muestra de muerte | Nombre en el registro del juego | Causa observada |
| --- | --- | --- | --- |
| 131 | Año 5, tick 141600 | Sibrek Zoneddud | Aplastado, tras un aviso de derrumbe en la superficie. No se identificó el origen del derrumbe. |
| 132 | Año 6, tick 175200 | Atír Asmelaban | Deshidratación después de perder la razón tras un estado de ánimo extraño fallido. |
| 134 | Año 7, tick 57600 | Litast Amugobok | Deshidratación después de sufrir melancolía tras un estado de ánimo extraño fallido. |
| 363 | Año 7, tick 370800 | Catten Bêngengcog | Deshidratación después de sufrir melancolía tras un estado de ánimo extraño fallido. |

Las causas están tomadas del registro del juego. La API consultada por el observador devolvió NONE en las cuatro muertes. Al terminar había 52 ciudadanos vivos según DFHack y otro enano vivo que había entrado en furia, Ubbul Mörullikot, unidad 247. DFHack dejó de contarlo como ciudadano al perder la razón. Por ello, 57 altas menos cuatro muertes equivalen a 53 supervivientes y no contradicen la columna de 52 ciudadanos. Las tres muertes por deshidratación ocurrieron con bebidas disponibles en el recuento del bot. Ese dato no demuestra que las víctimas pudieran o quisieran beber.

El [detalle final por unidad](supervivencia-ciudadanos.tsv) comprueba ese balance en el tick 16802. Sus nombres están traducidos al inglés por la API de DFHack. El [informe del bot](supervivencia-informe-final.txt) muestra 51 ciudadanos porque su gestor de población excluye a los bebés. El observador incluye a la niña y registra 52.

## Colas, vivienda y bloqueos

En el último día había 9 tareas generales y 169 de mobiliario, con 175 tareas bloqueadas, 0 trabajos suspendidos y 72 órdenes del gestor. Los instantes diarios y las tareas asignadas a talleres están en el [TSV](supervivencia-53.16-repeticion.tsv). Una asignación no demuestra que ese trabajo haya terminado. Las filas uses registran por separado cambios del contador de uso de los talleres.

La cola mantuvo 168 trampas de jaula pendientes desde el año 6, tick 265200. Al final seguía con esa cantidad, más de un año después. El registro del juego repite cancelaciones de carga por falta de jaulas vacías. No hubo una paralización total de la fortaleza, ya que siguieron las migraciones, el consumo, la producción y el aumento de camas. La planificación de trampas sí quedó bloqueada durante un periodo prolongado.

La última fila housing indica 39 dormitorios reservados y 39 con propietario efectivo. Había 0 camas pendientes en la cola. La diferencia frente a los ciudadanos vivos muestra que ampliar y asignar dormitorios sigue siendo una debilidad. El cero de trabajos suspendidos no equivale a cero esperas de materiales.

## Prioridades estratégicas que deja la prueba

1. Vincular la construcción de trampas a las existencias y producción de jaulas y mecanismos. Limitar el trabajo pendiente para que la defensa no acumule cientos de tareas sin materiales.
2. Reservar capacidad y materiales para los estados de ánimo extraños. Registrar el taller reclamado y el material que falta antes de que fallen.
3. Dimensionar dormitorios a partir de ciudadanos sin habitación y de las oleadas recientes. Verificar propietarios efectivos, además de edificios terminados.
4. Investigar la seguridad de las excavaciones que precedieron al derrumbe. La causa exacta sigue sin demostrarse.

Estas prioridades son conclusiones del ensayo. No se cambiaron esas estrategias durante la medición. El resultado acredita supervivencia con las condiciones e intervenciones descritas y no demuestra una estrategia óptima.
