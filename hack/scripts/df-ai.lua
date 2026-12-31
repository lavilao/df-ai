-- Gestiona una fortaleza desde el inicio de la partida.
--[====[
df-ai
=====

Tags: fort automation

El bot elige el asentamiento, excava, construye, organiza el trabajo y
controla las reservas. Puede actuar en una fortaleza ya abierta.

Inicio y parada
---------------
  enable df-ai
    Activa el bot. En la pantalla inicial puede cargar una partida o
    fundar una fortaleza de forma independiente.
  disable df-ai
    Detiene el bot. Se conservan los edificios y las tareas del juego.
  df-ai embark
    Pide al bot activo que avance en la pantalla de embarque actual.

Consultas
---------
  df-ai status
    Muestra habitantes, seguimiento de unidades, salas, tareas y reservas.
  df-ai report
    Guarda el informe en df-ai-report.log y df-ai-report.json.
  df-ai validate
    Comprueba los planos instalados. Funciona con el bot apagado.
  df-ai version
    Muestra las versiones del mod y del juego.
  df-ai help
    Lista los comandos y las opciones de dfhack-config/df-ai.json.

Opciones con el bot activo
--------------------------
  df-ai enable camera
    Sigue amenazas y ciudadanos en actividad. Cambia de objetivo cada
    2000 ticks. Si mueves la vista, espera 2400 ticks antes de volver.
  df-ai disable camera
    Deja el control de la vista en tus manos.
  df-ai enable events
    Activa el registro de eventos hasta que se apague el bot.
  df-ai disable events
    Detiene el registro de eventos.
  df-ai enable trade_confirm
    Confirma el intercambio al terminar de marcar los bienes.
  df-ai disable trade_confirm
    Permite revisar el intercambio antes de aceptarlo.

Salida sin guardar
------------------
  df-ai abandon
    Cierra Dwarf Fortress de inmediato. Se pierde el progreso sin guardar.
]====]
--@enable = true
--@module = true

local utils = require('utils')
local repeatutil = require('repeat-util')
local json = require('json')

local GLOBAL_KEY = 'df-ai'

-- compat module (53.16 enum/struct helpers). Loaded LAZILY: calling
-- run_script_with_env at chunk-load time nests DFHack's module loader and
-- clears the outer moduleMode flag (the script then falls through to
-- handle_command and prints "df-ai is not running.").
local compat = nil
local function get_compat()
    if compat == nil then
        pcall(function()
            compat = dfhack.run_script_with_env(nil, 'df-ai/compat', {module = true})
        end)
        if compat == nil then compat = false end
    end
    return compat or nil
end

local AI = {}

local function debug_log(...)
    dfhack.println('[df-ai] ', ...)
end
-- run fn, print errors instead of letting them abort the caller. Used for
-- per-module startup so ONE broken module cannot kill the whole AI (that
-- is exactly what plotinfo.embark_pos did in plan.lua).
local function safe(fn, what)
    local ok, err = pcall(fn)
    if not ok then
        dfhack.printerr('[df-ai] ' .. tostring(what) .. ' failed: ' .. tostring(err))
    end
    return ok
end

local function load_config()
    local ok, config = pcall(json.decode_file, 'dfhack-config/df-ai.json')
    if not ok or not config then
        config = {}
    end
    return config
end

local function save_config(config)
    json.encode_file(config, 'dfhack-config/df-ai.json', { pretty = true })
end

local function default_config()
    return {
        random_embark = true,
        embark_mode = 'finder',
        embark_allow_wilderness = true,
        -- prefer loading an existing fort save over starting a new fortress
        embark_continue_fort = true,
        random_embark_world = '',
        write_console = true,
        write_log = true,
        record_movie = false,
        no_quit = true,
        -- r3.7: delegate repetitive automation to the stock DFHack
        -- tools instead of re-implementing them (each can be disabled
        -- individually; set dfhack_tools = false to disable all)
        dfhack_tools = true,
        dfhack_tools_autochop = true,      -- tree cutting
        dfhack_tools_seedwatch = true,     -- keep seeds for replanting
        -- Clothing orders are also managed by stocks.lua. Keep the
        -- independent plugin off by default to avoid duplicate manager orders.
        dfhack_tools_autoclothing = false,
        dfhack_tools_autofarm = false,
        embark_options = {
            DimensionX = 3,
            DimensionY = 2,
            AquiferLight = 0,
            AquiferHeavy = 0,
            Savagery = 0,
            Spirit = 1,
            Soil = 2,
            Rain = 1,
            Temperature = 1,
        },
        world_size = 1,
        world_history = 1,
        world_minerals = 3,
        camera = true,
        fps_meter = true,
        manage_labors = 'autolabor',
        manage_nobles = true,
        cancel_announce = 0,
        allow_pause = true,
        -- r3.9 (C++ parity): turn the minimap overlay off at startup
        disable_minimap = true,
        -- Automatic negotiation and UI input require explicit opt-in.
        trade_confirm = false,
    }
end

function AI:new()
    local o = {
        config = default_config(),
        enabled = false,
        population = nil,
        plan = nil,
        stocks = nil,
        camera = nil,
        trade = nil,
        exclusive = nil,
        exclusive_queue = {},
        onupdate_list = {},
        onstatechange_list = {},
        events_enabled = false,
    }
    setmetatable(o, self)
    self.__index = self
    return o
end

function AI:init()
    self.config = load_config()
    -- merge defaults for any missing keys. Without this, a missing or
    -- empty config file (json encodes an empty table as []) leaves the
    -- AI with NO config at all — random_embark etc. silently nil.
    local defaults = default_config()
    for k, v in pairs(defaults) do
        if self.config[k] == nil then
            self.config[k] = v
        end
    end
    save_config(self.config)
    self:load_modules()
end

function AI:load_modules()
    local mods = {
        population = 'df-ai/population',
        plan = 'df-ai/plan',
        stocks = 'df-ai/stocks',
        camera = 'df-ai/camera',
        trade = 'df-ai/trade',
        embark = 'df-ai/embark',
    }
    for key, path in pairs(mods) do
        local ok, mod = pcall(dfhack.run_script_with_env, nil, path, {module=true})
        if ok and type(mod) == 'table' and mod.new then
            self[key] = mod.new(self)
        else
            debug_log('failed to load module ' .. path .. ': ' .. tostring(mod))
        end
    end
    -- r3.12: persist is a UTILITY module (plain table of functions, no
    -- .new constructor) — the class loader above always rejected it, the
    -- slot stayed nil, and because AI:persist() used to be a METHOD on
    -- the class, `self.persist` fell through __index to that method and
    -- crashed with "attempt to index a function value (field 'persist')"
    -- on every save/unload. Loaded explicitly as a plain module now.
    local okp, pers = pcall(dfhack.run_script_with_env, nil, 'df-ai/persist', {module=true})
    if okp and type(pers) == 'table' and pers.save and pers.load then
        self.persist = pers
    else
        debug_log('failed to load module df-ai/persist: ' .. tostring(pers))
    end
    -- Load rooms module (not a class, just utility)
    local ok, rooms = pcall(dfhack.run_script_with_env, nil, 'df-ai/rooms', {module=true})
    if ok and type(rooms) == 'table' then
        self.rooms_module = rooms
    end
