# Installing df-ai for Dwarf Fortress 53.16 (DFHack 53.16-r3)

## Planificación de fortalezas nuevas

El plan genérico reserva primero espacio subterráneo para carpintería, mampostería,
mecánica, cocina, destilería, dormitorio y una granja de alimentos. Si falta alguna de estas
salas, el bot reintenta la planificación sin omitir las comprobaciones del terreno.
El bot calcula automáticamente cuántos intentos dedicar a la expansión según
el tamaño del mapa. Reserva como máximo un 10 % para los exteriores aleatorios.
Las partidas con un plano guardado conservan su distribución.

## Instalación rápida (español)

**No hay nada que compilar** — df-ai es ahora un plugin 100% Lua.

1. Descarga `df-ai-53.16-r3.zip` desde la página de [**Releases**](../../releases)
   (o desde *Actions* → última ejecución → *Artifacts*).
2. Extrae el ZIP **dentro de tu carpeta de Dwarf Fortress** (la que contiene
   `hack/`). Debe quedar así:
   ```
   dwarf fortress/
   ├── hack/scripts/df-ai.lua
   ├── hack/scripts/df-ai/          (13 módulos .lua)
   ├── df-ai-blueprints/plans/      (generic01.json)
   ├── df-ai-blueprints/templates/  (82 plantillas de salas)
│   └── df-ai-blueprints/instances/ (instancias: talleres/almacenes tipados)
   └── ...
   ```
3. Arranca el juego con DFHack 53.16-r3 (Steam: simplemente lanzar el juego;
   Classic: ejecutar `dfhack` / `./Dwarf Fortress`).
4. En la consola de DFHack escribe:
   ```
   enable df-ai
   ```
5. Carga o crea una fortaleza. Al entrar al mapa verás
   `[df-ai] AI starting up` en la consola.
6. Consulta el estado con `df-ai` o `df-ai status`.

> **Embark automático (nuevo)**: con `enable df-ai` activo, df-ai conduce el
> flujo pre-fortaleza: título → crear mundo → worldgen → "Play now!" →
> tipo Fortress → selección de sitio → Embark → "Play Now". Sigue los
> mensajes `[df-ai embark]` en la consola. Para usar el buscador nativo en
> una instalación anterior, cambia `embark_mode` de `"quick"` a `"finder"` en
> `dfhack-config/df-ai.json` y revisa `embark_options`: `Savagery: 0` busca
> zonas tranquilas, mientras que `Savagery: 2` busca zonas salvajes.
> Si ya estás dentro de una fortaleza, `enable df-ai` arranca el AI al
> momento.

### Cámara y ayuda dentro del juego

Abre `gui/launcher` y escribe `df-ai` para consultar el panel de ayuda sin
ejecutar el comando. Las entradas `df-ai/…` describen los módulos internos.
Para cambiar el seguimiento con el bot activo usa `df-ai enable camera` o
`df-ai disable camera`. La preferencia se guarda en `dfhack-config/df-ai.json`.

La cámara elige una unidad visible cada 2000 ticks. Da prioridad a grandes
amenazas, combates y ciudadanos según su trabajo. Una orden de ataque puede
centrar la vista de inmediato en el objetivo. Si mueves la vista, el bot espera
2400 ticks antes de reanudar la rotación. Si eliges seguir una unidad o un
objeto, conserva tu selección. Consulta el seguimiento con `df-ai status`.

Si algo falla, copia el texto de error de la consola de DFHack y repórtalo
en [Issues](../../issues).

### Fallo conocido de autolabor al reanudar

En Linux Classic con DFHack 53.16-r3 se reprodujo un cierre inesperado al
reanudar un guardado con autolabor en modo legacy. El plugin nativo accedía
al primer filtro de materiales de un trabajo cuando el vector estaba vacío.
La continuación del ensayo usó un parche local de DFHack que comprueba
ese caso y la existencia del taller. El archivo
test/live_logs/autolabor-53.16-r3.patch del repositorio conserva el cambio
y test/live_logs/autolabor-53.16-r3-crash.txt conserva la traza.

Ese parche requiere reconstruir autolabor desde el código de DFHack
53.16-r3, commit 0bf381cc1615656acf756e6e67573fffca715125. El paquete Lua
de df-ai conserva las dependencias instaladas y no incorpora ese binario.
Mantén copias de los guardados antes de probar una recuperación afectada.

---

## Quick start (English)

**Nothing to compile** — df-ai is now a pure-Lua plugin. The Lua scripts run
directly inside DFHack's embedded Lua 5.3 interpreter on any platform
(Windows / Linux / macOS).

### Requirements

- Dwarf Fortress **53.16** (Steam or Classic — Linux Classic 64-bit is the
  tested platform)
- DFHack **53.16-r3**

### Known autolabor crash on reload

A Linux Classic save reproduced a native autolabor SIGSEGV in DFHack
53.16-r3 legacy mode when a running job had no reagent filters. The survival
trial continued with a locally rebuilt autolabor plugin. The repository
contains the source patch in test/live_logs/autolabor-53.16-r3.patch and
the captured backtrace in test/live_logs/autolabor-53.16-r3-crash.txt.
The patch targets DFHack commit 0bf381cc1615656acf756e6e67573fffca715125.
The df-ai Lua archive does not replace that native dependency. Keep save
backups before attempting recovery of an affected fortress.

### Option A — from a release archive (recommended)

1. Download `df-ai-53.16-r3.zip` from the [Releases page](../../releases)
   (or grab the `df-ai-53.16-r3-<run>` artifact from the latest successful
   [Actions run](../../actions)).
