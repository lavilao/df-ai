# Pruebas de df-ai en DF Classic 53.16 y DFHack 53.16-r3

Se usaron partidas locales independientes con siete enanos y un mundo generado previamente. El observador no añade objetos ni asigna trabajos. Para repetir la medición, copiar live_survival.lua y live_checkpoint.lua de test a hack/scripts y ejecutar en el menú principal

    live_survival
    enable df-ai
    setfps 1500

Cada fila de los TSV empieza por año, tick del año y evento. Los campos siguientes dependen del evento.

* daily guarda población, alimentos sin preparar, comidas preparadas, bebidas, semillas, plantas, barriles libres, camas terminadas, tareas generales, tareas de mobiliario, tareas bloqueadas, trabajos suspendidos y órdenes del gestor. Las reservas son las disponibles según el último recuento del bot. Pueden fluctuar al reservar ingredientes o trasladar pilas.
* housing registra dormitorios reservados por el plan, zonas asignadas al propietario previsto, tareas de cama, tareas de trampa de jaula y tareas de mobiliario cuyo último estado indica un fallo. Se añadió al observador después de iniciar la partida de supervivencia.
* workshop registra taller, ID, x, y, z, fase, fase máxima, trabajo, reacción e ID de trabajo. El observador comprueba que el trabajo tiene un trabajador asignado.
* uses registra los mismos datos del taller y el contador de usos. Su incremento posterior sirve para comprobar actividad efectiva.
* PlantSeeds y HarvestPlants registran el ID del trabajo y las coordenadas. arrival y death registran el ID de la unidad.

## Talleres y bebidas (#3 y #6)

En produccion-53.16.tsv se repusieron los archivos de planos que faltaban en el directorio de prueba al inicio. El planificador reintentó la colocación. Después, el bot realizó la producción sin intervención. El acceso estaba en z=174. Las cuatro instalaciones quedaron bajo tierra.

| Taller | ID | Coordenadas | Fase | Trabajo | Tick de asignación | Tick con incremento de usos |
| --- | --- | --- | --- | --- | --- | --- |
| Carpintería | 3 | 62,42,173 | 3/3 | MakeBarrel | 30650 | 32400 |
| Destilería | 12 | 74,50,171 | 3/3 | BREW_DRINK_FROM_PLANT | 49850 | 51600 |
| Cocina | 13 | 70,50,170 | 3/3 | PrepareMeal | 51050 | 52800 |
| Mampostería | 20 | 70,42,173 | 3/3 | ConstructBlocks | 63650 | 66000 |

La destilería trabajó en los ticks 49850, 58750, 69550 y 86450. Hubo cosechas desde 57950 y resiembra en la misma casilla en 59650. Entre 86400 y 88800 las bebidas disponibles pasaron de 83 a 106, las semillas de 31 a 35 y los barriles de 7 a 6. Al empezar el verano quedaban 102 bebidas y 32 semillas. El segundo registro, autonomia-53.16.tsv, empezó desde el menú con todos los archivos instalados. Es una comprobación independiente de reposición. Estos extractos no acreditan todavía un año de supervivencia.

## Guardado y recarga (#9)

En otra partida se ejecutó live_checkpoint save durante la excavación. Tras reiniciar el juego se cargó el autoguardado sin activar el bot y se ejecutó live_checkpoint check. Se reactivó el bot y se repitió la prueba con construcciones pendientes. Cada comparación incluyó el estado persistido completo y la secuencia de órdenes con sus identificadores. La segunda comparación por cada guardado deserializó y volvió a serializar las salas, accesos, mobiliario, asignaciones, tareas y entrada.

| Salas en excavación | Edificios en construcción | Resultado de la recarga |
| --- | --- | --- |
| 15 | 0 | Matched 271 rooms 79 tasks 25 orders |
| 12 | 3 | Matched 271 rooms 81 tasks 25 orders |

La activación entre ambas pruebas conservó las 271 salas y las 25 órdenes. El número de tareas cambió al avanzar la simulación. Por eso la comparación exacta se hace antes de reanudarla.

## Dos temporadas de cultivo (#5)