end

function AI:is_dwarfmode_viewscreen()
    local ok, view = pcall(function()
        return dfhack.gui.getCurViewscreen(false)
    end)
    if not ok or not view then return false end
    if df.viewscreen_dwarfmodest:is_instance(view) then return true end
    return false
end

function AI:on_state_change(sc)
    if sc == SC_MAP_LOADED then
        self:startup()
    elseif sc == SC_MAP_UNLOADED then
        self:shutdown()
    elseif sc == SC_WORLD_UNLOADED then
        -- World generation can reject a seed and unload the temporary
        -- world while still on the creation screen. Keep the watcher alive.
        if self.embark and self.embark.handled and self.embark.handled['create world']
            and not self.embark.export_pending and not self.embark.stopped
            and df.viewscreen_new_regionst:is_instance(dfhack.gui.getCurViewscreen(true)) then return end
        if self.embark and self.embark.export_pending then
            self.embark.export_pending = false
            return
        end
        -- C++ parity (ai.cpp): "world unloaded, disabling self". The old
        -- build tore ALL state down the moment the save went away —
        -- without this, Lua globals from the previous world (population
        -- caches, plan rooms, last_report_id) leak into the next world
        -- and the AI acts on ghosts.
        debug_log('world unloaded, disabling self')
        self:shutdown()
        self:clear()
        the_ai = nil
        -- r3.12: ALWAYS disable on world unload. The old behavior
        -- re-created the AI and re-armed the auto-embark watcher when
        -- random_embark was on, which drove the title screen into
        -- "Continue Playing" and reloaded the fort the user had JUST
        -- quit ("it didn't disable itself when I save and went back to
        -- the main menu, causing the script to load the world again").
        -- Auto-embark is a one-shot helper for `enable df-ai` at the
        -- title screen; a world unload means the user chose to leave —
        -- we stay out of the menus until they re-enable.
        ai_enabled = false
        debug_log('df-ai disabled — run "enable df-ai" to start it again')
    end
end

-- The 53.16 console exposes plugin state via the enable listing. Never
-- reset existing labor limits, seed targets or player-enabled plugins.
function AI:refresh_tools()
    local status = dfhack.run_command_silent('enable')
    self.tools = {}
    for name, state in status:gmatch('([%w%-_]+):%s+(%a+)') do
        self.tools[name] = state == 'on'
    end
end

function AI:configure_tools()
    self:refresh_tools()
    self.started_tools = self.started_tools or {}
    local function enable(name)
        if self.tools[name] == false and dfhack.run_command('enable ' .. name) == 0 then
            self.started_tools[name], self.tools[name] = true, true
        end
    end
    local labor = self.config.manage_labors
    if (labor == 'autolabor' or labor == 'labormanager')
        and not self.tools.autolabor and not self.tools.labormanager then enable(labor) end
    if self.config.dfhack_tools ~= false then
        for _, name in ipairs{'autochop','seedwatch','autofarm','autoclothing'} do
            if self.config['dfhack_tools_' .. name] then enable(name) end
        end
    end
end

function AI:startup()
    if not ai_enabled then return end
    if self.embark then self.embark.export_pending = false end
    debug_log('AI starting up')
    -- only (re)load modules if missing — startup can run after init()
    -- already created them, and re-loading would discard module state
    if not self.plan or not self.population then
        self:load_modules()
    end
    safe(function() self:configure_tools() end, 'DFHack automation')
    -- each module starts INDEPENDENTLY: one broken module must not abort
    -- the whole chain again (repeating tasks + unpause always get to run)
    if self.population then safe(function() self.population:startup() end, 'population startup') end
    if self.plan then
        safe(function() self.plan:startup() end, 'plan startup')
        -- kick the first plan update immediately so digging starts ASAP
        safe(function() self.plan:update() end, 'first plan update')
        safe(function() self:step_builder_watch() end, 'first builder step')
    end
    if self.stocks then safe(function() self.stocks:startup() end, 'stocks startup') end
    if self.camera then safe(function() self.camera:startup() end, 'camera startup') end
    safe(function() self:register_repeating_tasks() end, 'repeating tasks')
    safe(function() self:unpause() end, 'unpause')
    -- C++ parity (embark setup): the old build disabled the minimap
    -- overlay right after embark ("disabling minimap."). The overlay
    -- redraws every frame and it steals the corner of the screen the
    -- AI logs into.
    if self.config.disable_minimap ~= false then
        safe(function()
            local ok_on, on = pcall(function()
                return dfhack.plugins.isEnabled('minimap') end)
            if ok_on and on then
                dfhack.run_command('disable minimap')
                debug_log('disabling minimap.')
            end
        end, 'disable minimap')
    end
    debug_log('fortress automation armed: ' .. self:heartbeat_line())
end

function AI:shutdown()
    debug_log('AI shutting down')
    if dfhack.isMapLoaded() then
        if self.camera then safe(function() self.camera:stop() end, 'release camera') end
        if self.stocks then safe(function() self.stocks:restore_settings() end, 'restore kitchen') end
        if self.trade then safe(function() self.trade:reset() end, 'release broker') end
        safe(function() self:clear_defense({}) end, 'clear defense')
        if self.plan then safe(function() self.plan:stop_irrigation() end, 'stop irrigation') end
        for name in pairs(self.started_tools or {}) do
            safe(function() dfhack.run_command('disable ' .. name) end, 'restore ' .. name)
        end
    end
    self.started_tools = nil
    repeatutil.cancel(GLOBAL_KEY .. '-plan')
    repeatutil.cancel(GLOBAL_KEY .. '-builder')
    repeatutil.cancel(GLOBAL_KEY .. '-pop')
    repeatutil.cancel(GLOBAL_KEY .. '-pop-deathwatch')
    repeatutil.cancel(GLOBAL_KEY .. '-stocks')
    repeatutil.cancel(GLOBAL_KEY .. '-camera')
    repeatutil.cancel(GLOBAL_KEY .. '-tag')
    repeatutil.cancel(GLOBAL_KEY .. '-embark')
    repeatutil.cancel(GLOBAL_KEY .. '-heartbeat')
    self:clear()
    -- r3.12: NO embark-watcher re-arm here. shutdown() runs on both
    -- SC_MAP_UNLOADED and SC_WORLD_UNLOADED; re-arming drove the title
    -- screen behind the user's back and reloaded saves they had just
    -- quit. The watcher is armed ONLY by `enable df-ai` (one-shot).
end

-- Auto-embark watcher: polls the pre-fortress screens while no map is
-- loaded. Must be armed at enable time (NOT at map load) because worldgen
-- completes without a viewscreen change.
-- NOTE: repeat-util 'ticks' timers do NOT run without a loaded map, so
-- this uses a self-re-arming frame-based dfhack.timeout instead (frames
-- render at the title screen and during worldgen).
-- r3.9: SINGLE chain guard. Since the world-unload teardown, shutdown()
-- runs twice per leave-fortress (SC_MAP_UNLOADED *and*
-- SC_WORLD_UNLOADED); without the guard each call stacks ANOTHER poll
-- chain and the embark flow gets driven twice per frame.
-- EMBARK_WATCH_RUNNING is an env global: it must survive script
-- re-execution exactly like ai_enabled/the_ai.
function AI:arm_embark_watch()
    if EMBARK_WATCH_RUNNING then return end
    EMBARK_WATCH_RUNNING = true
    local function poll()
        if not ai_enabled or dfhack.isMapLoaded() then
            EMBARK_WATCH_RUNNING = false
            return -- stop polling; the map-load flow takes over
        end
        local ok, err = pcall(function()
            if the_ai and the_ai.embark then
                the_ai.embark:on_viewscreen()
            end
        end)
        if not ok then
            dfhack.printerr('[df-ai] embark watcher: ' .. tostring(err))
        end
        dfhack.timeout(30, 'frames', poll) -- ~0.5s at 60 fps
    end
    dfhack.timeout(5, 'frames', poll)
end

function AI:clear()
    self.population = nil
    self.plan = nil
    self.stocks = nil
    self.camera = nil
    self.trade = nil
    self.embark = nil
    self.persist = nil
end

-- ============================================================
-- r3.10: persistence (C++ plan_persist.cpp) + event stream
-- ============================================================

-- C++ persists on SC_BEGIN_UNLOAD, on the save/abandon option screen
-- and while ui->main.autosave_request is set. Called from the
-- state-change hook and the heartbeat below.
-- r3.12: renamed from AI:persist() — that name collided with the
-- MODULE SLOT self.persist (the persist module table), so with the
-- module missing the call `self.persist:save(...)` indexed the method
-- itself: "attempt to index a function value (field 'persist')" and NO
-- save ever reached the disk (which is why every reload re-planned the
-- fortress from scratch).
function AI:persist_checkpoint()
    if self.persist and self.plan and self.plan.setup_done then
        return self.persist.save(self.plan, self.population, function(msg)
            debug_log(msg)
        end)
    end
end

-- C++ ai enable events: append JSON event lines to df-ai-events.json
-- ({"unix":..,"year":..,"tick":..,"name":..,"payload":{..}}).
function AI:event(name, payload)
    if not self.events_enabled then return end
    pcall(function()
        local f = io.open('df-ai-events.json', 'a')
        if not f then return end
        local rec = {
            unix = os.time(),
            year = (df.global and df.global.cur_year) or 0,
            tick = (df.global and df.global.cur_year_tick) or 0,
            name = name,
            payload = payload or {},
        }
        f:write(json.encode(rec) .. '\n')
        f:close()
    end)
end

-- Use a configured civilian refuge when one exists. Otherwise make a
-- dedicated underground burrow from completed, dry rooms only.
function AI:civilian_alert(active)
    local info = df.global.plotinfo
    local alerts = info.alerts
    if not active then
        if not self.alert_id then return end
        local current = alerts.list[alerts.civ_alert_idx]
        if self.alert_id and current and current.id == self.alert_id then
            alerts.civ_alert_idx = 0
        end
        self.alert_id = nil
        return
    end
    if alerts.civ_alert_idx ~= 0 then return end
    local name = 'df-ai refuge'
    if #alerts.list > 1 and #alerts.list[1].burrows > 0 and alerts.list[1].name ~= name then
        self.alert_id = alerts.list[1].id
        alerts.civ_alert_idx = 1
        return
    end
    local tiles = {}
    for _,r in ipairs(self.plan.rooms) do
        if not r.outdoor and (r.status == 'finished' or r.status == 'dug')
            and (r.type == 'bedroom' or r.type == 'dininghall'
                or (r.type == 'stockpile' and r.stockpile_type == 'food')) then
            for x=r.min.x,r.max.x do for y=r.min.y,r.max.y do
                local pos = {x=x,y=y,z=r.min.z}
                local d = dfhack.maps.getTileFlags(pos)
                if d and d.subterranean and not d.hidden and d.flow_size == 0
                    and dfhack.maps.getWalkableGroup(pos) > 0 then table.insert(tiles,pos) end
            end end
        end
    end
    if #tiles == 0 then return end
    local refuge = dfhack.burrows.findByName(name)
    if refuge then
        -- A matching name alone is not enough to claim a player's burrow.
        local managed = false
        for _,alert in ipairs(alerts.list) do
            if alert.name == name and #alert.burrows == 1 and alert.burrows[0] == refuge.id then
                managed = true break
            end
        end
        if not managed then return end
        -- A previous evacuation may have included rooms now flooded or sealed.
        dfhack.burrows.clearTiles(refuge)
    else
        local burrows = info.burrows
        refuge = df.burrow:new()
        refuge.id,refuge.name = burrows.next_id,name
        burrows.next_id = burrows.next_id+1
        burrows.list:insert('#',refuge)
    end
    for _,pos in ipairs(tiles) do dfhack.burrows.setAssignedTile(refuge,pos,true) end
    local alert
    for _,a in ipairs(alerts.list) do
        if a.name == name and #a.burrows == 1 and a.burrows[0] == refuge.id then alert = a end
    end
    if not alert then
        alert = df.alert_statest:new()
        alert.id,alert.name = alerts.next_id,name
        alerts.next_id = alerts.next_id+1
        alert.burrows:insert('#',refuge.id)
        alerts.list:insert('#',alert)
    end
    for i,a in ipairs(alerts.list) do
        if a == alert then alerts.civ_alert_idx,self.alert_id = i,a.id break end
    end
end

function AI:clear_defense(visible)
    local pop = self.population
    for uid,orders in pairs(self.defense_orders or {}) do
        if not visible[uid] then
            for _,sid in ipairs(orders) do
                local squad = df.squad.find(sid)
                if squad then pop:military_cancel_attack_order(squad,{id=uid},'danger passed') end
            end
            self.defense_orders[uid] = nil
        end
    end
    if not next(visible) and self.alert_id then self:civilian_alert(false) end
end

function AI:tag_enemies()
    local world,pop = df.global.world,self.population
    if not world or not pop then return end
    local visible = {}
    self.defense_orders = self.defense_orders or {}
    for _,u in ipairs(world.units.active) do
        if dfhack.units.isAlive(u) and not u.flags1.caged and not dfhack.units.isOwnCiv(u)
            and dfhack.units.isVisible(u) and (dfhack.units.isDanger(u)
                or dfhack.units.isInvader(u) or dfhack.units.isOpposedToLife(u)) then
            local d = dfhack.maps.getTileFlags(u.pos)
            if d and not d.hidden then
                visible[u.id] = true
                if not self.defense_orders[u.id] then
                    local raw = df.creature_raw.find(u.race)
                    local all = false
                    for _,name in ipairs{'HAS_ANY_MEGABEAST','HAS_ANY_SEMIMEGABEAST',
                        'HAS_ANY_FEATURE_BEAST','HAS_ANY_TITAN','HAS_ANY_DEMON'} do
                        local f = df.creature_raw_flags[name]
                        if raw and f and raw.flags[f] then all = true break end
                    end
                    local orders = {}
                    if all then pop:military_all_squads_attack_unit(u,'major threat',orders)
                    else pop:military_random_squad_attack_unit(u,'visible threat',orders) end
                    if #orders > 0 then
                        self.defense_orders[u.id] = orders
                        if self.camera then self.camera:follow_unit(u.id) end
                    end
                end
            end
        end
    end
    self:clear_defense(visible)
    if next(visible) then self:civilian_alert(true) end
end

-- r3.8: unit-death EVENT hook (plugins.eventful.onUnitDeath) — the C++
-- deathwatch polled every tick from native code (cheap there, brutal in
-- Lua: one isAlive API crossing per unit per tick). The 25-tick sweep
-- stays as a safety net; this hook fires the coffin logic the moment a
-- unit dies regardless of sweep timing.
function AI:register_unit_death_event()
    local ok_ev, eventful = pcall(require, 'plugins.eventful')
    if not ok_ev or type(eventful) ~= 'table' or not eventful.onUnitDeath then
        return
    end
    eventful.onUnitDeath[GLOBAL_KEY] = function(unit_id)
        local ai = the_ai
        if not ai then return end
        safe(function()
            if ai.plan and ai.plan.setup_done then
                ai.plan:getcoffin()
            end
        end, 'unit death -> getcoffin')
    end
end

-- r3.8: one time-budgeted builder step from the update loop (the
-- repeating task keeps stepping while the layout runs)
function AI:step_builder_watch()
    if self.plan and self.plan.builder and not self.plan.builder.done then
        self.plan:step_builder()
    end
end

function AI:register_repeating_tasks()
    -- ============================================================
    -- r3.8: tick cadences now match the C++ original (ai.cpp /
    -- plan.cpp / stocks.cpp onupdate_register) instead of running an
    -- order of magnitude faster. The r3.5-r3.7 cadences (plan 25,
    -- stocks 50, deathwatch 1) hammered full world scans 10-12x more
    -- often than the C++ ever did — on a real fort with 10k+ items
    -- and hundreds of units that alone ate most of the frame budget.
    -- ============================================================
    self:register_unit_death_event()
    if self.plan then
        -- C++ plan.cpp: onupdate_register("df-ai plan", 240, 20, ...)
        repeatutil.scheduleEvery(GLOBAL_KEY .. '-plan', 240, 'ticks', function()
            if self.plan then safe(function() self.plan:update() end, 'plan update') end
        end)
        -- r3.8: dedicated time-budgeted driver for the placement
        -- builder while a layout is in flight. r3.15: 32 ms every 2
        -- ticks (the r3.8 value of 8 ms made a real fortress sit in
        -- placement for minutes with no rooms, hence no orders).
        repeatutil.scheduleEvery(GLOBAL_KEY .. '-builder', 2, 'ticks', function()
            if self.plan and self.plan.irrigating then
                safe(function() self.plan:check_irrigation() end, 'irrigation cutoff')
            end
            if self.plan and self.plan.builder and not self.plan.builder.done then
                safe(function() self.plan:step_builder() end, 'builder step')
            end
        end)
    end
    if self.population then
        -- C++ population.cpp: onupdate_register("df-ai pop", 25, 10, ...)
        repeatutil.scheduleEvery(GLOBAL_KEY .. '-pop', 25, 'ticks', function()
            if self.population then safe(function() self.population:update() end, 'population update') end
        end)
        -- C++ deathwatch scanned every tick from native code. In Lua a
        -- full-unit isAlive sweep costs an API crossing PER unit, so
        -- the sweep runs at the pop cadence and unit-death EVENTS
        -- (eventful.onUnitDeath) trigger getcoffin immediately.
        repeatutil.scheduleEvery(GLOBAL_KEY .. '-pop-deathwatch', 25, 'ticks', function()
            if self.population then safe(function() self.population:deathwatch() end, 'population deathwatch') end
        end)
    end
    if self.stocks then
        -- C++ stocks.cpp: onupdate_register("df-ai stocks", 600, 30, ...)
        -- (stocks audit = full item-world scan; 600 ticks was the
        -- original cadence and it is plenty for order batching)
        repeatutil.scheduleEvery(GLOBAL_KEY .. '-stocks', 600, 'ticks', function()
            if self.stocks then safe(function() self.stocks:update() end, 'stocks update') end
        end)
    end
    if self.camera then
        -- C++ camera.cpp: target rotation every 2000 ticks (the camera
        -- module rotates internally every 40th call of this 50-tick task)
        repeatutil.scheduleEvery(GLOBAL_KEY .. '-camera', 50, 'ticks', function()
            if self.camera then safe(function() self.camera:update() end, 'camera update') end
        end)
    end
    -- r3.10 (C++ military.cpp): the threat scan ran every 1200 ticks,
    -- tagging hostiles for kill orders + camera. Also fires immediately
    -- from the announcement watcher on danger reports.
    repeatutil.scheduleEvery(GLOBAL_KEY .. '-tag', 1200, 'ticks', function()
        safe(function() self:tag_enemies() end, 'tag_enemies')
    end)
    -- r3.9: announcements on FRAMES, not ticks. The old C++ build ran
    -- the announcement watcher every native tick AND handled pauses via
    -- onstatechange(SC_PAUSED) — but tick timers freeze while the fort
    -- is paused, so a tick-based watcher can NEVER see "Digging
    -- designation cancelled" (the pause cause) until after the game is
    -- unpaused again. Frame timers keep firing while paused, which is
    -- exactly what the dig-cancel/unpause loop needs.
    self:arm_announce_watch()
    -- Daily heartbeat: one status line per game day (1200 ticks) so the
    -- console always shows what the automation is doing. Keep a snapshot
    -- ready before DF starts writing: unload events arrive too late.
    repeatutil.scheduleEvery(GLOBAL_KEY .. '-heartbeat', 1200, 'ticks', function()
        safe(function() self:persist_checkpoint() end, 'daily checkpoint')
        safe(function() self:heartbeat() end, 'heartbeat')
    end)
    -- unpause watchdog (frames, not ticks: ticks freeze while paused)
    self:arm_unpause_watch()
end

-- A mega-announcement is a modal on dwarfmode, not a separate viewscreen.
-- Never send a generic Escape/Select pair to an unrelated screen.
local function has_popup()
    local status = df.global.world.status
    return status and status.popups and #status.popups > 0
end

function AI:unpause()
    -- direct state write — the old "multicmd resume; resume" commands
    -- no longer exist in DFHack 50+. Like C++ AI::unpause(), also
    -- dismiss modal popups: the "You have arrived" popup blocks the
    -- simulation even when pause_state is already false.
    local acted = false
    if has_popup() then
        local popups = df.global.world.status.popups
        local view = dfhack.gui.getCurViewscreen()
        if view and df.viewscreen_dwarfmodest:is_instance(view) then
            local gui = require('gui')
            -- Let DF dismiss the popup and release it, rather than dropping
            -- the owning pointer from the vector. Bound retries if input is ignored.
            for _ = 1, math.min(#popups, 8) do
                local before = #popups
                gui.simulateInput(view, 'CLOSE_MEGA_ANNOUNCEMENT')
                if #popups == before and self.embark then
                    self.embark:dismiss_popup()
                end
                if #popups >= before then break end
                acted = true
                if #popups == 0 then break end
            end
        end
    end
    if df.global.pause_state then
        df.global.pause_state = false
        acted = true
    end
    if acted then
        self.last_unpause_tick = (self.last_unpause_tick or 0) + 1
        return true
    end
    return false
end

-- r3.9: announcement watcher on a self-re-arming FRAME timer. Runs
-- while the fort is paused (frames keep rendering; ticks do not), which
-- is what makes the C++ pause parity actually work: "pause: Digging
-- designation cancelled: damp stone located. x12" is logged and the
-- game unpauses within ~0.25s instead of stalling on the watchdog's
-- 5-second timeout. The last_report_id watermark keeps each pass O(new
-- reports), so 4 passes/second cost nothing.
function AI:arm_announce_watch()
    if self.announce_watch_armed then return end
    self.announce_watch_armed = true
    local function poll()
        if not ai_enabled or not dfhack.isMapLoaded() then
            self.announce_watch_armed = false
            return
        end
        safe(function() self:watch_announcements() end, 'announcements')
        if self.trade and self.trade.is_trading then
            safe(function() self.trade:watch_trade_screen() end, 'trade screen')
        end
        dfhack.timeout(15, 'frames', poll) -- ~0.25s at 60 fps
    end
    dfhack.timeout(10, 'frames', poll)
end

-- C++ parity (ai.cpp): while the fort is PAUSED the AI's repeating 'tick'
-- timers never fire — one pause event (strike announcement, season
-- popup, combat) after startup froze the whole game forever. The C++
-- version force-unpauses after 10 seconds stuck. Frame-based (NOT tick-
-- based: ticks do not advance while paused!).
function AI:arm_unpause_watch()
    if self.unpause_watch_armed then return end
    self.unpause_watch_armed = true
    self.paused_frames = 0
    local function poll()
        self.unpause_watch_armed = true
        if not ai_enabled or not dfhack.isMapLoaded() then
            self.unpause_watch_armed = false
            return
        end
        local ok, paused = pcall(function()
            return df.global.pause_state or has_popup()
        end)
        if ok and paused then
            -- C++ parity (pause.cpp): "pause without an event" — the game
            -- paused without a PAUSE-flagged announcement backing it.
            -- Logged ONCE per pause episode, not every 0.5s.
            if not self.saw_pause_announcement and not self._pause_episode_logged then
                self._pause_episode_logged = true
                debug_log('pause without an event')
            end
            self.saw_pause_announcement = false
            self.paused_frames = (self.paused_frames or 0) + 30 -- ~0.5s at 60fps
            -- after ~5 seconds stuck paused, force unpause + dismiss popups
            if self.paused_frames >= 300 then
                self.paused_frames = 0
                safe(function()
                    if self:unpause() then debug_log('watchdog: handled pause or popup') end
                end, 'watchdog unpause')
            end
        else
            self.paused_frames = 0
            self._pause_episode_logged = false
        end
        dfhack.timeout(30, 'frames', poll)
    end
    dfhack.timeout(30, 'frames', poll)
end

-- One compact status line describing what the AI is doing right now.
-- Printed at startup and once per game day (the "heartbeat") so the
-- console shows the fort's actual progress.
function AI:heartbeat_line()
    local parts = {}
    -- population
    local ok_c, citizens = pcall(function()
        local n = 0
        for _, u in ipairs(df.global.world.units.active) do
            if dfhack.units.isCitizen(u, true) then n = n + 1 end
        end
        return n
    end)
    if ok_c then table.insert(parts, 'dwarves ' .. tostring(citizens)) end
    -- idlers (no current job, civilian)
    local ok_i, idlers = pcall(function()
        local n = 0
        for _, u in ipairs(df.global.world.units.active) do
            if dfhack.units.isCitizen(u, true) and dfhack.units.isAlive(u)
                and (u.job.current_job == nil) then
                n = n + 1
            end
        end
        return n
    end)
    if ok_i then table.insert(parts, 'idle ' .. tostring(idlers)) end
    -- plan rooms by status
    if self.plan and self.plan.rooms then
        local by_status = {}
        for _, r in ipairs(self.plan.rooms) do
            by_status[r.status] = (by_status[r.status] or 0) + 1
        end
        local s = {}
        for _, k in ipairs({ 'plan', 'dig', 'designated', 'dug', 'finished' }) do
            if by_status[k] then table.insert(s, k .. ' ' .. by_status[k]) end
        end
        if #s > 0 then table.insert(parts, 'rooms: ' .. table.concat(s, ', ')) end
        table.insert(parts, 'tasks ' .. #self.plan.tasks_generic
            .. '+' .. #self.plan.tasks_furniture)
    end
    -- pending dig designations on the whole map
    local ok_d, digs = pcall(function()
        local n = 0
        for _, bl in ipairs(df.global.world.map.map_blocks) do
            if bl.flags.designated then
                for lx = 0, 15 do
                    for ly = 0, 15 do
                        if bl.designation[lx][ly].dig ~= df.tile_dig_designation.No then
                            n = n + 1
                        end
                    end
                end
            end
        end
        return n
    end)
    if ok_d then table.insert(parts, 'dig desig ' .. tostring(digs)) end
    -- manager orders
    local ok_m, orders = pcall(function()
        local h = df.global.world.manager_orders
        return h and #h.all or 0
    end)
    if ok_m then table.insert(parts, 'mgr orders ' .. tostring(orders)) end
    -- jobs in flight (world.jobs.list is a job_list_link linked list;
    -- #list throws on the userdata, so count by walking it)
    local jobs = nil
    pcall(function()
        local compat_mod = dfhack.run_script_with_env(nil, 'df-ai/compat', {module=true})
        if compat_mod and compat_mod.count_jobs then
            jobs = compat_mod.count_jobs(df.global.world)
        end
    end)
    if jobs then table.insert(parts, 'jobs ' .. tostring(jobs)) end
    local ok_p, paused = pcall(function() return df.global.pause_state end)
    if ok_p and paused then table.insert(parts, 'PAUSED') end
    return '[df-ai] ' .. table.concat(parts, ' | ')
end

function AI:heartbeat()
    debug_log(self:heartbeat_line())
end

function AI:abandon()
    debug_log('abandoning fortress')
    dfhack.run_command('die')
end

-- 53.16: report.flags is announcement_flag {continuation, unconscious,
-- announcement, high_prio_removal} — the old 0.47 danger/attack bits no
-- longer exist (reading them THROWS). Danger is detected from the
-- announcement TYPE instead.
function AI:is_danger_announcement(ann)
    if not self.danger_announcements then
        self.danger_announcements = {}
        local ok = pcall(function()
            for name, val in pairs(df.announcement_type) do
                if type(name) == 'string' and type(val) == 'number' then
                    local n = name:lower()
                    if n:find('siege') or n:find('ambush') or n:find('invad')
                        or n:find('thief') or n:find('snatcher')
                        or n:find('megabeast') or n:find('titan')
                        or n:find('forgotten') or n:find('demon')
                        or n:find('attack') or n:find('hostile') then
                        self.danger_announcements[val] = true
                    end
                end
            end
        end)
        if not ok then self.danger_announcements = {} end
    end
    local ok, t = pcall(function() return ann.type end)
    return ok and self.danger_announcements[tonumber(t)] == true
end

-- C++ parity (pause.cpp handle_pause_event): types that trigger an
-- immediate re-dig / enemy response. Sub-tables are created BEFORE the
-- pcall: a mock/partial df.announcement_type must degrade to "no known
-- types", not to a crash in the watcher.
local PAUSE_TYPES = nil
local function pause_type_ids()
    if PAUSE_TYPES then return PAUSE_TYPES end
    PAUSE_TYPES = { dig_cancel = {}, enemy = {} }
    pcall(function()
        local T = df.announcement_type
        PAUSE_TYPES.dig_cancel[T.DIG_CANCEL_DAMP] = true
        PAUSE_TYPES.dig_cancel[T.DIG_CANCEL_WARM] = true
        for _, name in ipairs({ 'MEGABEAST_ARRIVAL', 'UNDEAD_ATTACK' }) do
            if T[name] then PAUSE_TYPES.enemy[T[name]] = true end
        end
    end)
    return PAUSE_TYPES
end

-- d_init announcement flags for a report type: { pause = bool,
-- do_mega = bool }. pcall-guarded: d_init layout drift must never kill
-- the announcement watcher.
function AI:announce_flags(atype)
    local ok, f = pcall(function()
        local flags = df.global.d_init.announcements.flags[atype]
        -- DF 53.16: announcement_flags is a flat bitfield struct
        -- (flags.PAUSE), NOT flags.bits.PAUSE (reading .bits throws).
        local cf = (get_compat() and get_compat().bitfield)
            and get_compat().bitfield(flags, 'PAUSE') or flags
        return { pause = cf.PAUSE, do_mega = cf.DO_MEGA }
    end)
    if ok and f then return f end
    return { pause = false, do_mega = false }
end

function AI:watch_announcements()
    local world = df.global.world
    if not world or not world.status then return end
    local announcements = world.status.announcements
    if not announcements or #announcements == 0 then return end

    -- only react to reports newer than the newest one already seen, so a
    -- long-lived fort does not replay its entire history on AI start
    if not self.last_report_id then
        local ok, nid = pcall(function() return world.status.next_report_id end)
        self.last_report_id = (ok and nid and nid > 0) and (nid - 1) or 0
    end

    local danger = false
    local newest = self.last_report_id
    local unpause_needed = false
    local types = pause_type_ids()
    -- DFHack vectors are 0-BASED: valid indices are 0..#announcements-1
    -- (the old loop started at #announcements, which is nil, and broke out
    -- immediately without ever examining a report)
    for i = #announcements - 1, 0, -1 do
        local ann = announcements[i]
        local ok, aid = pcall(function() return ann.id end)
        if not ok or not aid then break end
        if aid <= self.last_report_id then break end
        if aid > newest then newest = aid end

        local ok_t, atype = pcall(function() return tonumber(ann.type) end)
        if ok_t then
            -- C++ handle_pause_event: log every pause-causing report the
            -- way the game presented it ("pause: Digging designation
            -- cancelled: damp stone located. x12")
            local flags = self:announce_flags(atype)
            if flags.pause or flags.do_mega then
                local ok_x, rep = pcall(function()
                    return ann.repeat_count end)
                local text = ''
                pcall(function() text = tostring(ann.text) end)
                local suffix = (ok_x and rep and rep > 0)
                    and (' x' .. tostring(rep + 1)) or ''
                debug_log('pause: ' .. text .. suffix)
                self.saw_pause_announcement = true
            end
            -- damp/warm stone cancelled a dig designation: unpause
            -- IMMEDIATELY so the plan loop re-designates it this tick
            -- (the C++ built does not sit paused for 5s on every wet
            -- vein — 167 of these in a 3-month fort!)
            if types.dig_cancel[atype] then
                unpause_needed = true
            elseif types.enemy[atype] or self:is_danger_announcement(ann) then
                danger = true
                local okn, name = pcall(function()
                    return tostring(df.announcement_type[atype]) end)
                debug_log('danger report: ' .. (okn and name or 'unknown'))
            end
            if flags.do_mega then
                unpause_needed = true
            end
        end
    end
    self.last_report_id = newest
    if danger then
        safe(function() self:tag_enemies() end, 'tag_enemies')
    end
    if unpause_needed then
        safe(function() self:unpause() end, 'dig-cancel unpause')
    end
end

-- C++ parity (pause.cpp statechanged SC_VIEWSCREEN_CHANGED): while the
-- game is paused on a non-dwarfmode screen, log WHICH screen blocks us —
-- once per unique screen name, exactly like the old build's
-- "[ERROR] paused in unknown viewscreen viewscreen_civlistst".
function AI:note_unknown_viewscreen(view)
    if not self.seen_unknown_viewscreens then
        self.seen_unknown_viewscreens = {}
    end
    local name = nil
    pcall(function()
        -- DFHack screens have a focus string ("lua/launcher", ...);
        -- native screens report their C++ class name
        name = dfhack.gui.getFocusString(view)
    end)
    if not name or name == '' then
        pcall(function()
            local t = tostring(view._type or '')
            name = t:match('([%w_]+)>$') or t
        end)
    end
    if not name or name == '' then return end
    if name:find('^dwarfmode') then return end
    if not self.seen_unknown_viewscreens[name] then
        self.seen_unknown_viewscreens[name] = true
        dfhack.printerr('[df-ai] paused in unknown viewscreen ' .. name)
    end
end

function AI:status()
    local parts = {'=== df-ai Status ==='}
    if self.camera then table.insert(parts, self.camera:status()) end
    if self.population then
        table.insert(parts, self.population:status())
    end
    if self.plan then
        table.insert(parts, self.plan:status())
    end
    if self.stocks then
        table.insert(parts, self.stocks:status())
    end
    return table.concat(parts, '\n')
end

function AI:report()
    return self:status()
end

function AI:spiral_search(origin, max_dist, min_dist, step, fn)
    local min_d = min_dist or 0
    local st = step or 1
    for r = min_d, max_dist, st do
        for dx = -r, r, st do
            local x = origin.x + dx
            for dy = -r, r, st do
                local y = origin.y + dy
                if math.abs(dx) == r or math.abs(dy) == r then
                    local c = { x = x, y = y, z = origin.z }
                    local ok, result = pcall(fn, c)
                    if ok and result then
                        return c
                    end
                end
            end
        end
    end
    return nil
end

function AI:find_room(type, filter)
    if not self.plan then return nil end
    local rooms = self.plan.rooms
    if not rooms then return nil end
    for _, r in ipairs(rooms) do
        if r.type == type then
            if not filter or filter(r) then
                return r
            end
        end
    end
    return nil
end

function AI:find_room_at(c)
    if not self.plan then return nil end
    local rooms = self.plan.rooms
    if not rooms then return nil end
    for _, r in ipairs(rooms) do
        if r:include(c) then
            return r
        end
    end
    return nil
end

-- ============================================================
-- Persistent state
-- ============================================================
-- IMPORTANT: `the_ai` and `ai_enabled` are intentionally GLOBALS
-- (no `local`!). DFHack caches each script's environment table and
-- reuses it across invocations, so globals survive from one run of
-- this script to the next — locals do not.
--
-- Why this matters: on SC_WORLD_LOADED, DFHack's script-manager
-- re-runs EVERY script in module mode (reqscript scan). That
-- re-execution used to re-register dfhack.onStateChange['df-ai']
-- with a closure over a fresh (nil) local `the_ai`, clobbering the
-- real instance created by `enable df-ai` — so the AI silently
-- never started at map load. With env globals, every incarnation of
-- the callback sees the same, persistent state.

-- keep prior values if this env already ran the script before
the_ai = the_ai or nil
ai_enabled = ai_enabled or false
EMBARK_WATCH_RUNNING = EMBARK_WATCH_RUNNING or false

-- Modern DFHack enable API: lets `enable`/`disable`, the control
-- panel and `script-manager` track our state.
function isEnabled()
    return ai_enabled
end

local function print_status()
    if the_ai then
        print(the_ai:status())
    else
        print('df-ai is not running.')
    end
end

local function print_version()
    print('df-ai Lua rewrite for DF 53.16 (DFHack 53.16-r3) — build r3.12')
    print('Based on BenLubar/df-ai')
end

-- C++ "ai enable/disable <mode>": events (JSON stream) and camera were
-- real toggles; lockstep is C-only memory patching and cannot exist in
-- a Lua plugin.
local function handle_toggle(sub, enable)
    local option_labels = {
        events = 'events stream',
        camera = 'camera control',
        trade_confirm = 'trade auto-confirm',
    }
    local label = option_labels[sub]
    if not label then
        print('unknown option: ' .. tostring(sub)
            .. ' (known: events, camera, trade_confirm)')
        return
    end
    if not the_ai then
        print('df-ai is not running.')
        return
    end
    if sub == 'events' then
        the_ai.events_enabled = enable
    elseif sub == 'camera' then
        the_ai.config.camera = enable
        if the_ai.camera then
            if enable then the_ai.camera:startup() else the_ai.camera:stop() end
        end
        save_config(the_ai.config)
    elseif sub == 'trade_confirm' then
        the_ai.config.trade_confirm = enable
        save_config(the_ai.config)
    end
    print('df-ai ' .. label .. (enable and ' enabled' or ' disabled'))
end

-- C++ "ai validate": sanity-check the df-ai-blueprints folder (plans +
-- templates parse and are non-empty) without starting the AI.
local function validate_blueprints()
    local dirs = {
        { 'plans', { 'df-ai-blueprints/plans/',
            'df-ai-53.16-r3/df-ai-blueprints/plans/',
            'df-ai-blueprints/rooms/plans/' } },
        { 'templates', { 'df-ai-blueprints/templates/',
            'df-ai-53.16-r3/df-ai-blueprints/templates/',
            'df-ai-blueprints/rooms/templates/' } },
    }
    local ok_all = true
    for _, d in ipairs(dirs) do
        local found = false
        for _, path in ipairs(d[2]) do
            local ok_list, files = pcall(dfhack.filesystem.listdir, path)
            if ok_list and type(files) == 'table' and #files > 0 then
                found = true
                local n_json = 0
                for _, fname in ipairs(files) do
                    if fname:match('%.json$') then n_json = n_json + 1 end
                end
                print('  ' .. d[1] .. ': ' .. path .. ' (' .. n_json .. ' json entries)')
                break
            end
        end
        if not found then
            ok_all = false
            print('  MISSING: no ' .. d[1] .. ' directory found')
        end
    end
    if ok_all then
        print('df-ai-blueprints is set up correctly.')
    else
        print('df-ai-blueprints is INCOMPLETE — download the release archive '
            .. 'and keep the df-ai-blueprints/ folder next to Dwarf Fortress.exe')
    end
end

local function print_help()
    print [[df-ai — automatic fortress manager (port of BenLubar/df-ai)

Usage:
  enable df-ai              Start the AI. Safe to run at the DF title
                            screen: it auto-embarks (or loads your
                            latest fort save) and takes over from there.
  disable df-ai             Stop the AI (designations/buildings stay).
  df-ai status              Citizens, military, rooms, tasks, watched
                            items, priority rules in progress.
  df-ai report              Write df-ai-report.log and df-ai-report.json.
  df-ai validate            Check the installed blueprint files.
  df-ai abandon             Exit DF immediately without saving.
  df-ai embark              Manually trigger one auto-embark attempt.
  df-ai enable <option>     Toggle: events, camera, trade_confirm.
  df-ai disable <option>    Same options reversed.
  df-ai version             Build information.

Config file: dfhack-config/df-ai.json
  manage_labors             'autolabor' (default) | 'labormanager' | ''
  dfhack_tools              true — enable bundled DFHack automation
                            (autochop, seedwatch; autoclothing is off by
                            default because stocks.lua also orders clothes;
                            each has its own dfhack_tools_<name> key)
  embark_continue_fort      true — prefer loading your latest fort save
  embark_mode               'finder' (default) | 'quick' | 'scored'
  world_size, world_history, world_minerals   presets 0-4 (defaults 1, 1, 3)
  camera                    true — camera follows interesting events
                            (yields for 2400 ticks after a manual pan)
  trade_confirm             false — auto-press Trade after marking goods;
                            goods auto-mark whenever the trade screen is
                            open and a caravan sits at the depot

Blueprints: df-ai-blueprints/ must sit inside your DF directory
(plans/, templates/, instances/).]]
end

local function handle_command(args)
    if not args or #args == 0 then
        print_status()
        return
    end

    local cmd = args[1]
    if cmd == 'version' then
        print_version()
    elseif cmd == 'help' or cmd == '?' then
        print_help()
    elseif cmd == 'status' then
        print_status()
    elseif cmd == 'embark' then
        -- manual trigger for the auto-embark flow
        if the_ai and the_ai.embark then
            safe(function() the_ai.embark:on_viewscreen(true) end, 'embark')
        else
            print('df-ai is not running (enable it first).')
        end
    elseif cmd == 'report' then
        if the_ai then
            local report = the_ai:report()
            -- C++ ai report wrote df-ai-report.log (plain text); the
            -- JSON sidecar stays for tooling
            local f = io.open('df-ai-report.log', 'w')
            if f then
                f:write(report)
                f:write('\n')
                f:close()
            end
            json.encode_file({report = report}, 'df-ai-report.json', {pretty = true})
            print('Report written to df-ai-report.log (and df-ai-report.json)')
        else
            print('df-ai is not running.')
        end
    elseif cmd == 'abandon' then
        if the_ai then
            the_ai:abandon()
        else
            print('df-ai is not running.')
        end
    elseif cmd == 'enable' and args[2] then
        handle_toggle(args[2], true)
    elseif cmd == 'disable' and args[2] then
        handle_toggle(args[2], false)
    elseif cmd == 'validate' then
        validate_blueprints()
    else
        print('Unknown command: ' .. cmd)
        print('Available: status, help, version, report, embark, abandon, '
            .. 'enable <events|camera>, disable <events|camera>, validate')
    end
end

-- ============================================================
-- State-change hook (re-registered on every run of this script;
-- idempotent because all state lives in the persistent env above)
-- ============================================================

dfhack.onStateChange[GLOBAL_KEY] = function(sc)
    if sc == SC_MAP_LOADED then
        if ai_enabled then
            safe(function()
                if not the_ai then
                    the_ai = AI:new()
                    the_ai:init()
                end
                the_ai:startup()
            end, 'startup')
        end
    elseif sc == SC_MAP_UNLOADED then
        if the_ai then
            safe(function() the_ai:shutdown() end, 'shutdown')
        end
    elseif sc == SC_VIEWSCREEN_CHANGED then
        -- auto-embark watcher (pre-fortress screens only)
        if ai_enabled and the_ai and not dfhack.isMapLoaded() then
            safe(function()
                if the_ai.embark and the_ai.embark.on_viewscreen then
                    the_ai.embark:on_viewscreen()
                end
            end, 'embark watcher')
        end
        -- pause visibility: the old C++ build logged every unknown
        -- viewscreen the game got stuck on (once per name). Cheap and
        -- it tells the user exactly what is blocking the AI.
        safe(function()
            local ok_p, paused = pcall(function()
                return df.global.pause_state end)
            if ok_p and paused and the_ai and the_ai.is_dwarfmode_viewscreen
                and not the_ai:is_dwarfmode_viewscreen() then
                local ok_v, view = pcall(function()
                    return dfhack.gui.getCurViewscreen(true) end)
                if ok_v and view then
                    the_ai:note_unknown_viewscreen(view)
                end
            end
        end, 'viewscreen watcher')
        -- r3.10 (C++ ai.cpp): the save/abandon option screen is a
        -- persistence checkpoint — the player is about to save, so the
        -- plan state must be up to date
        safe(function()
            local ok_v, view = pcall(function()
                return dfhack.gui.getCurViewscreen(true) end)
            if ok_v and view and the_ai and view._type == df.viewscreen_optionst then
                the_ai:persist_checkpoint()
            end
        end, 'option-screen persist')
    elseif sc == SC_WORLD_UNLOADED then
        -- C++ parity: "world unloaded, disabling self" (ai.cpp). All
        -- module state is dead the moment the save goes away.
        if the_ai then
            safe(function() the_ai:on_state_change(sc) end, 'world unload')
        end
    end
end

-- Module mode: dfhack.reqscript / run_script_with_env(module=true) expect the
-- module table back. Without this guard the script falls through to
-- handle_command() and prints "df-ai is not running." at every boot
-- (script-manager scans all scripts as modules at DFHack startup).
if moduleMode then
    return AI
end

if dfhack_flags and dfhack_flags.enable then
    if dfhack_flags.enable_state then
        ai_enabled = true
        safe(function()
            if not the_ai then
                the_ai = AI:new()
                the_ai:init()
            end
            -- if a fortress map is already loaded, start right away;
            -- otherwise arm the auto-embark watcher for the title flow
            if dfhack.isMapLoaded() then
                the_ai:startup()
            else
                the_ai:arm_embark_watch()
            end
        end, 'enable')
        print('df-ai enabled' ..
            (the_ai and the_ai.config and the_ai.config.random_embark
                and ' (auto-embark on)' or ''))
    else
        ai_enabled = false
        if the_ai then
            if dfhack.isMapLoaded() then
                safe(function() the_ai:persist_checkpoint() end, 'disable checkpoint')
            end
            safe(function() the_ai:shutdown() end, 'shutdown')
        end
        the_ai = nil
        print('df-ai disabled')
    end
    return
end

handle_command({...})