2. Extract it into your Dwarf Fortress installation folder — the folder that
   contains `hack/`. Merge folders if asked.
3. Start the game (with DFHack) and type in the DFHack console:
   ```
   enable df-ai
   ```

### Option B — from a git checkout

```sh
git clone -b lua-53.16-r3 https://github.com/lavilao/df-ai.git
cd df-ai
# scripts
cp -r hack/scripts/df-ai.lua hack/scripts/df-ai "<DF dir>/hack/scripts/"
# fortress blueprints (REQUIRED — the plan loader needs these)
mkdir -p "<DF dir>/df-ai-blueprints"
cp -r plans "<DF dir>/df-ai-blueprints/plans"
cp -r rooms/templates "<DF dir>/df-ai-blueprints/templates"
cp -r rooms/instances "<DF dir>/df-ai-blueprints/instances"
```

> You can also drop the whole repo folder inside your DF folder and symlink
> `hack/scripts/df-ai*` — the loader tries both
> `df-ai-blueprints/templates/` (release layout) and
> `df-ai-blueprints/rooms/templates/` (repo layout).

### Commands

| Command | Effect |
|---|---|
| `enable df-ai` | Activate the AI (persists in `dfhack-config/df-ai.json` via `enable` scripts init) |
| `df-ai` / `df-ai status` | Population / plan / stocks summary |
| `df-ai version` | Print version |
| `df-ai report` | Write `df-ai-report.json` |
| `df-ai abandon` | Abandon the fortress (dangerous!) |

Once enabled, the AI starts automatically whenever a fortress map loads
(`SC_MAP_LOADED`). It will dig and furnish the planned fortress, manage
labors, queue manager orders, and watch stocks. Configuration lives in
`dfhack-config/df-ai.json`.

### Auto-embark

With `enable df-ai` active from the title screen, df-ai drives the whole
pre-fortress flow, including world generation and site selection. Check the
`[df-ai embark]` console messages if the flow stops. Automatic button detection
uses English screen labels. Choose manually or run `df-ai embark` to retry.

Config options in `dfhack-config/df-ai.json`:
- `embark_mode`: `"finder"` (default for new configs) uses the game's site
  finder. `"quick"` selects the tutorial start if offered, otherwise the finder.
  `"scored"` uses regional terrain scoring without native finder filters.
- `world_size`, `world_history` and `world_minerals` select the game's presets
  from 0 to 4. Defaults: 1 (Smaller), 1 (50 years), 3 (Frequent).
- Existing configs keep their mode and options. To opt into the new defaults,
  set `"embark_mode": "finder"` and remove the old `embark_options` object
  before enabling the script, or set your own finder preferences:

  ```json
  {"DimensionX":3,"DimensionY":2,"AquiferLight":0,"AquiferHeavy":0,
   "Savagery":0,"Spirit":1,"Soil":2,"Rain":1,"Temperature":1}
  ```

- `random_embark`: set to `false` to disable auto-embark entirely.

### Port status (what to expect)

Ported to 53.16 and load-tested headless (all 11 modules load, 0 API audit
failures, 82 room templates parse). The in-fortress behavior is the current
testing focus — when you load a fortress you should see:

```
[df-ai] AI starting up
[df-ai] Loaded plan config + 82 templates
```

...followed by periodic `[df-ai]` log lines as it plans rooms and queues
digging. If you hit an error or a silent stop, please open an issue with
the console output — the `WORKLOG.md` at the repo root tracks known issues.


### Auto-embark behavior (r3.3)

With `enable df-ai` active at the title screen:

- **Fort save present** (default): df-ai selects "Continue Playing" and
  loads your most recent fortress automatically. Set
  `"embark_continue_fort": false` in `dfhack-config/df-ai.json` to always
  start a NEW fortress instead.
- **World present, no fort**: "Start Playing" → first world → Fortress.
- **No saves at all**: "Create New World" → world generation runs
  automatically → "Play now!" → Fortress.
- Finder mode retries once without soil and climate preferences if necessary.
  If Calm was unavailable, the retry requests Wilderness, not Untamed Wilds.
  Set `"embark_allow_wilderness": false` to keep Calm mandatory.
- Finder mode uses the local rectangle reported by DF. It checks the preview
  before confirming and stops for manual selection if the finder reports a
  missed aquifer, savagery or spirit preference. Other criteria are preferences,
  not guarantees. Once the map loads the fortress AI takes over.

### Why Lua? (for former C++ users)

The original df-ai was a C++ DFHack plugin. DF v50+ removed/rewrote almost
every structure the C++ code depended on (renderer hooks, viewscreen
internals, `ui` → `plotinfo`, etc.), so the port is a ground-up Lua rewrite
on DFHack's first-class Lua plugin API. The old C++ sources remain in the
repo for reference. See `MIGRATION_TO_50.md` and `WORKLOG.md` for the full
analysis.


## r3.7 notes

- The blueprint placement engine + 67 priority rules are active: the fort
  now GROWS from the entrance (rooms anchor to live exits, accesspath
  recursion digs parents first). See `docs/INFORME_ESTRATEGIAS.md` for the
  full strategy report (Spanish).
- df-ai now enables stock DFHack automation: autochop, seedwatch,
  autoclothing (each toggleable in `dfhack-config/df-ai.json`, set
  `dfhack_tools` to `false` to disable all).
- `df-ai help` prints the full command list; the script header now shows
  a description in the DFHack in-game menu.