La parcela 1 (66–68,38–40,173) llegó a fase 3/3. El juego confirmó MUSHROOM_HELMET_PLUMP para las cuatro estaciones en el tick 126327. En primavera se observó la secuencia de siembra, cosecha y resiembra en 66,38,173 (26550, 57950 y 59650). En verano, tras el cambio de estación del tick 100800, se cosechó en 66,40,173 en 114950 y se volvió a sembrar allí en 115350. En el tick 130800 quedaban 35 semillas libres. El recuento de semillas es global.

En la parcela de roca de 58,54,169, el primer riego dejó barro en una de las nueve casillas. El máximo observado fue 1/7 de profundidad dentro y 0/7 en el perímetro al inspeccionarla en el tick 126327. La cobertura completa de barro sigue pendiente de verificación.

## Simulacro de alerta (#21)

En una copia de prueba con 15 habitantes, tres de ellos militares, se activó el refugio de df-ai y se midieron las posiciones de los civiles con dfhack.burrows.isAssignedTile. La superficie estaba en z=174. El recuento de tareas incluye comer y beber.

| Tick del año 5 | Alerta | Civiles en el refugio | Civiles con tarea |
| --- | --- | --- | --- |
| 354681 | Antes de activarla | 2/12 | 4 |
| 354883 | Activa | 8/12 | 1 |
| 355087 | Activa | 10/12 | 0 |
| 356842 | Desactivada | 8/12 | 0 |
| 357164 | Desactivada | 4/12 | 6 |

En 355087 los doce estaban bajo tierra. El número dentro de las casillas del refugio varió mientras atravesaban los pasillos. Tras desactivar la alerta, el ciudadano 132 volvió a ConstructDoor, el 286 a PrepareRawFish y el 315 a Fish.

La prueba militar usó una unidad silvestre visible como objetivo de simulacro. En el tick 354681 se verificó que la escuadra 0 recibió una sola orden con el objetivo 401 y que la retirada dejó cero órdenes en el mismo tick, antes de cualquier ataque. La detección de invasores, las amenazas simultáneas, las órdenes del jugador y los cambios manuales de alerta se prueban con dobles en unit_fixes.lua. No se simuló una invasión completa en la partida.

## Riego de roca subterránea (#4)

En otra fortaleza de ensayo se inspeccionó la parcela 257 en el tick 356843 del año 5. Las nueve casillas eran STONE, con depósitos de MUD de 25 en ocho casillas y 75 en la central. La parcela estaba en fase 3/3. El estanque temporal 169, situado en (60,52,169), tenía active y keep_filled desactivados. Profundidad comprobada en la parcela y el perímetro, en z=168, con x de 58 a 62 e y de 50 a 54, en séptimos de casilla.

| y | 58 | 59 | 60 | 61 | 62 |
| --- | --- | --- | --- | --- | --- |
| 50 | 0 | 0 | 0 | 0 | 0 |
| 51 | 0 | 0 | 0 | 0 | 0 |
| 52 | 0 | 0 | 0 | 0 | 0 |
| 53 | 0 | 0 | 0 | 0 | 0 |
| 54 | 0 | 0 | 0 | 0 | 0 |

La escalera de acceso (62,52,168) también tenía 25 de barro, indicio de paso de agua. Seguía transitable (grupo 2272). La lectura final no mide la profundidad máxima durante el riego. Las pruebas de unit_fixes.lua cubren el corte con agua en el borde, al aumentar la cobertura o superar 1/7 en el interior, y la espera de evaporación antes de cultivar. Se reforzó el corte para desactivar la zona además de retirar la orden de llenado.

## Rescate de ciudadanos (#11)

En una fortaleza de prueba se preparó una jaula con un ciudadano y se dejó al juego ejecutar el traslado y la liberación. En la primera prueba se suministraron mecanismos y se corrigió la posición inválida del trabajo de enlace en curso. El ciudadano 131 estaba libre en el tick 366000 y volvió a HarvestPlants en 368442.

Se repitió la prueba con el código corregido, la palanca 30 y un segundo ciudadano. Se creó la jaula 3577 con el ciudadano 129 en el tick 368934. El bot esperó a que el taller produjera los mecanismos. Desde la creación de la jaula se observaron los trabajos sin intervenir.

| Tick del año 5 | Resultado |
| --- | --- |
| 372000 | Jaula asegurada en el edificio 322 |
| 382094 | LinkBuildingToTrigger en (68,44,172) |
| 382254 | El ciudadano 131 acepta el enlace |
| 383754 | Un único mecanismo enlazado |
| 383854 | El ciudadano 131 ejecuta PullLever |
| 383934 | Ciudadano 129 libre y enlace retirado |
| 386510 | Ciudadano 129 en (33,30,174), sin contenedor |
| 392454 | Ciudadano 129 de vuelta al trabajo en PrepareMeal |

Las otras doce jaulas ocupadas inicialmente seguían con sus ocupantes enjaulados tras ambos rescates. Las pruebas de regresión también introducen un invasor en la misma jaula justo antes de accionar la palanca y comprueban el veto ante mecanismos enlazados a otros edificios.

## Dormitorios reservados antes de excavar (#7 y #8)

En la partida de supervivencia, siete camas y cuatro mesas seguían en la cola en el tick 160800 del año 5. Lua buscaba room_zone_subtype como función global porque la declaración local aparecía después de su uso. Además, al reservar una habitación antes de excavar aún no existía una zona a la que asignar el propietario.

Se comprobó la corrección en una copia independiente de una fortaleza guardada al comienzo del año 6. Con el juego en pausa se restauró el plan y se ejecutó la comprobación de cada cama terminada. Los 15 dormitorios reservados carecían de zona inicialmente. Se crearon las zonas 340 a 354 y en las 15 coincidieron assigned_unit_id, el resultado de dfhack.buildings.getOwner y el ciudadano del plan. Al repetir la comprobación de las últimas 14 camas se conservaron sus identificadores de zona. La partida de supervivencia siguió ejecutándose con su versión inicial.

## Excavación y corte de agua (#10)

En una copia de ensayo se prepararon el terreno, los materiales, el hueco del pozo y una fuente de río artificial. Se aceleró la construcción de las dos palancas con build-now. El juego simuló el agua y ejecutó los trabajos de enlace y accionamiento. Esta prueba aísla el mecanismo hidráulico y no mide la selección automática de un río.

Con la escalera al oeste, dig_cistern designó primero (56,42,167) y después (55,42,167). En el tick 397610 del año 5 ambas casillas eran OpenSpace y el fondo en z=166 seguía intacto. Las palancas 334 y 335 tenían un enlace cada una, con las compuertas 332 y 333 respectivamente. El pozo 337 estaba terminado en (55,42,168).

Se ejecutó monitor_cistern cada diez ticks. Las profundidades son séptimos de casilla, medidos en (50,42,167) para la reserva y en (55,42) para los dos niveles del pozo. La última columna indica la orden solicitada o el estado observado.

| Año | Tick | Entrada | Salida | Reserva | Fondo | Superior | Acción |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 5 | 402654 | Abierta | Cerrada | 6 | 0 | 0 | Cerrar entrada |
| 6 | 84 | Cerrada | Cerrada | 7 | 0 | 0 | Abrir salida |
| 6 | 2954 | Cerrada | Abierta | 3 | 7 | 3 | Cerrar salida |
| 6 | 3684 | Cerrada | Cerrada | 3 | 7 | 3 | Abrir entrada |
| 6 | 4314 | Abierta | Cerrada | 6 | 7 | 3 | Cerrar entrada |
| 6 | 4624 | Cerrada | Cerrada | 7 | 7 | 3 | Abrir salida |
| 6 | 5324 | Cerrada | Abierta | 5 | 7 | 5 | Cerrar salida |
| 6 | 10034 | Cerrada | Cerrada | 6 | 7 | 6 | Aislado |
| 6 | 14224 | Cerrada | Cerrada | 6 | 7 | 6 | Aislado |

En el primer trasvase el controlador anterior quedó esperando con ambos niveles en 3/7. Se cargó la corrección en esa misma prueba antes del tick 2954. Al igualarse los niveles, el controlador ahora cierra la salida para poder volver a llenar la reserva. La profundidad máxima observada en el acceso (x de 48 a 58, y de 40 a 44, z=168) fue 0/7. En ninguna muestra estuvieron ambas compuertas abiertas a la vez. La comprobación final verificó la columna de agua bajo el pozo y la ausencia de trabajos pendientes en las palancas. No se observó a un ciudadano sacar agua.

## Primer año autónomo (#7)

La partida de supervivencia comenzó en el menú principal con los scripts de 19b3820 y un mundo existente. El bot seleccionó el sitio (96,163) de 3×2 y fundó la fortaleza. Desde el desembarco se usaron únicamente observadores de lectura. El juego siguió corriendo durante los avisos de invierno y el cambio de año. En supervivencia-53.16.tsv se conservan los eventos map, arrival, death y daily. La primera muestra corresponde al tick 16800 del año 5. Hasta el mismo tick del año 6 hay 337 muestras separadas por 1200 ticks, incluidos los dos extremos de los 336 días.

| Estación | Año | Tick | Habitantes | Alimentos | Comidas | Bebidas | Camas | Tareas bloqueadas | Trabajos suspendidos |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Desembarco | 5 | 16800 | 7 | 30 | 0 | 60 | 0 | 0 | 0 |
| Fin de primavera | 5 | 99600 | 7 | 3 | 18 | 114 | 7 | 70 | 0 |
| Fin de verano | 5 | 200400 | 15 | 1 | 35 | 112 | 15 | 334 | 0 |
| Fin de otoño | 5 | 301200 | 21 | 4 | 41 | 119 | 21 | 404 | 0 |
| Fin de invierno | 5 | 402000 | 21 | 10 | 42 | 130 | 27 | 362 | 0 |
| Segunda primavera | 6 | 0 | 21 | 9 | 42 | 129 | 28 | 363 | 0 |
| Aniversario | 6 | 16800 | 21 | 18 | 46 | 110 | 28 | 354 | 0 |

Llegaron ocho migrantes entre los ticks 144000 y 147600 y otros seis entre 256800 y 259200. El registro del juego confirmó las dos oleadas. Los 21 ciudadanos seguían vivos al aniversario. No se observaron bajas por hambre, sed ni otras causas. Las reservas diarias mínimas fueron 19 alimentos y comidas en conjunto y 50 bebidas.

Las camas cuentan edificios terminados. En los controles del verano, otoño e invierno había 15, 21 y 21 dormitorios reservados, respectivamente, y ninguno con propietario efectivo en el juego. El apartado de dormitorios describe la corrección probada aparte. La cola de tareas bloqueadas incluye esperas de materiales. En el tick 306299 había 302 trampas esperando mecanismos y 53 puertas pendientes. El plano carecía de taller de mecánica. Desde f1cc223 el planificador comprueba que exista uno antes y después de eliminar salas sobrantes. Estos cambios posteriores no se cargaron en esta partida.

## Año y medio de supervivencia (#8)

El registro llega al tick 218400 del año 6, con 505 muestras diarias para 504 días completos. El único ciudadano nuevo desde el primer aniversario apareció en el tick 42000 del año 6. El registro del juego confirma un nacimiento. Al terminar el segundo verano había 22 habitantes, 29 alimentos, 49 comidas, 137 bebidas y 42 camas. Había 25 tareas generales y 354 de mobiliario, con 373 bloqueadas en total. No se registraron bajas.

En el tick 161261 del año 6 una interrupción externa dejó abierto el menú de opciones. Se cerró para reanudar la simulación sin cambiar órdenes, recursos ni el reloj del juego. Las muestras diarias se mantienen a intervalos de 1200 ticks. Este tramo incluye esa intervención de interfaz.

### Interrupción y repetición del ensayo

El 31 de diciembre de 2026 a las 10:58 UTC se comprobó que el proceso anterior había terminado y que su instalación en /tmp/dfyears ya no existía. El registro conservado en el repositorio acredita 504 días, con 22 ciudadanos y ninguna baja. La última muestra, en el tick 218400 del año 6, contiene 23 alimentos, 50 comidas, 130 bebidas, 44 camas, 29 tareas generales y 356 de mobiliario. De ellas, 373 estaban bloqueadas. Los tres años siguen pendientes.

Se inició otra fortaleza desde el menú, en el mismo mundo y sitio (96,163), con los scripts de aea8520 y siete fundadores en el tick 16800 del año 5. El menú del juego también ofrece guardados del directorio global aunque se use el modo portátil. Se fijó embark_continue_fort a false para iniciar una fortaleza nueva. Los intentos previos que cargaron ese guardado se archivaron aparte y se excluyen del ensayo.

La repetición usa DF Classic 53.16 y DFHack 53.16-r3, cámara desactivada, límite de 1500 FPS y autoguardado estacional. La instalación, los registros y los guardados están en /workspaces/df-ai-runtime/survival. Se solicitó además un primer guardado con quicksave y se verificó save/autosave 1/world.sav. run.json conserva el commit, los hashes de los scripts y el objetivo del año 8, tick 16800. monitor.py observa el proceso y actualiza progress.json cada 30 segundos. La medición se contabiliza por separado del ensayo anterior. La primera fila daily se escribió antes del primer recuento de existencias del bot y contiene ceros transitorios. Desde el tick 18000 aparecen las reservas iniciales de 30 alimentos y 60 bebidas.

### Primer otoño del ensayo repetido

El corte del 31 de diciembre de 2026 a las 11:46 UTC conserva 220 muestras diarias consecutivas hasta el tick 279600 del año 5. Acredita 219 días completos desde el desembarco. Los [eventos](supervivencia-53.16-repeticion.tsv) y el [manifiesto de la ejecución](supervivencia-53.16-repeticion.json) pertenecen a la repetición con aea8520. No se suman a los 504 días de la partida anterior. Los hashes de los scripts instalados seguían coincidiendo con el manifiesto inicial.

Llegaron siete ciudadanos entre los ticks 141600 y 142800 y otros cinco entre 237600 y 243600. El registro del juego contiene dos avisos de llegada de migrantes. El observador detectó una baja, la unidad 131 en el tick 141600, y devolvió NONE como causa. El registro del juego informa de un derrumbe en la superficie y del hallazgo del contable Sibrek Zoneddud aplastado. Esos avisos no identifican qué originó el derrumbe.

En la última muestra había 18 ciudadanos vivos, siete alimentos, 44 comidas preparadas, 103 bebidas y 17 camas terminadas. Había 18 dormitorios reservados y 17 con propietario efectivo, además de una cama pendiente. Las colas contenían 14 tareas generales y 280 de mobiliario, incluidas 208 trampas de jaula. Había 287 tareas bloqueadas, ningún trabajo suspendido y 31 órdenes del gestor. Las reservas mínimas, excluida la primera muestra transitoria, fueron 20 alimentos y comidas en conjunto y 45 bebidas.

Durante este tramo se ejecutó la comparación independiente de diez minutos. Las partidas compartieron CPU y avanzaron a ritmos distintos. Después de cerrarlas se verificó que la fortaleza de supervivencia seguía avanzando. El primer monitor terminó con código 143 y se inició otro proceso de lectura tras comprobar que ya no estaba ejecutándose. El nuevo monitor continúa sobre el mismo registro, sin reiniciar la partida ni cambiar su estrategia. La instalación y los guardados estacionales permanecen en /workspaces/df-ai-runtime/survival. El objetivo de tres años sigue pendiente.

## Acceso a la mina (#8)

En el tick 254022 del año 6, el planificador consideraba excavada la entrada del puesto de avanzada en (99,17,174). La trampilla 13 ocupaba un arbusto en (104,18,174). Debajo quedaba una pared oculta con una orden de escalera. La comprobación anterior solo detectaba suelo intacto. La corrección exige una escalera descendente o de doble sentido antes de dar la excavación por terminada y antes de construir una trampilla pendiente. Las trampillas ya instaladas se conservan.

En una partida aparte en el mismo sitio se designó a mano una escalera en el arbusto de (104,18,174). En el tick 18355 del año 5 ya existía el trabajo 39 y la designación había desaparecido. En el tick 20400 la casilla era SoilStairD. Con los módulos corregidos se comprobó que esa escalera permitía completar la sala. En (101,18,174), otra prueba aislada del planificador bloqueó la trampilla cuando aún había un arbusto. La sala siguió pendiente mientras existía el trabajo 224 de excavación. La prueba cubre la entrada y no verifica el recorrido hasta el fondo de la mina.

### Segundo aniversario y fallo al reanudar (#8)

El registro original alcanzó 752 días, hasta el año 7, tick 112800, con 753 muestras diarias consecutivas. El proceso ya había terminado al comprobarlo a las 13:01 UTC del 31 de diciembre de 2026. Se conservó el registro completo antes de intentar la recuperación. Los scripts del bot siguen coincidiendo con los hashes iniciales. Durante el año 5, tick 290622, se redujo el límite gráfico de 50 a 5 FPS para reducir la carga de renderizado. El límite de simulación siguió en 1500 FPS.

Se observaron tres bajas. Además del contable aplastado, Atír Asmelaban perdió la razón tras fallar un estado de ánimo extraño y apareció muerto por deshidratación. Litast Amugobok sufrió melancolía después de otro estado de ánimo extraño fallido y también apareció muerto por deshidratación. Estas causas proceden del registro del juego. El observador devolvió NONE. El recuento de ciudadanos de DFHack excluye a los que han perdido la razón aunque sigan vivos, por lo que una reducción de esa columna no demuestra por sí sola otra muerte.

Al recuperar el autoguardado del año 7, tick 100800, se restauraron 387 salas y 141 pasillos. Varios intentos terminaron antes del siguiente día. GDB capturó SIGSEGV en jlfunc_make::get_labor, llamado por probe_labor_observation de autolabor. La instrucción que falló lee el primer elemento del vector de filtros de materiales del trabajo. La [traza](autolabor-53.16-r3-crash.txt) conserva esa evidencia. Por tanto, el fallo reproducido es del plugin nativo de DFHack. La causa de la terminación inicial no quedó registrada.

El autoguardado retrocede diez días respecto al último registro. Esos días se mantienen como evidencia del primer tramo y se deberán excluir al unir la continuación. Los intentos de recarga están archivados en el directorio de ejecución. No acreditan progreso adicional. El objetivo de tres años continúa pendiente y el issue #8 permanece abierto.

Al terminar el tramo original había 39 ciudadanos, 90 alimentos sin preparar, 68 comidas preparadas y 168 bebidas. Había 30 camas terminadas, 32 dormitorios reservados y 30 con propietario asignado. Las colas contenían nueve tareas generales y 170 de mobiliario, con 176 tareas bloqueadas, ningún trabajo suspendido y 35 órdenes del gestor. De las tareas de mobiliario, 168 eran trampas de jaula. El registro del juego contiene cancelaciones reiteradas de carga de trampas por falta de jaulas vacías. Se observaron 43 ciudadanos distintos desde el desembarco, incluidos los siete fundadores. Las altas incluyen un nacimiento y las llegadas de migrantes.

La continuación usa un [parche local de autolabor](autolabor-53.16-r3.patch) sobre el código de DFHack 53.16-r3, commit 0bf381cc1615656acf756e6e67573fffca715125. Comprueba que existan el taller y el primer filtro de materiales antes de leerlos. Se compiló únicamente el plugin y se conservó una copia del binario anterior. Con autolabor en modo legacy activo, el juego superó el tick 103200 del año 7. Los scripts de df-ai no cambiaron. Este cambio de dependencia forma parte de las condiciones de la continuación y limita la conclusión sobre la distribución original de DFHack.

Al reanudar, el observador conserva los identificadores de ciudadanos conocidos antes del autoguardado, incluidos los supervivientes que han perdido la razón. Así evita contar de nuevo las altas y puede observar sus bajas posteriores. Las muestras diarias se alinean a múltiplos de 1200 ticks. La instantánea inicial de la recarga coincide con un día ya observado y se debe deduplicar al publicar la serie unida. El reloj y los recursos del juego no se modificaron.

### Tres años completados (#8)

El 31 de diciembre de 2026 a las 19:06:51 UTC terminó la continuación en el año 8, tick 16802. La muestra final del tick 16800 acredita 1008 días desde el desembarco. Se verificó el guardado terminado en save/autosave 2 y los hashes de sus 24 archivos. El bot quedó desactivado y la partida en pausa.

El [informe final](supervivencia-3-anos.md) reúne aniversarios, altas, nacimiento, cuatro bajas, reservas y bloqueos prolongados. La serie unida conserva 1007 muestras para 1009 instantes diarios esperados. Excluye los tramos repetidos en las tres recuperaciones y declara dos muestras sin observación. Los scripts de df-ai conservaron sus hashes iniciales. La conclusión corresponde a DFHack con el parche local de autolabor y al límite gráfico de 5 FPS descritos arriba.

Al terminar había 52 ciudadanos vivos, 594 alimentos sin preparar, 72 comidas, 181 bebidas y 39 dormitorios con propietario. Otro enano vivo había perdido su condición de ciudadano al entrar en furia. Seguían pendientes 168 trampas de jaula. Superar los tres años permite completar la validación de duración. La planificación de materiales, los estados de ánimo extraños y la ampliación de dormitorios requieren mejoras estratégicas posteriores.
