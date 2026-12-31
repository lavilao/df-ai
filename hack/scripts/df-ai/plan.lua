-- Organiza la secuencia de obras, muebles y zonas.
--[====[
df-ai/plan
==========

Tags: fort automation

Organiza la secuencia de obras, muebles y zonas.

Componente interno de df-ai. Se inicia con el bot mediante enable df-ai.
Consulta el avance de las salas y las tareas con df-ai status.
]====]
--@module = true

local json = require('json')
local compat = nil
pcall(function() compat = dfhack.run_script_with_env(nil, 'df-ai/compat', { module = true }) end)
local rooms_module = nil
local blueprint_module = nil
local priorities_module = nil
local persist_module = nil
-- forward declaration: the dig-pipeline block below runs before the
-- logging helpers are (lexically) defined — without this the upvalue
-- resolves to a nil global at runtime
local describe_room

-- Task types
local TASK_TYPE = {
    check_rooms = 'check_rooms',
    want_dig = 'want_dig',
    dig_room = 'dig_room',
    dig_room_immediate = 'dig_room_immediate',
    construct_tradedepot = 'construct_tradedepot',
    construct_workshop = 'construct_workshop',
    construct_farmplot = 'construct_farmplot',
    construct_furnace = 'construct_furnace',
    construct_stockpile = 'construct_stockpile',
    construct_activityzone = 'construct_activityzone',
    construct_windmill = 'construct_windmill',
    monitor_farm_irrigation = 'monitor_farm_irrigation',
    setup_farmplot = 'setup_farmplot',
    furnish = 'furnish',
    check_furnish = 'check_furnish',
    check_construct = 'check_construct',
    dig_cistern = 'dig_cistern',
    dig_garbage = 'dig_garbage',
    check_idle = 'check_idle',
    monitor_cistern = 'monitor_cistern',
    monitor_room_value = 'monitor_room_value',
    rescue_caged = 'rescue_caged',
}

local Plan = {}
Plan.__index = Plan

-- ============================================================
-- Construction
-- ============================================================

function Plan.new(ai)
    local o = {
        ai = ai,
        tasks_generic = {},
        unsupported_tasks = {},
        tasks_furniture = {},
        bg_idx_generic = nil,
        bg_idx_furniture = nil,
        rooms = {},
        corridors = {},
        room_category = {},
        important_workshops = {
            df.workshop_type.Butchers,
            df.workshop_type.Quern,
            df.workshop_type.Farmers,
            df.workshop_type.Mechanics,
            df.workshop_type.Still,
        },
        important_workshops2 = {
            df.furnace_type.Smelter,
            df.furnace_type.WoodFurnace,
        },
        important_workshops3 = {
            df.workshop_type.Loom,
            df.workshop_type.Craftsdwarfs,
            df.workshop_type.Tanners,
            df.workshop_type.Kitchen,
        },
        fort_entrance = nil,
        past_initial_phase = false,
        should_search_for_metal = false,
        last_update_year = -1,
        last_update_tick = -1,
        checkroom_idx = 0,
        nrdig = {},
        plan_config = nil,
        templates = {},
        setup_done = false,
        degraded = false,
        degraded_cooldown = 0,
        degraded_backoff = 0,
        cavern_max_level = -1,
        cavern_scan = nil,
        builder = nil,
        builder_started = false,
        priority_rules = {},
    }
    setmetatable(o, Plan)
    return o
end

function Plan:startup()
    if self.setup_done and not self.degraded then return end
    self:load_rooms_module()
    -- r3.10 (C++ plan_persist.cpp parity): a plan restored from the world
    -- save replaces the whole blueprint setup. Without this, every
    -- save+reload re-placed the fortress over the existing one (duplicate
    -- bedrooms, doubled traps, corridors re-dug through workshops).
    if persist_module and not self.setup_done then
        if persist_module.load(self, rooms_module,
            self.ai and self.ai.population,
            function(msg) self:_log(msg) end) then
            -- rebuild priority rules from the plan JSON, then restore
            -- their working latches (the rules themselves are static;
            -- only `working` is stateful)
            self:add_task(TASK_TYPE.check_rooms)
            self:add_task(TASK_TYPE.check_idle)
            if priorities_module then
                self:load_plan_config()
                if self.plan_config and self.plan_config.priorities then
                    self.priority_rules = priorities_module.prepare(self.plan_config.priorities)
                    persist_module.restore_priority_state(self)
                end
            end
            self:stop_irrigation()
            -- Repair saves that counted an intact floor as an excavated stair.
            for _, r in ipairs(self.rooms) do
                if (r.status == 'finished' or r.status == 'dug') and r:missing_down_stair() then
                    r.status = 'dig'
                    self:add_task(TASK_TYPE.dig_room, r)
                    r:dig()
                end
            end
            self:_log('setup complete (restored): ' .. #self.rooms
                .. ' rooms, ' .. #self.corridors .. ' corridors')
            return
        end
    end
    self:load_blueprint()
    if self.builder_started then return end
    if self:plan_setup() then
        self.builder_started = true
        -- rooms are installed by _finish_setup() once the resumable
        -- placement builder completes (Plan:update steps it)
    else
        -- setup stays pending: Plan:update retries (map blocks may not
        -- be loaded yet on the very first ticks after embark)
        self.setup_attempts = (self.setup_attempts or 0) + 1
        dfhack.println('[df-ai] plan setup deferred (attempt ' .. self.setup_attempts .. ')')
    end
end

function Plan:load_rooms_module()
    local ok, mod = pcall(dfhack.run_script_with_env, nil, 'df-ai/rooms', {module=true})
    if ok then
        rooms_module = mod
    end
    local okb, modb = pcall(dfhack.run_script_with_env, nil, 'df-ai/blueprint', {module=true})
    if okb then blueprint_module = modb end
    local okp, modp = pcall(dfhack.run_script_with_env, nil, 'df-ai/priorities', {module=true})
    if okp then priorities_module = modp end
    local okpers, modpers = pcall(dfhack.run_script_with_env, nil, 'df-ai/persist', {module=true})
    if okpers then persist_module = modpers end
end

-- Just the plan JSON (no templates) — enough for the priority rules on
-- the persistence-restore path.
function Plan:load_plan_config()
    self.plan_config = nil
    for _, path in ipairs({
        'df-ai-blueprints/plans/generic01.json',
        'df-ai-53.18-r1/df-ai-blueprints/plans/generic01.json',
        'plans/generic01.json',
    }) do
        local ok_p, p = pcall(json.decode_file, path)
        if ok_p and p then
            self.plan_config = p
            return
        end
    end
end

function Plan:update()
    self.last_update_year = df.global.cur_year
    self.last_update_tick = df.global.cur_year_tick

    if not self.setup_done then
        if self.builder then
            -- r3.8: the builder has its OWN repeating task (every 2
            -- ticks, time-budgeted) — see step_builder(). Plan:update
            -- runs at the C++ 240-tick cadence and must not gate the
            -- layout progress.
            return
        end
        -- bounded retry: setup failed at startup (e.g. map not ready).
        -- After the last attempt we MUST still leave setup_done true
        -- eventually: a permanent setup_done=false silences the whole
        -- plan pipeline (no checking, no persistence, no recovery).
        -- Enter degraded mode and keep retrying placement in the
        -- background instead.
        self.setup_attempts = self.setup_attempts or 0
        if self.setup_attempts < 10 then
            self:startup()
        else
            self:_enter_degraded_setup(
                'setup attempts exhausted (map never became placeable)')
        end
        return
    end

    -- Degraded mode (placement failed): stocks, population and camera
    -- keep running, and we periodically retry the layout with a capped
    -- exponential backoff. The first retry arms on entering degraded
    -- mode; a successful builder clears the flag in _finish_setup.
    if self.degraded and #self.rooms == 0 and not self.builder then
        self.degraded_cooldown = (self.degraded_cooldown or 0) - 1
        if self.degraded_cooldown <= 0 then
            local backoff = math.min((self.degraded_backoff or 0) + 1, 20)
            self.degraded_backoff = backoff
            -- updates run at 240 ticks: retry after 20..480 updates
            self.degraded_cooldown = 20 * backoff
            self.setup_attempts = 0
            self:_log('degraded setup: retrying fortress placement (attempt '
                .. backoff .. ')')
            self:startup()
            return
        end
    end

    -- r3.5: the task queues are processed HERE, from the update loop.
    -- r3.4 registered dfhack.onStateChange handlers keyed on
    -- SC_VIEWSCREEN_CHANGED — one task per viewscreen CHANGE. With the
    -- fort running at rest no viewscreen ever changes, so the queues
    -- never advanced a single task: rooms were placed, then nothing.
    -- No dig designations, no constructions, no furnishing —
    -- "the dwarves don't seem to do anything".
    -- Aim to visit an ordinary queue within four 240-tick updates, not
    -- several game days. Each queue also has an 8ms CPU budget below.
    self:process_tasks_generic(math.min(32, math.max(8, math.ceil(#self.tasks_generic / 4))))
    self:process_tasks_furniture(math.min(32, math.max(4, math.ceil(#self.tasks_furniture / 4))))

    -- r3.13: C++ Plan::start_ore_search consumer (rule 18 only set the
    -- flag before this: the metal industry never got raw ore)
    pcall(function() self:search_metal() end)
end

-- r3.8: dedicated time-budgeted driver for the resumable placement
-- builder. Registered from df-ai.lua at a 2-tick cadence while a
-- layout is running; each call does at most ~8 ms of placement work so
-- the game keeps rendering at full speed (the r3.7 engine did up to
-- 750 tries per call — seconds of blocking per 25 ticks on a real
-- 192x192 map, freezing the game the moment df-ai was enabled).
function Plan:step_builder()
    if not self.builder or self.builder.done then return end
    -- r3.15: 8 ms every 2 ticks spent only ~8% of one core on layout,
    -- so a real 455-room fortress sat in "Placement: working" for many
    -- minutes with ZERO rooms/tasks and idle dwarves. 32 ms keeps the
    -- frame responsive (the builder yields every ~3 ms) while finishing
    -- setup ~4x sooner.
    self.builder:step_ms(32)
    if self.builder.done then
        self:_finish_setup()
    end
end

function Plan:add_task(task_type, room, furniture, item_id)
    -- C++ Plan::add_task is deduplicating on (type, room, furniture,
    -- item_id) — without this, construct_room + checkroom + check_furnish
    -- re-queue the same furniture every pass and one cage trap ends up
    -- with a dozen live furnish tasks (the r3.6 trap spam loop).
    local target = task_type == TASK_TYPE.furnish
        and self.tasks_furniture or self.tasks_generic
    for _, t in ipairs(self.unsupported_tasks) do
        if t.type == task_type and t.room == room and t.furniture == furniture
            and t.item_id == (item_id or -1) then return end
    end
    for _, t in ipairs(target) do
        if t.type == task_type and t.room == room
            and t.furniture == furniture
            and (t.item_id or -1) == (item_id or -1) then
            return
        end
    end
    local t = {
        type = task_type,
        room = room,
        furniture = furniture,
        item_id = item_id or -1,
        last_status = '',
    }
    table.insert(target, t)
end

-- ============================================================
-- Blueprint loading — loads plan JSON + all templates
-- ============================================================

function Plan:load_blueprint()
    self.rooms = {}
    self.corridors = {}
    self.room_category = {}
    self.templates = {}
    self.plan_config = nil

    local plan = nil
    -- release layout, nested-zip layout, repo checkout layout
    for _, path in ipairs({
        'df-ai-blueprints/plans/generic01.json',
        'df-ai-53.18-r1/df-ai-blueprints/plans/generic01.json',
        'plans/generic01.json',
    }) do
        local ok_p, p = pcall(json.decode_file, path)
        if ok_p and p then
            plan = p
            break
        end
    end
    if not plan then
        dfhack.println('[df-ai] Failed to load plan: make sure the df-ai-blueprints/ folder is inside your Dwarf Fortress directory.')
        return
    end
    self.plan_config = plan

    -- Load all templates from standard directories
    local template_bases = {
        'generic01_start', 'generic01_corridor', 'generic01_corridor_stair',
        'generic01_bedroom', 'generic01_bedrooms', 'generic01_dormitory',
        'generic01_dininghall', 'generic01_nobleroom', 'generic01_stockpile',
        'generic01_workshop_3x3', 'generic01_workshop_5x5', 'generic01_workshop_1x1',
        'generic01_farmplot', 'generic01_barracks', 'generic01_infirmary',
        'generic01_jail', 'generic01_cemetery', 'generic01_location',
        'generic01_depot', 'generic01_outpost_entrance', 'generic01_mineshaft',
        'generic01_mineshaft_segment', 'generic01_pasture', 'generic01_pitting_tower',
        'generic01_cage_trap', 'generic01_outdoor_farm', 'generic01_apiary',
        'generic01_well', 'generic01_stair', 'generic01_underground_farm_start',
        'generic01_underground_farm_extension',
    }

    for _, base in ipairs(template_bases) do
        -- Three supported layouts, tried in order:
        --   1. Release package: df-ai-blueprints/templates/<base>/
        --   2. Release zip extracted without merging the top folder:
        --      df-ai-53.18-r1/df-ai-blueprints/templates/<base>/
        --   3. Repo checkout:    df-ai-blueprints/rooms/templates/<base>/
        -- NOTE: dfhack.filesystem.listdir on a missing dir does NOT error —
        -- it returns nil. Always type-check the result.
        local loaded_any = false
        for _, dir in ipairs({
            'df-ai-blueprints/templates/' .. base .. '/',
            'df-ai-53.18-r1/df-ai-blueprints/templates/' .. base .. '/',
            'df-ai-blueprints/rooms/templates/' .. base .. '/',
        }) do
            local ok_list, result = pcall(dfhack.filesystem.listdir, dir)
            if ok_list and type(result) == 'table' then
                for _, fname in ipairs(result) do
                    if fname:match('%.json$') then
                        local ok_t, tmpl = pcall(json.decode_file, dir .. fname)
                        if ok_t and tmpl then
                            local key = base .. '/' .. fname:gsub('%.json$', '')
                            self.templates[key] = tmpl
                            loaded_any = true
                        else
                            dfhack.println('[df-ai] warning: bad template JSON: ' .. dir .. fname)
                        end
                    end
                end
                break -- first layout that exists wins
            end
        end
        if not loaded_any then
            dfhack.println('[df-ai] note: no templates for ' .. base .. ' (skipped)')
        end
    end

    local n_templates = self:_count_templates()
    dfhack.println('[df-ai] Loaded plan config + ' .. n_templates .. ' templates')
    if n_templates == 0 then
        dfhack.println('[df-ai] WARNING: no room templates found. Make sure the df-ai-blueprints/ folder is inside your Dwarf Fortress directory.')
    end
end

function Plan:_count_templates()
    local n = 0
    for _ in pairs(self.templates) do n = n + 1 end
    return n
end

function Plan:_template_orientations(base_name)
    -- Return list of template keys matching base_name
    local matches = {}
    for key in pairs(self.templates) do
        if key:find(base_name .. '/') == 1 then
            table.insert(matches, key)
        end
    end
    return matches
end

-- ============================================================
-- Plan setup — find embark, place rooms, connect corridors
-- ============================================================

function Plan:plan_setup()
    -- Returns true when the placement BUILDER was started; the rooms
    -- themselves are installed by _finish_setup() when it completes.
    if not self.plan_config then
        dfhack.println('[df-ai] No plan config loaded, skipping setup')
        return false
    end

    if not rooms_module then
        self:load_rooms_module()
        if not rooms_module then
            dfhack.println('[df-ai] Rooms module not available, skipping setup')
            return false
        end
    end
    if not blueprint_module then
        dfhack.println('[df-ai] Blueprint module not available, skipping setup')
        return false
    end

    -- Find the embark surface position
    local entrance = self:find_fort_entrance()
    if not entrance then
        dfhack.println('[df-ai] Could not find fort entrance location')
        return false
    end
    self.fort_entrance = entrance
    dfhack.println('[df-ai] Fort entrance at ' .. entrance.x .. ',' .. entrance.y .. ',' .. entrance.z)

    -- The wagon building overlaps the start blueprint's outdoor room;
    -- the plan deconstructs wagons anyway (priority rule), so exempt
    -- its tiles from the building checks.
    local wagon_tiles = {}
    pcall(function()
        for _, bld in ipairs(df.global.world.buildings.all) do
            local ok_w, is_wagon = pcall(function()
                return df.building_wagonst:is_instance(bld)
            end)
            if ok_w and is_wagon then
                for x = bld.x1, bld.x2 do
                    for y = bld.y1, bld.y2 do
                        wagon_tiles[x .. ',' .. y .. ',' .. bld.z] = true
                    end
                end
            end
        end
    end)

    local ok, builder = pcall(blueprint_module.start_build, rooms_module, {
        entrance = entrance,
        retry = self.degraded_backoff or 0,
        log = function(msg) self:_log(msg) end,
        wagon_tiles = wagon_tiles,
    })
    if not ok or not builder then
        dfhack.printerr('[df-ai] blueprint builder failed to start: ' .. tostring(builder))
        return false
    end
    self.builder = builder
    return true
end

-- The builder finished: install rooms, wire the priority rules, and
-- start the task pipeline (check_rooms + check_idle are PERSISTENT
-- tasks — the C++ never deletes them).
function Plan:_finish_setup()
    local ok, rooms, corridors, fort_entrance, stats = self.builder:result()
    self.builder = nil
    if not ok then
        dfhack.printerr('[df-ai] fortress placement failed: ' .. tostring(rooms))
        -- NEVER leave setup_done false forever: enter degraded mode so
        -- the rest of the plan pipeline (and persistence) keeps running
        -- while Plan:update retries placement with backoff.
        self:_enter_degraded_setup('placement failed: ' .. tostring(rooms))
        return
    end

    self.degraded = false
    self.degraded_backoff = 0
    self.degraded_cooldown = 0
    self.rooms = rooms
    self.corridors = corridors
    self.fort_entrance = fort_entrance
    self.room_category = {}
    for _, r in ipairs(rooms) do
        local cat = self.room_category[r.type] or {}
        table.insert(cat, r)
        self.room_category[r.type] = cat
    end

    if priorities_module and self.plan_config
        and self.plan_config.priorities then
        self.priority_rules = priorities_module.prepare(self.plan_config.priorities)
    end

    self:add_task(TASK_TYPE.check_rooms)
    self:add_task(TASK_TYPE.check_idle)
    self.past_initial_phase = false
    self.should_search_for_metal = false
    self.setup_done = true
    if self.ai and self.ai.persist_checkpoint then self.ai:persist_checkpoint() end

    -- layout summary (one line per room type)
    local by_type = {}
    for _, r in ipairs(self.rooms) do
        local key = r.type
        if r.workshop_type ~= nil then
            local ok2, name = pcall(function()
                return df.workshop_type[r.workshop_type]
            end)
            if ok2 and name then key = key .. '/' .. tostring(name) end
        elseif r.stockpile_type then
            key = key .. '/' .. tostring(r.stockpile_type)
        elseif r.location_type then
            key = key .. '/' .. tostring(r.location_type)
        end
        by_type[key] = (by_type[key] or 0) + 1
    end
    local summary = {}
    for k, n in pairs(by_type) do
        table.insert(summary, n .. 'x ' .. k)
    end
    table.sort(summary)
    self:_log('layout: ' .. table.concat(summary, ', '))
    self:_log('placement stats: ' .. (stats and stats.placed or 0)
        .. ' blueprints, ' .. (stats and stats.tries or 0) .. ' tries')
    dfhack.println('[df-ai] Setup complete: ' .. #self.rooms .. ' rooms, '
        .. #self.corridors .. ' corridors, '
        .. #self.priority_rules .. ' priority rules')
end

-- Placement could not be completed. Keep the AI functional (stocks,
-- population, camera, persistence all gate on setup_done) and retry the
-- layout later with a capped exponential backoff from Plan:update.
function Plan:_enter_degraded_setup(reason)
    if self.degraded and self.setup_done then
        self.builder, self.builder_started = nil, false
        return
    end
    self.degraded = true
    self.setup_done = true
    self.builder = nil
    self.builder_started = false
    self.setup_attempts = 0
    self.degraded_backoff = 0
    -- first retry after one update (240 ticks)
    self.degraded_cooldown = 1
    dfhack.printerr('[df-ai] setup incomplete: ' .. tostring(reason)
        .. ' — continuing in degraded mode (retrying layout in the background)')
    if self._log then
        self:_log('degraded setup: ' .. tostring(reason)
            .. '; stocks/population keep running, layout retry scheduled')
    end
    self:add_task(TASK_TYPE.check_rooms)
    self:add_task(TASK_TYPE.check_idle)
end

-- Ground shapes for the surface scan. Enum-table lookups are plain table
-- indexing (a missing name yields nil, no throw) — unlike struct FIELD
-- reads, which throw on anything that does not exist in 53.16.
local GROUND_SHAPES
local function is_ground_shape(shape)
    if not GROUND_SHAPES then
        GROUND_SHAPES = {}
        for _, name in ipairs({ 'FLOOR', 'WALL', 'RAMP', 'STAIR_UP',
            'STAIR_DOWN', 'STAIR_UPDOWN', 'BROOK_TOP' }) do
            local v = df.tiletype_shape[name]
            if v ~= nil then GROUND_SHAPES[v] = true end
        end
    end
    return GROUND_SHAPES[shape] == true
end

-- Walk down from the top of the map at (x, y) until solid ground is found
-- (skips trees, shrubs, and open air). Returns the z of the first ground
-- tile, or nil. Every DF field read is pcall-wrapped: the 53.16 wrapper
-- THROWS on any field that does not exist.
local function ground_z_at(x, y, z_top)
    for z = z_top, 0, -1 do
        local ok_b, block = pcall(dfhack.maps.getTileBlock, x, y, z)
        if ok_b and block then
            local ok_t, tile = pcall(function()
                return block.tiletype[x % 16][y % 16]
            end)
            if ok_t and tile then
                local ok_a, shape = pcall(function()
                    return df.tiletype.attrs[tile].shape
                end)
                if ok_a and is_ground_shape(shape) then
                    return z
                end
            end
        end
    end
    return nil
end

function Plan:find_fort_entrance()
    -- v50 REMOVED plotinfo.embark_pos entirely, and reading a struct field
    -- that does not exist THROWS in the DFHack Lua wrapper — that single
    -- read is what crashed AI startup ("startup failed: ...embark_pos:
    -- not found") and left the dwarves doing nothing.
    -- Also NOTE: dfhack.maps.getMapSize does NOT exist in 53.16 (it is
    -- getTileSize, and it returns x, y, z as THREE values — not a table).
    -- The original df-ai anchors the plan where the embark wagon stands:
    --   1. the wagon building (placed by the game at every new embark)
    --   2. the citizen centroid (reclaims, or the wagon already gone)
    --   3. a surface scan at the map center (last resort)
    local ok_s, mw, mh, md = pcall(function()
        return dfhack.maps.getTileSize()
    end)
    -- NOTE: 0 is truthy in Lua — at the title screen getTileSize returns
    -- 0,0,0, and those must count as "no map"
    if not ok_s or not mw or not mh or not md
        or mw <= 0 or mh <= 0 or md <= 0 then
        return nil
    end
    local world = df.global.world

    -- 1) the embark wagon
    local ok_bld, buildings = pcall(function()
        return world and world.buildings and world.buildings.all or nil
    end)
    if ok_bld and buildings then
        for _, b in ipairs(buildings) do
            local ok_w, is_wagon = pcall(function()
                return df.building_wagonst:is_instance(b)
            end)
            if ok_w and is_wagon and b then
                local ok_c, wx, wy = pcall(function()
                    return math.floor((b.x1 + b.x2) / 2), math.floor((b.y1 + b.y2) / 2)
                end)
                if ok_c and wx and wx >= 0 then
                    local wz = ground_z_at(wx, wy, b.z) or b.z
                    return { x = wx, y = wy, z = wz }
                end
            end
        end
    end

    -- 2) the citizen centroid
    local ok_u, units = pcall(function()
        return world and world.units and world.units.all or nil
    end)
    if ok_u and units then
        local sx, sy, sz, n = 0, 0, 0, 0
        for _, u in ipairs(units) do
            local ok_c, is_c = pcall(function()
                return dfhack.units.isCitizen(u, true) and dfhack.units.isAlive(u)
            end)
            if ok_c and is_c then
                -- 53.16: getPosition returns x, y, z as three values
                local ok_p, ux, uy, uz = pcall(function()
                    return dfhack.units.getPosition(u)
                end)
                if ok_p and ux and ux >= 0 and uy and uz then
                    sx, sy, sz, n = sx + ux, sy + uy, sz + uz, n + 1
                end
            end
        end
        if n > 0 then
            return {
                x = math.floor(sx / n + 0.5),
                y = math.floor(sy / n + 0.5),
                z = math.floor(sz / n + 0.5),
            }
        end
    end

    -- 3) map-center surface scan (integer coordinates: (size - 1) / 2
    -- avoids x.5 on odd maps; non-integer tile indices throw)
    local center_x = math.floor((mw - 1) / 2)
    local center_y = math.floor((mh - 1) / 2)
    local z = ground_z_at(center_x, center_y, md - 1)
    if z then
        return { x = center_x, y = center_y, z = z }
    end
    -- last resort: top of the map (a plan anchored in a tree beats no plan)
    return { x = center_x, y = center_y, z = md - 1 }
end

-- ============================================================
-- C++-parity dig pipeline (r3.7): wantdig -> want_dig -> digroom
-- (recursive over accesspath) -> dig_room -> is_dug -> construct.
--
-- The OLD code here placed rooms in a radial ring around the entrance
-- with no rock checks and BFS'd corridors afterwards — rooms ended up
-- sealed in rock and unreachable (the "no veo movimiento" fort). The
-- blueprint engine (blueprint.lua) now guarantees reachability
-- structurally: every room's accesspath chains to the entrance
-- stairwell, and digroom() below digs PARENTS FIRST.
-- ============================================================

-- Plan::wantdig — request a room to be dug (queue codes: 0 = default,
-- 1 = outdoor, -1 bedroom, -2 dining/barracks/noble, -3 farmplot,
-- -4 pasture). Adds a want_dig task; the actual dig waits for a free
-- slot (nrdig < wantdig_max) unless immediate.
-- r3.12: rooms that just gave up digging (stall reset — designations
-- unreachable) take a cooldown before they are requested again, so the
-- priority engine can make progress on the rest of the fortress
-- instead of spinning on the first unreachable room.
local DIG_GIVEUP_BACKOFF = 12000 -- 10 game days
function Plan:wantdig(r, queue)
    if not r or r.status ~= 'plan' then return false end
    if r.queue_dig then return false end
    if r._dig_gave_up
        and (self:_tick_now() - r._dig_gave_up) < DIG_GIVEUP_BACKOFF then
        return false
    end
    if queue ~= nil then r.queue = queue end
    r.queue_dig = true
    self:add_task(TASK_TYPE.want_dig, r)
    return true
end

-- Plan::digroom — start digging NOW (status plan -> dig), then
-- recursively dig the whole accesspath chain (parents first!), the
-- linked input stockpiles, and queue furnish tasks for the layout.
function Plan:digroom(room, immediate)
    if not room then return false end
    if room.status ~= 'plan' then return false end
    if room._dig_gave_up and self:_tick_now() - room._dig_gave_up < DIG_GIVEUP_BACKOFF then
        return false
    end
    room.queue_dig = false
    room.status = 'dig'
    -- r3.12: fresh stall-tracking window for the dig task
    room._dig_stall = 0
    room._dig_last_remaining = nil
    room._dig_gave_up = nil
    -- Mark the room first to break cycles, then designate the access route.
    for _, ap in ipairs(room.accesspath or {}) do
        self:digroom(ap, immediate)
    end
    local designated = room:dig()
    self:add_task(immediate and TASK_TYPE.dig_room_immediate
        or TASK_TYPE.dig_room, room)
    -- linked input stockpiles (e.g. wood pile next to the carpenter)
    for _, r2 in ipairs(self.rooms) do
        if r2.workshop_room == room then
            self:digroom(r2, immediate)
        end
    end

    if designated and designated > 0 then
        self:_log('digging ' .. describe_room(room) .. ' (queue '
            .. tostring(room.queue) .. ', ' .. designated .. ' tiles designated)')
    else
        self:_log('digging ' .. describe_room(room) .. ' (queue '
            .. tostring(room.queue) .. ', ' .. room:dig_remaining() .. ' tiles of rock)')
    end
    return true
end

-- Plan::furnish_room — queue furnish tasks for every unbuilt,
-- non-ignored furniture item of a room.
function Plan:furnish_room(r)
    if not r then return end
    for _, f in ipairs(r.layout or {}) do
        if not f.ignore and f.bld_id < 0 then
            self:add_task(TASK_TYPE.furnish, r, f)
        end
    end
end


-- ============================================================
-- Task queue processing (r3.5)
--
-- r3.4 drove both queues from dfhack.onStateChange[SC_VIEWSCREEN_CHANGED]
-- handlers — one task per viewscreen CHANGE. With the fort running at
-- rest no viewscreen ever changes, so the queues never advanced: the
-- plan placed its rooms and then sat there forever. No dig, no
-- constructions, no furnishing, no manager-driven work.
--
-- The C++ original (plan_task.cpp) processes both queues from
-- Plan::update, which the event manager calls every 1000 ticks: when a
-- queue is drained, the next update restarts it from the top, and a
-- per-frame once-callback walks one task per frame until drained
-- update-driven bounded batches (Plan:update runs every 240 ticks).
-- Each queue gets up to 8ms and 32 tasks per update; exhausted passes
-- retain the C++ 1000-tick restart cadence.
-- ============================================================

local TICKS_PER_YEAR = 12 * 28 * 24 * 50

-- ============================================================
-- Logging (r3.6): every phase of the plan pipeline reports to the
-- console so a stuck fort is diagnosable from the log alone.
-- - one-time events log immediately
-- - recurring "waiting" reasons are throttled per task (once / 1200
--   ticks) so the log stays readable
-- ============================================================

describe_room = function(r)
    if not r then return '<nil>' end
    local t = tostring(r.type)
    if r.workshop_type ~= nil then
        local ok, name = pcall(function()
            local wt = df.workshop_type
            for v = wt._first_item or 0, wt._last_item or 999 do
                if v == r.workshop_type then return wt[v] end
            end
        end)
        if ok and name then t = t .. '/' .. name end
    elseif r.stockpile_type then
        t = t .. '/' .. tostring(r.stockpile_type)
    elseif r.corridor_type then
        t = t .. '/' .. tostring(r.corridor_type)
    end
    if not r.min then return t .. ' (unknown location)' end
    return t .. ' ' .. tostring(r.min.x) .. ',' .. tostring(r.min.y) .. ','
        .. tostring(r.min.z) .. ' q' .. tostring(r.queue)
end

function Plan:_log(msg)
    dfhack.println('[df-ai:plan] ' .. msg)
end

function Plan:_log_task(t, msg)
    -- throttle recurring per-task messages
    t._last_log = t._last_log or {}
    local now = self:_tick_now()
    if t._last_log[msg] and (now - t._last_log[msg]) < 1200 then
        return
    end
    t._last_log[msg] = now
    self:_log('task ' .. tostring(t.type) .. ' [' .. describe_room(t.room) .. ']: ' .. msg)
end

local function task_log_once(self, t, msg)
    if t._logged_once == nil then t._logged_once = {} end
    if t._logged_once[msg] then return end
    t._logged_once[msg] = true
    self:_log('task ' .. tostring(t.type) .. ' [' .. describe_room(t.room) .. ']: ' .. msg)
end
function Plan:_tick_now()
    local y = df.global.cur_year or 0
    local t = df.global.cur_year_tick or 0
    return y * TICKS_PER_YEAR + t
end

-- Concurrent-dig cap (C++ wantdig_max: max(stock pick count, 2)).
function Plan:_wantdig_max()
    local n = 2
    if self.ai and self.ai.stocks and self.ai.stocks.count_total then
        local picks = self.ai.stocks.count_total['pick']
        if picks and picks > n then n = picks end
    end
    return n
end

-- Missing supplies are temporary. Keep the task and let other rooms advance.
local function construct_attempt(self, t, method)
    if not t.room then return true, '' end
    local now = self:_tick_now()
    if t.retry_at and now < t.retry_at then return false, t.last_status end
    local placed, reason = method(self, t.room)
    if placed then return true, '' end
    t.retry_at = now + 1200
    return false, reason or 'construction not ready'
end

-- Execute ONE generic task. Returns (del, reason); del=true removes the
-- task from the queue. check_rooms is NEVER deleted: it recurs on every
-- queue restart, exactly like the C++ switch (checkrooms re-designates
-- cancelled digs and advances room status each pass).
function Plan:_run_generic_task(t)
    local del = false
    local reason = ''

    if t.type == TASK_TYPE.want_dig then
        -- r3.7: the OLD handler called digroom() whenever is_dug() was
        -- true — but checkroom may have already advanced the room to
        -- 'dug' + construct_room, and digroom RESET it to 'dig',
        -- re-running construct_room forever (the duplicate "room DUG"
        -- lines in the r3.6 log). Only start digging rooms still in
        -- 'plan'; anything else is stale.
        if not t.room or t.room.status ~= 'plan' then
            del = true
            reason = 'room already past planning'
        else
            local wantdig_max = self:_wantdig_max()
            local any_immediate = false
            for _, tt in ipairs(self.tasks_generic) do
                if tt.type == TASK_TYPE.dig_room_immediate and not tt.blocked then
                    any_immediate = true
                    break
                end
            end
            if any_immediate then
                reason = 'waiting for more important room to be dug'
            elseif t.room:is_dug() then
                self:digroom(t.room)
                del = true
            else
                local q = t.room.queue or 0
                local nrd = self.nrdig[q] or 0
                if nrd < wantdig_max then
                    self:digroom(t.room)
                    del = true
                else
                    reason = 'dig queue ' .. q .. ' full (' .. nrd .. '/' .. wantdig_max .. ')'
                end
            end
        end
    elseif t.type == TASK_TYPE.dig_room or t.type == TASK_TYPE.dig_room_immediate then
        if t.room then
            -- Dig accesspath corridors first (accesspath holds ROOM
            -- REFERENCES since r3.7 — the blueprint engine resolves the
            -- parent chain; the old raw-index lookup never found them)
            -- r3.12: parents in give-up backoff are skipped (an
            -- unreachable parent must not flap plan->dig every pass)
            if t.room.accesspath and #t.room.accesspath > 0 then
                local now = self:_tick_now()
                for _, ap_room in ipairs(t.room.accesspath) do
                    if ap_room and ap_room.status == 'plan'
                        and not (ap_room._dig_gave_up
                            and (now - ap_room._dig_gave_up) < DIG_GIVEUP_BACKOFF) then
                        self:digroom(ap_room)
                    end
                end
            end

            -- C++ order: check is_dug FIRST, then (re-)designate. The
            -- old port designated first, so a freshly-designated room
            -- always looked "not dug" on the same pass.
            local dug, why = t.room:is_dug()
            if dug then
                t.room.status = 'dug'
                t.room._dig_stall = nil
                t.room._dig_last_remaining = nil
                self:_log('room DUG: ' .. describe_room(t.room))
                self:construct_room(t.room)
                del = true
            else
                local designated, cleared = t.room:dig()
                if designated > 0 then
                    task_log_once(self, t, 'designated ' .. designated
                        .. ' tiles for digging' .. (cleared > 0
                            and (' (cleared ' .. cleared .. ' stale designations)')
                            or ''))
                end
                local remaining = t.room:dig_remaining()
                -- r3.12: stall detection. A room whose designations sit
                -- UNREACHABLE (entrance stairs not dug yet, aquifer,
                -- blocked path) keeps its dig task forever, eating a
                -- wantdig slot AND freezing the priority engine (the
                -- check_idle guard refuses to run while a queue-0 dig is
                -- active). If zero tiles were mined over several passes,
                -- give the room back to the plan pool: clear its
                -- designations, reset to 'plan', retry after a cooldown.
                if remaining < (t.room._dig_last_remaining or remaining + 1) then
                    t.room._dig_stall = 0
                    t.room._dig_last_remaining = remaining
                else
                    t.room._dig_stall = (t.room._dig_stall or 0) + 1
                    t.room._dig_last_remaining = remaining
                end
                if (t.room._dig_stall or 0) >= 6 then
                    local cleared_n = t.room:clear_dig_designations()
                    t.room.status = 'plan'
                    t.room.queue_dig = false
                    t.room._dig_gave_up = self:_tick_now()
                    t.room._dig_stall = nil
                    t.room._dig_last_remaining = nil
                    del = true
                    task_log_once(self, t, 'gave up digging (' .. remaining
                        .. ' tiles stuck, ' .. cleared_n
                        .. ' designations cleared) — unreachable? room '
                        .. 'returned to the plan pool (retry after cooldown)')
                else
                    reason = why or ('still ' .. remaining .. ' tiles of rock')
                    -- If nothing is designated and nothing remains but is_dug
                    -- said false, something is off: log it loudly ONCE.
                    if designated == 0 and remaining == 0 then
                        task_log_once(self, t, 'no diggable tiles and no walls left — '
                            .. 'waiting for miners (reason: ' .. tostring(why) .. ')')
                    end
                end
            end
        else
            del = true
        end
    elseif t.type == TASK_TYPE.construct_workshop then
        del, reason = construct_attempt(self, t, self.try_construct_workshop)
    elseif t.type == TASK_TYPE.construct_furnace then
        del, reason = construct_attempt(self, t, self.try_construct_furnace)
    elseif t.type == TASK_TYPE.construct_stockpile then
        del, reason = construct_attempt(self, t, self.try_construct_stockpile)
    elseif t.type == TASK_TYPE.monitor_farm_irrigation then
        return self:monitor_farm_irrigation(t.room,t)
    elseif t.type == TASK_TYPE.setup_farmplot then
        local b = t.room and self:_find_building(t.room.bld_id)
        if not b then return true, 'plot removed' end
        if b:getBuildStage() < b:getMaxBuildStage() then return false, 'waiting for tilling' end
        self.ai.stocks:farm_setup()
        return true, ''
    elseif t.type == TASK_TYPE.construct_farmplot then
        del, reason = construct_attempt(self, t, self.try_construct_farmplot)
    elseif t.type == TASK_TYPE.construct_activityzone then
        del, reason = construct_attempt(self, t, self.try_construct_activityzone)
    elseif t.type == TASK_TYPE.construct_tradedepot then
        del, reason = construct_attempt(self, t, self.try_construct_tradedepot)
    elseif t.type == TASK_TYPE.construct_windmill then
        del, reason = construct_attempt(self, t, self.try_construct_windmill)
    elseif t.type == TASK_TYPE.check_rooms then
        self:checkrooms()
    elseif t.type == TASK_TYPE.check_construct then
        if t.room and t.room.bld_id >= 0 then
            if not df.building.find(t.room.bld_id) then
                t.room.bld_id = -1
                self:construct_room(t.room)
            end
        end
        del = true
    elseif t.type == TASK_TYPE.check_furnish then
        if t.room then
            local any_furnish = false
            local done_count = 0
            for _, f in ipairs(t.room.layout) do
                if f.ignore or f.gave_up or f.type == 'none' then
                    done_count = done_count + 1
                elseif f.bld_id < 0 then
                    -- not placed yet
                    self:add_task(TASK_TYPE.furnish, t.room, f)
                    any_furnish = true
                elseif not f._checked then
                    -- placed but the completion phase (furnish_check:
                    -- door flags, coffin burial, makeroom zones) has not
                    -- run yet — queue it through the same task type
                    self:add_task(TASK_TYPE.furnish, t.room, f)
                    any_furnish = true
                else
                    done_count = done_count + 1
                end
            end
            if any_furnish then
                self:_log('furnishing ' .. describe_room(t.room) .. ' ('
                    .. #t.room.layout .. ' furniture)')
            end
            if not any_furnish and t.room.status == 'finished'
                and done_count >= #t.room.layout then
                t.room.furnished = true
            end
        end
        del = true
    elseif t.type == TASK_TYPE.check_idle then
        -- PERSISTENT task (C++ never deletes it): drives the priority
        -- rule engine every pass. The r3.6 code deleted it on the first
        -- run, so the staged build order never executed.
        if priorities_module then
            priorities_module.checkidle(self)
        end
    elseif t.type == TASK_TYPE.rescue_caged then
        return self:rescue_caged(t)
    elseif t.type == TASK_TYPE.dig_cistern then
        return self:dig_cistern(t.room)
    elseif t.type == TASK_TYPE.monitor_cistern then
        return self:monitor_cistern()
    elseif t.type == TASK_TYPE.monitor_room_value then
        return self:monitor_room_value(t.room)
    elseif t.type == TASK_TYPE.furnish then
        if t.room and t.furniture then
            del = self:try_furnish(t.room, t.furniture)
            if not del then
                reason = 'furniture not placeable yet'
            end
        else
            del = true
        end
    else
        return self:quarantine(t, 'no generic handler')
    end
    return del, reason
end

function Plan:quarantine(t, reason)
    self.unsupported_tasks[#self.unsupported_tasks+1] = t
    self:_log_task(t, reason .. ' (saved separately)')
    return true, reason
end

function Plan:_run_furniture_task(t)
    if t.type ~= TASK_TYPE.furnish then return self:quarantine(t, 'no furniture handler') end
    if not t.room or not t.furniture then return self:quarantine(t, 'missing furniture reference') end
    local done = self:try_furnish(t.room, t.furniture)
    return done, t.furniture._wait_reason or ''
end

-- Walk a task queue. `which` is 'generic' or 'furniture'. Processes at
-- most `budget` tasks per call; a drained queue restarts from the top
-- no more often than every 1000 ticks (the C++ Plan::update cadence).
function Plan:_process_queue(which, budget)
    local tasks = which == 'generic' and self.tasks_generic or self.tasks_furniture
    local idxfield = 'bg_idx_' .. which
    local waitfield = 'queue_wait_' .. which
    if self[idxfield] == nil or self[idxfield] < 1 then self[idxfield] = 1 end

    local n = 0
    local deadline = os.clock() + 0.008
    while n < budget do
        -- Always execute one task to guarantee progress. A single task
        -- cannot be preempted, but no further work starts past the deadline.
        if n > 0 and os.clock() >= deadline then return end
        if self[idxfield] > #tasks then
            -- drained: wait out the restart cadence, then begin a new pass
            local now = self:_tick_now()
            if self[waitfield] == nil then
                self[waitfield] = now + 1000
            end
            if now < self[waitfield] then
                return
            end
            self[waitfield] = nil
            self[idxfield] = 1
        end

        local t = tasks[self[idxfield]]
        if not t then
            self[idxfield] = self[idxfield] + 1
        else
            local runner = which == 'generic'
                and function(tt) return self:_run_generic_task(tt) end
                or function(tt) return self:_run_furniture_task(tt) end
            -- one throwing task must not kill the queue
            local ok, del, reason
            if t.retry_at and self:_tick_now() < t.retry_at then
                ok, del, reason = true, false, t.last_status
            else
                t.retry_at = nil
                ok, del, reason = pcall(runner, t)
            end
            if not ok then
                dfhack.printerr('[df-ai] task "' .. tostring(t.type) .. '" failed: ' .. tostring(del))
                del, reason = false, tostring(del)
                t.retry_at = self:_tick_now() + 1200
            end
            t.last_status = reason or ''
            if not del then
                if not ok then t.blocked = 'error'
                elseif tostring(t.type):match('^construct_') then
                    t.blocked = reason and reason ~= 'construction not ready' and 'materials' or 'access'
                elseif t.type == TASK_TYPE.furnish then
                    t.blocked = reason == 'waiting for excavation' and 'access'
                        or reason and reason:find('waiting for construction') and 'labor' or 'materials'
                elseif t.room and (t.room._dig_stall or 0) >= 2 then
                    t.blocked = 'access'
                else t.blocked = nil end
            end
            if del then
                -- next task slides into this index; do NOT advance
                table.remove(tasks, self[idxfield])
            else
                self[idxfield] = self[idxfield] + 1
            end
            n = n + 1
        end
    end
end

function Plan:process_tasks_generic(budget)
    self:_process_queue('generic', budget or 2)
end

function Plan:process_tasks_furniture(budget)
    self:_process_queue('furniture', budget or 1)
end

-- ============================================================
-- Plan setup / room placement
-- ============================================================

function Plan:initial_phase()
    local all_done = true
    local queued_rooms, queued_corridors = 0, 0
    for _, r in ipairs(self.rooms) do
        if r.status == 'plan' then
            if r.type ~= 'corridor' then
                self:wantdig(r)
                queued_rooms = queued_rooms + 1
                all_done = false
            end
        end
    end
    if all_done then
        -- Now dig corridors
        for _, r in ipairs(self.corridors) do
            if r.status == 'plan' then
                self:wantdig(r)
                queued_corridors = queued_corridors + 1
                all_done = false
            end
        end
    end
    if queued_rooms > 0 or queued_corridors > 0 then
        self:_log('initial phase: queued ' .. queued_rooms .. ' rooms and '
            .. queued_corridors .. ' corridors for digging')
    end
    if all_done then
        if not self.past_initial_phase then
            self:_log('initial phase complete — all rooms dug')
        end
        self.past_initial_phase = true
    end
end

-- (r3.7) digroom/wantdig/furnish_room live next to the placement
-- code at the top of this file — the old local copy here silently
-- OVERRODE them (Lua: last definition wins), which is why accesspath
-- recursion never ran.

-- ============================================================
-- Room checking
-- ============================================================

function Plan:checkrooms()
    -- r3.7: the priority rule engine (check_idle task) drives WHICH
    -- rooms get dug and in what order. initial_phase() is only a
    -- fallback when no rules loaded (broken plan JSON).
    if not self.past_initial_phase and #self.priority_rules == 0 then
        self:initial_phase()
    end

    -- Once a mine has cooled down, retry even when its original priority
    -- rule has already fired or the citizen already has a reservation.
    for _,r in ipairs(self.rooms) do
        if r.status == 'plan' and r._dig_gave_up and not r.queue_dig
            and self:_tick_now()-r._dig_gave_up >= DIG_GIVEUP_BACKOFF then
            if self:wantdig(r,r.queue) then break end
        end
    end

    -- Recompute nrdig
    self.nrdig = {}
    for _, t in ipairs(self.tasks_generic) do
        if t.type == TASK_TYPE.dig_room or t.type == TASK_TYPE.dig_room_immediate then
            if t.room and not t.blocked then
                local q = t.room.queue or 0
                local size = t.room:size()
                if t.room.type ~= 'corridor' or size.z > 1 then
                    self.nrdig[q] = (self.nrdig[q] or 0) + 1
                end
                if t.room.type ~= 'corridor' and size.x * size.y >= 10 then
                    self.nrdig[q] = (self.nrdig[q] or 0) + 1
                end
            end
        end
    end

    local ncheck = 0
    for i = 1, #self.rooms * 4 do
        if ncheck >= 8 then break end
        if self.checkroom_idx > #self.rooms then
            self.checkroom_idx = 0
        end
        local r = self.rooms[self.checkroom_idx + 1]
        if not r then
            self.checkroom_idx = self.checkroom_idx + 1
        else
            -- build_when_accessible rooms (extra doors, releasecages)
            -- wait until their whole accesspath chain is dug (C++)
            if r.status == 'plan' and r.build_when_accessible then
                local all_ready = true
                for _, ap in ipairs(r.accesspath or {}) do
                    if ap.status == 'plan' or ap.status == 'dig' then
                        all_ready = false
                        break
                    end
                end
                if all_ready then
                    self:wantdig(r, 2)
                end
            end
            if r.status ~= 'plan' then
                self:checkroom(r)
                ncheck = ncheck + 1
            end
            self.checkroom_idx = self.checkroom_idx + 1
        end
    end
end

local primary_task = {
    workshop = TASK_TYPE.construct_workshop, furnace = TASK_TYPE.construct_furnace,
    farmplot = TASK_TYPE.construct_farmplot, stockpile = TASK_TYPE.construct_stockpile,
    tradedepot = TASK_TYPE.construct_tradedepot, windmill = TASK_TYPE.construct_windmill,
}

function Plan:checkroom(r)
    -- Recover cancelled placements and older saves with false completion flags.
    local task = primary_task[r.type]
    if task and (r.status == 'dug' or r.status == 'finished') then
        if not r:constructions_done() then
            r.status = 'dug'
            if not r.bld_id or r.bld_id < 0 then self:add_task(task, r) end
            return
        end
    end
    -- Redig any cancelled designations
    if r.status == 'dig' or r.status == 'designated' then
        r:dig()
    end

    if r.status == 'designated' then
        if r:is_dug() then
            r.status = 'dug'
            self:_log('room DUG: ' .. describe_room(r))
            self:construct_room(r)
        end
    elseif r.status == 'dig' then
        if r:is_dug() then
            r.status = 'dug'
            self:_log('room DUG: ' .. describe_room(r))
            self:construct_room(r)
        end
    elseif r.status == 'dug' then
        if r:constructions_done() then
            r.status = 'finished'
            self:_log('room FINISHED: ' .. describe_room(r))
        end
    end

    -- Tantrum recovery: a furniture building vanished (deconstructed,
    -- destroyed, or — the r3.6 bug — auto-removed by DF because it was
    -- created without item filters and could never be built). Re-place
    -- it, but only while the tile is actually free, and only a bounded
    -- number of times (give-up flag) so a bad spot can never loop.
    for _, f in ipairs(r.layout) do
        if f.bld_id >= 0 and not f.gave_up then
            local fb = self:_find_building(f.bld_id)
            if not fb then
                f.bld_id, f._checked = -1, nil
                f._vanish = (f._vanish or 0) + 1
                if f._vanish > 3 then
                    f.gave_up = true
                    self:_log('gave up re-placing ' .. tostring(f.type)
                        .. ' at ' .. f.pos.x .. ',' .. f.pos.y .. ',' .. f.pos.z
                        .. ' (building kept vanishing — no buildable item?)')
                else
                    self:add_task(TASK_TYPE.furnish, r, f)
                end
            end
        end
    end

    -- Room value monitoring (C++ Plan::checkroom): queue the persistent
    -- monitor task when the room is short of its required value.
    if r.required_value > 0 then
        local val = r:compute_value()
        if val ~= nil and val < r.required_value then
            self:add_task(TASK_TYPE.monitor_room_value, r)
        end
    end

    -- Furnish check: queue furnishing for dug rooms
    if r.status == 'dug' or r.status == 'finished' then
        if not r.furnished and #r.layout > 0 then
            self:furnish_room(r)
            r.furnished = true
        end
    end
end

function Plan:smooth_room(r, engrave)
    if not r then return false end
    -- C++ Plan::smooth_room / Plan::smooth parity. Smooth the room
    -- interior, its shell, and furniture neighborhoods, but only wall/
    -- floor tiles in stone/mineral that are not already designated.
    -- Returns true only when every candidate is already smoothed (or
    -- engraved, for the engrave pass), so monitor_room_value can
    -- escalate from smoothing to engraving in separate passes.
    local SM_STONE = df.tiletype_material.STONE
    local SM_MINERAL = df.tiletype_material.MINERAL
    local wanted = engrave and 2 or 1
    local candidates, seen = {}, {}
    local function add_candidate(x, y, z)
        local key = x .. ',' .. y .. ',' .. z
        if not seen[key] then
            seen[key] = true
            candidates[#candidates + 1] = { x = x, y = y, z = z }
        end
    end
    for _, f in ipairs(r.layout or {}) do
        if f.type ~= 'door' and f.pos then
            for dx = -1, 1 do
                for dy = -1, 1 do
                    add_candidate(f.pos.x + dx, f.pos.y + dy, f.pos.z)
                end
            end
        end
    end
    for z = r.min.z, r.max.z do
        for x = r.min.x - 1, r.max.x + 1 do
            for y = r.min.y - 1, r.max.y + 1 do
                add_candidate(x, y, z)
            end
        end
    end
    local detail_jobs = {}
    pcall(function()
        -- linked list (job_list_link): compat.each_job, not ipairs
        if compat and compat.each_job then
            compat.each_job(df.global.world, function(job)
                local jt = job.job_type
                if jt == df.job_type.DetailWall or jt == df.job_type.DetailFloor then
                    detail_jobs[job.pos.x .. ',' .. job.pos.y .. ',' .. job.pos.z] = true
                end
            end)
        end
    end)
    local engraved = {}
    if engrave then
        for _,e in ipairs(df.global.world.event.engravings) do
            local p = e.pos
            engraved[p.x..','..p.y..','..p.z] = true
        end
    end
    local all_smooth = true
    for _, c in ipairs(candidates) do
        local ok_b, block = pcall(dfhack.maps.getTileBlock, c.x, c.y, c.z)
        if ok_b and block then
            local lx, ly = c.x % 16, c.y % 16
            local tt = block.tiletype[lx][ly]
            local des = block.designation[lx][ly]
            if tt ~= nil and des ~= nil then
                local ok_m, mat = pcall(function() return df.tiletype.attrs[tt].material end)
                local ok_s, shape = pcall(function() return df.tiletype.attrs[tt].shape end)
                local basic = compat and compat.tile_basic_shape
                    and compat.tile_basic_shape(c.x, c.y, c.z) or nil
                local is_wall_floor = basic == 'Wall' or basic == 'Floor'
                if not is_wall_floor and ok_s then
                    is_wall_floor = shape == df.tiletype_shape.WALL
                        or shape == df.tiletype_shape.FLOOR
                end
                if ok_m and (mat == SM_STONE or mat == SM_MINERAL) and is_wall_floor then
                    local k = c.x..','..c.y..','..c.z
                    local smooth = df.tiletype.attrs[tt].special == df.tiletype_special.SMOOTH
                    if not des.hidden and not engraved[k] and (smooth == engrave) then
                        all_smooth = false
                        if des.dig == df.tile_dig_designation.No and not detail_jobs[k] and des.smooth == 0 then
                            des.smooth = wanted
                            block.flags.designated = true
                        end
                    end
                end
            end
        end
    end
    return all_smooth
end

-- Reserve one interior corner, away from entrances and other layouts.
-- A statue is impassable, so do not narrow a hall or a small bedroom.
function Plan:statue_site(r)
    if not rooms_module or r.type == 'corridor' or r.type == 'workshop'
        or r.max.x-r.min.x<2 or r.max.y-r.min.y<2 then return end
    local function free(p)
        local des,occ = dfhack.maps.getTileFlags(p)
        if not des or des.hidden or des.flow_size > 0 or occ.building ~= 0
            or df.tiletype.attrs[dfhack.maps.getTileType(p)].shape ~= df.tiletype_shape.FLOOR then return false end
        for _,room in ipairs(self.rooms) do
            if room ~= r and room:include(p) then return false end
            for _,f in ipairs(room.layout) do
                local d = math.abs(f.pos.x-p.x)+math.abs(f.pos.y-p.y)
                if f.pos.z == p.z and (d == 0 or (d == 1 and f.type == 'door')) then return false end
            end
        end
        return true
    end
    for _,x in ipairs{r.min.x,r.max.x} do for _,y in ipairs{r.min.y,r.max.y} do
        local pos = {x=x,y=y,z=r.min.z}
        if free(pos) then return rooms_module.furniture.new('statue',pos) end
    end end
end

-- C++ Plan::monitor_room_value. Returns (delete_task, reason).
function Plan:monitor_room_value(r)
    if not r or (r.required_value or 0) <= 0 then return true, '' end
    local value = r:compute_value()
    if value == nil or value < 0 then
        local reason = 'cannot compute room value'
        for _, f in ipairs(r.layout or {}) do
            if f.makeroom then
                reason = reason .. ' (waiting for furniture to be built)'
                break
            end
        end
        return false, reason
    end
    if value >= r.required_value then return true, '' end
    local reason = 'room value is ' .. (r.required_value - value) .. ' too low'
    if not self:smooth_room(r, false) then
        reason = reason .. ' (smoothing)'
    elseif not self:smooth_room(r, true) then
        reason = reason .. ' (engraving)'
    else
        for _, f in ipairs(r.layout or {}) do
            if f.type == 'statue' and not f._checked and not f.gave_up then
                f.ignore = false
                self:add_task(TASK_TYPE.furnish, r, f)
                return false, reason .. ' (installing statue)'
            end
        end
        local statue = self:statue_site(r)
        if statue then
            table.insert(r.layout,statue)
            self:add_task(TASK_TYPE.furnish,r,statue)
            return false,reason .. ' (reserving statue)'
        end
        reason = reason .. ' (no free statue site)'
    end
    return false, reason
end

-- ============================================================
-- Construction
-- ============================================================

function Plan:construct_room(r)
    self:_log('constructing ' .. describe_room(r))
    if r.type == 'workshop' then
        self:add_task(TASK_TYPE.construct_workshop, r)
    elseif r.type == 'furnace' then
        self:add_task(TASK_TYPE.construct_furnace, r)
    elseif r.type == 'stockpile' then
        self:add_task(TASK_TYPE.construct_stockpile, r)
    elseif r.type == 'farmplot' then
        self:add_task(TASK_TYPE.construct_farmplot, r)
    elseif r.type == 'tradedepot' then
        self:add_task(TASK_TYPE.construct_tradedepot, r)
    elseif r.type == 'windmill' then
        self:add_task(TASK_TYPE.construct_windmill, r)
    elseif r.type == 'cistern' then
        if r.cistern_type == 'well' then self:add_task(TASK_TYPE.dig_cistern,r) end
        if r.workshop_room then self:wantdig(r.workshop_room) end
        self:add_task(TASK_TYPE.monitor_cistern)
    elseif r.type == 'corridor' then
        -- corridors have no building; furnishing was queued by digroom
    else
        self:add_task(TASK_TYPE.check_furnish, r)
    end
    -- Verify construction after placement
    self:add_task(TASK_TYPE.check_construct, r)
    -- Queue furnishing (dedup happens in add_task; placed items are
    -- skipped by furnish_room — the r3.6 code re-queued EVERY item on
    -- every construct_room call: 120 cage traps for 60 template slots)
    self:furnish_room(r)
end

local BUILDING_TYPES = {
    workshop = {
        type_name = 'workshop',
        types = {
            Butchers = df.workshop_type.Butchers,
            Quern = df.workshop_type.Quern,
            Farmers = df.workshop_type.Farmers,
            Kitchen = df.workshop_type.Kitchen,
            Still = df.workshop_type.Still,
            Loom = df.workshop_type.Loom,
            Clothiers = df.workshop_type.Clothiers,
            Leatherworks = df.workshop_type.Leatherworks,
            Craftsdwarf = df.workshop_type.Craftsdwarfs,
            Masons = df.workshop_type.Masons,
            Carpenters = df.workshop_type.Carpenters,
            Bowyers = df.workshop_type.Bowyers,
            Jewelers = df.workshop_type.Jewelers,
            Tanners = df.workshop_type.Tanners,
            Dyers = df.workshop_type.Dyers,
            Mechanics = df.workshop_type.Mechanics,
            Siege = df.workshop_type.Siege,
            Ashery = df.workshop_type.Ashery,
            Millstone = df.workshop_type.Millstone,
            MagmaForge = df.workshop_type.MagmaForge,
        },
    },
    furnace = {
        type_name = 'furnace',
        types = {
            Smelter = df.furnace_type.Smelter,
            WoodFurnace = df.furnace_type.WoodFurnace,
            Kiln = df.furnace_type.Kiln,
            MagmaSmelter = df.furnace_type.MagmaSmelter,
            MagmaKiln = df.furnace_type.MagmaKiln,
            GlassFurnace = df.furnace_type.GlassFurnace,
            MagmaGlassFurnace = df.furnace_type.MagmaGlassFurnace,
        },
    },
}

local WORKSHOP_TYPES_BY_SIZE = {
    ['generic01_workshop_1x1'] = {
        df.workshop_type.Butchers,
        df.workshop_type.Quern,
        df.workshop_type.Tanners,
        df.workshop_type.Bowyers,
    },
    ['generic01_workshop_3x3'] = {
        df.workshop_type.Farmers,
        df.workshop_type.Kitchen,
        df.workshop_type.Still,
        df.workshop_type.Loom,
        df.workshop_type.Clothiers,
        df.workshop_type.Leatherworks,
        df.workshop_type.Craftsdwarfs,
        df.workshop_type.Masons,
        df.workshop_type.Carpenters,
        df.workshop_type.Jewelers,
        df.workshop_type.Dyers,
        df.workshop_type.Mechanics,
    },
    ['generic01_workshop_5x5'] = {
        df.workshop_type.Siege,
    },
    -- Screw press is a raw-defined CUSTOM workshop in v50+
    -- (built via workshop_type.Custom + raws index, handled in
    -- try_construct_workshop). No static enum entry exists.
}

local FURNACE_TYPES_LIST = {
    df.furnace_type.Smelter,
    df.furnace_type.WoodFurnace,
    df.furnace_type.Kiln,
    df.furnace_type.GlassFurnace,
    df.furnace_type.MagmaSmelter,
    df.furnace_type.MagmaKiln,
    df.furnace_type.MagmaGlassFurnace,
}

function Plan:find_building_at(pos, building_type_name)
    for _, bld in ipairs(df.global.world.buildings.all) do
        if bld.z == pos.z and bld.centerx == pos.x and bld.centery == pos.y then
            return bld.id, bld
        end
    end
    return -1, nil
end

-- ============================================================
-- Building construction (53.16: dfhack.buildings.constructBuilding)
-- ============================================================

-- Generic building constructor. `r` is a room object providing min/max
-- extents; falls back to canonical building size when they are equal.
-- `items` is an optional list of df.item (constructWithItems — the
-- C++ material-selection path: workshops get blocks→boulder→wood,
-- furnaces fire-safe boulders, forges anvil+fire-safe boulder).
local function construct_at(r, btype, subtype, custom, fields, width, height, abstract, items)
    local pos = { x = r.min.x, y = r.min.y, z = r.min.z }
    local w = width or ((r.max.x - r.min.x) + 1)
    local h = height or ((r.max.y - r.min.y) + 1)
    local spec = {
        type = btype,
        subtype = subtype or -1,
        custom = custom or -1,
        pos = pos,
        width = w,
        height = h,
        fields = fields,
        abstract = abstract or nil,
    }
    if items and #items > 0 then
        spec.items = items
    end
    local ok, bld, err = pcall(dfhack.buildings.constructBuilding, spec)
    if not ok or not bld then
        dfhack.println('[df-ai] construct failed at ('
            .. pos.x .. ',' .. pos.y .. ',' .. pos.z .. '): ' .. tostring(err or bld))
        return nil
    end
    return bld
end

-- ============================================================
-- Construction material selection (C++ plan_construct.cpp find_item)
-- ============================================================
-- Blocks first (efficient), then NON-ECONOMIC boulders (never burn
-- flux/ore), then wood. Furnaces additionally need FIRE-SAFE material
-- (isTemperatureSafe(1)); the forge needs a fire-safe ANVIL too.

-- items.other category ids (built lazily — the pure-Lua test mocks
-- have no items_other_id enum)
local ITEMS_OTHER
local function other_id(name)
    if not ITEMS_OTHER then
        ITEMS_OTHER = {}
    end
    local v = ITEMS_OTHER[name]
    if v == nil then
        local ok, id = pcall(function() return df.items_other_id[name] end)
        v = (ok and id) or false
        ITEMS_OTHER[name] = v
    end
    return v or nil
end

-- is this item usable as a building material right now? (mirrors the
-- C++ Stocks::is_item_free: not in a job, not forbidden, on the map)
local function item_free_for_build(item)
    -- DFHack 53.16 exposes location and reservation through item flags.
    local f = item.flags
    if f.in_job or f.forbid or f.dump or f.removed or f.garbage_collect
        or f.in_building or f.in_inventory or f.owned or f.artifact or f.trader
        or f.on_fire or f.construction or f.encased then return false end
    if f.on_ground then return true end
    -- Finished goods can stay in the producing workshop until hauled.
    local b = dfhack.items.getHolderBuilding(item)
    if b and df.building_workshopst:is_instance(b) then
        for _,slot in ipairs(b.contained_items) do
            if slot.item == item then return slot.use_mode == df.building_item_role_type.TEMP end
        end
    end
    return false
end

-- one fire-safe check per item (vmethod: 1 = fire, 2 = magma)
local function item_temperature_safe(item)
    local ok, res = pcall(function() return item:isTemperatureSafe(1) end)
    return ok and res or false
end

-- economic-stone gate: boulders of economic stone (flux/ore) are never
-- spent on walls (C++ checks ui->economic_stone[mat_index])
local function boulder_is_economic(item)
    local ok, res = pcall(function()
        if item.mat_type ~= 0 then return false end
        local eco = df.global.plotinfo.economic_stone
        if not eco then return false end
        return eco[item.mat_index] == true
    end)
    return ok and res or false
end

-- find up to `n` free items of an items.other category with the C++
-- gates: fire_safe → isTemperatureSafe(1); non_economic → skip
-- economic boulders. Returns a list of df.item.
local function find_build_materials(category, n, fire_safe, non_economic)
    local out = {}
    local others = df.global.world.items.other
    local cid = category and other_id(category)
    local vec = cid and others and others[cid]
    if not vec then return out end
    for _, item in ipairs(vec) do
        if #out >= n then break end
        if item_free_for_build(item)
            and (not fire_safe or item_temperature_safe(item))
            and (not non_economic or not boulder_is_economic(item)) then
            table.insert(out, item)
        end
    end
    return out
end

-- count of free items in a category (for logging / skip decisions)
local function count_free_materials(category, fire_safe, non_economic)
    local n = 0
    local others = df.global.world.items.other
    local cid = category and other_id(category)
    local vec = cid and others and others[cid]
    if not vec then return 0 end
    for _, item in ipairs(vec) do
        if item_free_for_build(item)
            and (not fire_safe or item_temperature_safe(item))
            and (not non_economic or not boulder_is_economic(item)) then
            n = n + 1
        end
    end
    return n
end

-- Find a custom workshop def (e.g. SCREW_PRESS) in the raws; returns index or -1
local function custom_workshop_index(code)
    local raws = df.global.world.raws
    if not raws or not raws.buildings then return -1 end
    -- raws.buildings.all is a DFHack vector: ipairs is 0-based, so i IS
    -- the raw index (the old i-1 returned the wrong custom workshop)
    for i, def in ipairs(raws.buildings.all) do
        if def.code == code then
            return i
        end
    end
    return -1
end

-- Workshop room type -> (building_type, subtype, custom)
local WORKSHOP_BUILD = {
    [df.workshop_type.Carpenters]    = { df.building_type.Workshop, df.workshop_type.Carpenters, -1 },
    [df.workshop_type.Farmers]       = { df.building_type.Workshop, df.workshop_type.Farmers, -1 },
    [df.workshop_type.Masons]        = { df.building_type.Workshop, df.workshop_type.Masons, -1 },
    [df.workshop_type.Craftsdwarfs]  = { df.building_type.Workshop, df.workshop_type.Craftsdwarfs, -1 },
    [df.workshop_type.Jewelers]      = { df.building_type.Workshop, df.workshop_type.Jewelers, -1 },
    [df.workshop_type.MetalsmithsForge] = { df.building_type.Workshop, df.workshop_type.MetalsmithsForge, -1 },
    [df.workshop_type.MagmaForge]    = { df.building_type.Workshop, df.workshop_type.MagmaForge, -1 },
    [df.workshop_type.Bowyers]       = { df.building_type.Workshop, df.workshop_type.Bowyers, -1 },
    [df.workshop_type.Mechanics]     = { df.building_type.Workshop, df.workshop_type.Mechanics, -1 },
    [df.workshop_type.Siege]         = { df.building_type.Workshop, df.workshop_type.Siege, -1, 5, 5 },
    [df.workshop_type.Butchers]      = { df.building_type.Workshop, df.workshop_type.Butchers, -1 },
    [df.workshop_type.Leatherworks]  = { df.building_type.Workshop, df.workshop_type.Leatherworks, -1 },
    [df.workshop_type.Tanners]       = { df.building_type.Workshop, df.workshop_type.Tanners, -1 },
    [df.workshop_type.Clothiers]     = { df.building_type.Workshop, df.workshop_type.Clothiers, -1 },
    [df.workshop_type.Fishery]       = { df.building_type.Workshop, df.workshop_type.Fishery, -1 },
    [df.workshop_type.Still]         = { df.building_type.Workshop, df.workshop_type.Still, -1 },
    [df.workshop_type.Loom]          = { df.building_type.Workshop, df.workshop_type.Loom, -1 },
    [df.workshop_type.Quern]         = { df.building_type.Workshop, df.workshop_type.Quern, -1, 1, 1 },
    [df.workshop_type.Kennels]       = { df.building_type.Workshop, df.workshop_type.Kennels, -1, 5, 5 },
    [df.workshop_type.Kitchen]       = { df.building_type.Workshop, df.workshop_type.Kitchen, -1 },
    [df.workshop_type.Ashery]        = { df.building_type.Workshop, df.workshop_type.Ashery, -1 },
    [df.workshop_type.Dyers]         = { df.building_type.Workshop, df.workshop_type.Dyers, -1 },
    [df.workshop_type.Millstone]     = { df.building_type.Workshop, df.workshop_type.Millstone, -1 },
    [df.workshop_type.Tool]          = { df.building_type.Workshop, df.workshop_type.Tool, -1 },
    [df.workshop_type.Custom]        = { df.building_type.Workshop, df.workshop_type.Custom, nil }, -- custom resolved by caller
}

-- C++ init_managed_workshop: cap the workshop's own job queue at 10 so
-- one shop cannot hoard every order (workshop_profile.max_general_orders)
local function init_managed_workshop(bld)
    if not bld then return end
    pcall(function() bld.profile.max_general_orders = 10 end)
end

-- C++ Plan::try_construct_workshop material matrix (plan_construct.cpp):
--   Dyers        barrel + bucket
--   Ashery       block + barrel + bucket
--   Forge        fire-safe anvil + fire-safe non-economic boulder
--   Quern        a quern tool
--   everything   blocks → non-economic boulder → wood
--   else
-- Returns the item list, or nil + a missing-parts description.
local WORKSHOP_MATERIAL_MISS = {
    rate_limit = {},
}
local function workshop_materials(wt)
    local WT = df.workshop_type
    local miss = function(what)
        local last = WORKSHOP_MATERIAL_MISS.rate_limit[what]
        local now = df.global.cur_year_tick or 0
        if not last or now - last > 6000 then
            WORKSHOP_MATERIAL_MISS.rate_limit[what] = now
            dfhack.println('[df-ai:plan] waiting for ' .. what)
        end
        return nil, what
    end

    if wt == WT.Dyers then
        local barrel = find_build_materials('BARREL', 1)
        local bucket = find_build_materials('BUCKET', 1)
        if #barrel == 1 and #bucket == 1 then
            return { barrel[1], bucket[1] }
        end
        local what = (#barrel == 0) and 'barrel' or 'bucket'
        return miss(what)
    elseif wt == WT.Ashery then
        local block = find_build_materials('BLOCKS', 1)
        local barrel = find_build_materials('BARREL', 1)
        local bucket = find_build_materials('BUCKET', 1)
        if #block == 1 and #barrel == 1 and #bucket == 1 then
            return { block[1], barrel[1], bucket[1] }
        end
        local what = (#block == 0) and 'blocks'
            or (#barrel == 0) and 'barrel' or 'bucket'
        return miss(what)
    elseif wt == WT.MetalsmithsForge then
        local anvil = find_build_materials('ANVIL', 1, true)
        local bould = find_build_materials('BOULDER', 1, true, true)
        if #anvil == 1 and #bould == 1 then
            return { anvil[1], bould[1] }
        end
        local what = (#anvil == 0) and 'anvil'
            or 'fire-safe boulder'
        return miss(what)
    elseif wt == WT.Quern then
        local quern = find_build_materials('QUERN', 1)
        if #quern == 1 then return { quern[1] } end
        return miss('quern')
    end

    -- generic: blocks → non-economic boulder → wood (C++ find_item chain)
    local blocks = find_build_materials('BLOCKS', 1)
    if #blocks == 1 then return blocks end
    local bould = find_build_materials('BOULDER', 1, false, true)
    if #bould == 1 then return bould end
    local wood = find_build_materials('WOOD', 1)
    if #wood == 1 then return wood end
    return miss('building material (blocks/boulder/wood)')
end

function Plan:try_construct_workshop(r)
    if not r then return false end
    local wt = r.workshop_type
    if not wt then return false end

    if r.bld_id and r.bld_id >= 0 and df.building.find(r.bld_id) then
        return true
    end

    local spec = WORKSHOP_BUILD[wt]
    if not spec then
        dfhack.println('[df-ai] unknown workshop type: ' .. tostring(wt))
        return false
    end
    local custom = spec[3]
    if custom == nil then
        -- Custom workshop: resolve raws index (e.g. SCREW_PRESS for screwpress rooms)
        local code = r.raw_type or r.custom_workshop_code or 'SCREW_PRESS'
        custom = custom_workshop_index(code)
        if custom < 0 then
            dfhack.println('[df-ai] custom workshop not in raws: ' .. code)
            return false
        end
    end

    -- r3.8: C++ material selection (never burns economic stone, fire-safe
    -- anvil for the forge, blocks before boulders before wood). Falls back
    -- to the auto-filters when the specific items are not available yet —
    -- the stocks Watch keeps ordering more in the background.
    local items, missing = workshop_materials(wt)
    if not items then
        return false, missing
    end

    local bld = construct_at(r, spec[1], spec[2], custom, nil, spec[4], spec[5], nil, items)
    if bld then
        r.bld_id = bld.id
        init_managed_workshop(bld)
        return true
    end
    return false
end

function Plan:try_construct_furnace(r)
    if not r then return false end
    local ft = r.furnace_type
    if not ft then return false end

    if r.bld_id and r.bld_id >= 0 and df.building.find(r.bld_id) then
        return true
    end

    -- C++: every standard furnace needs FIRE-SAFE NON-ECONOMIC boulders
    -- (smelter/forge line); wood furnaces are the cheapest fire-safe build.
    local FT = df.furnace_type
    local bould = find_build_materials('BOULDER', 1, true, true)
    if #bould == 0 then
        local last = WORKSHOP_MATERIAL_MISS.rate_limit['fire-safe boulder']
        local now = df.global.cur_year_tick or 0
        if not last or now - last > 6000 then
            WORKSHOP_MATERIAL_MISS.rate_limit['fire-safe boulder'] = now
            dfhack.println('[df-ai:plan] waiting for fire-safe boulder')
        end
        return false, 'fire-safe boulder'
    end

    local bld = construct_at(r, df.building_type.Furnace, ft, -1, nil, nil, nil, nil, bould)
    if bld then
        r.bld_id = bld.id
        init_managed_workshop(bld)
        return true
    end
    return false
end

function Plan:try_construct_stockpile(r)
    if not r then return false end

    if r.bld_id and r.bld_id >= 0 and df.building.find(r.bld_id) then
        return true
    end

    local width = (r.max.x - r.min.x) + 1
    local height = (r.max.y - r.min.y) + 1
    -- Stockpiles are ABSTRACT buildings (no construction materials):
    -- constructBuilding without `abstract` looks for item filters and
    -- fails with "one of items, filters or abstract is required"
    -- (live-verified in the object testing arena, r3.6).
    local bld = construct_at(r, df.building_type.Stockpile, -1, -1, nil, width, height, true)
    if bld then
        r.bld_id = bld.id
        self:configure_stockpile(bld, r.stockpile_type)
        self:_log('stockpile built at ' .. tostring(r.min.x) .. ','
            .. tostring(r.min.y) .. ',' .. tostring(r.min.z)
            .. ' (bld ' .. bld.id .. ')')
        return true
    end
    return false
end

function Plan:configure_stockpile(bld, stype)
    if not bld or not stype then return end
    -- r3.7: stockpile CONTENTS. The C++ drove the stockpile settings
    -- UI with synthetic keys; in 53.16 we write bld.settings directly:
    -- turn OFF every group, then turn ON exactly the wanted group.
    local GROUP = {
        animals = 'animals', food = 'food', furniture = 'furniture',
        corpses = 'corpses', refuse = 'refuse', stone = 'stone',
        wood = 'wood', cloth = 'cloth', gems = 'gems',
        leather = 'leather', ammo = 'ammo', coins = 'coins',
        bars_blocks = 'bars', weapons = 'weapons', armor = 'armor',
        sheets = 'sheets',
        -- finished goods are grouped under furniture in 53.16's
        -- stockpile_group_set; fresh raw hides are a refuse sub-group
        finished_goods = 'furniture',
        fresh_raw_hide = 'refuse',
    }
    local want = GROUP[stype]
    local ok = pcall(function()
        local flags = bld.settings.flags
        for name in pairs(flags) do
            if type(flags[name]) == 'boolean' then
                flags[name] = false
            end
        end
        if want then flags[want] = true end
    end)
    if not ok then
        -- older/newer field layout: keep the default (all allowed)
        pcall(function() bld.name = tostring(stype) end)
    else
        pcall(function() bld.name = tostring(stype) end)
    end
end

-- Mud is a per-tile deposit. A spatter elsewhere in the block does
-- not make this field fertile. Unknown tiles and wet exits stop filling.
local function farm_state(r)
    local m, dry, wet = df.tiletype_material, 0, 0
    local z = r.min.z
    for x=r.min.x-1,r.max.x+1 do
        for y=r.min.y-1,r.max.y+1 do
            local b = dfhack.maps.getTileBlock(x,y,z)
            if not b then return 'unknown terrain' end
            local i,j = x%16,y%16
            local des = b.designation[i][j]
            local attr = df.tiletype.attrs[b.tiletype[i][j]]
            local outside = x<r.min.x or x>r.max.x or y<r.min.y or y>r.max.y
            if not des or not attr or not des.flow_size then return 'unknown terrain' end
            if des.flow_size > 0 then
                if outside or des.flow_size > 1 or des.liquid_type then return 'unsafe water level' end
                wet = wet + 1
            end
            if not outside then
                local mat = attr.material
                if attr.shape ~= df.tiletype_shape.FLOOR then return 'waiting for level floor' end
                local fertile = mat == m.SOIL or mat == m.GRASS_LIGHT or mat == m.GRASS_DARK
                    or mat == m.GRASS_DEAD or mat == m.GRASS_DRY or mat == m.PLANT
                if not fertile then
                    for _, e in ipairs(b.block_events or {}) do
                        if e:getType() == df.block_square_event_type.material_spatter
                            and e.mat_type == df.builtin_mats.MUD and e.amount[i][j] > 0 then
                            fertile = true break
                        end
                    end
                end
                if not fertile then dry = dry + 1 end
            end
        end
    end
    if dry > 0 then return 'dry stone',wet end
    if wet > 0 then return 'waiting for evaporation' end
    return 'ready'
end

local function irrigation_zone(plan,pond)
    local zone = plan:_find_building(pond.bld_id)
    if zone and zone:getType() == df.building_type.Civzone and zone:getSubtype() == df.civzone_type.Pond
        and zone.x1 == pond.min.x and zone.y1 == pond.min.y and zone.z == pond.min.z
        and zone.x2 == pond.min.x and zone.y2 == pond.min.y then return zone end
end

local function stop_filling(plan,pond)
    local zone = irrigation_zone(plan,pond)
    if zone then
        zone.zone_settings.pond.flag.keep_filled = false
        zone.spec_sub_flag.active = false
    end
    if plan.irrigating then plan.irrigating[pond] = nil end
    return zone
end

function Plan:monitor_farm_irrigation(pond,task)
    local field = pond and pond.workshop_room
    local zone = pond and pond.temporary and stop_filling(self,pond)
    if not field or field.type ~= 'farmplot' or field.outdoor or not pond.temporary then
        if task then return self:quarantine(task,'unlinked pond') end
        return false,'unlinked pond'
    end
    local state,wet = farm_state(field)
    if state == 'ready' or field.bld_id >= 0 then
        return true, 'irrigation complete'
    end
    if state ~= 'dry stone' then return false, state end
    local p = pond.min
    if p.z ~= field.min.z+1 or not field:include{x=p.x,y=p.y,z=p.z-1}
        or not pond:is_dug() then return false, 'waiting for safe inlet' end
    if not zone then
        if not self:try_construct_activityzone(pond) then return false, 'waiting for pond' end
        zone = irrigation_zone(self,pond)
    end
    if not zone then return false, 'waiting for pond' end
    self.irrigating = self.irrigating or {}
    self.irrigating[pond] = wet or 0
    zone.spec_sub_flag.active = true
    zone.zone_settings.pond.flag.keep_filled = true
    return false, 'waiting for bucket irrigation'
end

-- One bucket often wets only the central tile. Cut off at any change in
-- coverage or depth above one, then recheck the perimeter before another.
function Plan:check_irrigation()
    for pond,initial in pairs(self.irrigating) do
        local ok,state,wet = pcall(farm_state,pond.workshop_room)
        if not ok or state ~= 'dry stone' or wet ~= initial then
            stop_filling(self,pond)
        end
    end
    if not next(self.irrigating) then self.irrigating = nil end
end

function Plan:stop_irrigation()
    for _, pond in ipairs(self.room_category.pond or {}) do
        if pond.temporary and pond.bld_id >= 0 then
            stop_filling(self,pond)
        end
    end
end

function Plan:try_construct_farmplot(r)
    if not r then return false end

    if r.bld_id and r.bld_id >= 0 and df.building.find(r.bld_id) then
        return true
    end

    local width = (r.max.x - r.min.x) + 1
    local height = (r.max.y - r.min.y) + 1
    local state = farm_state(r)
    if state ~= 'ready' then
        for _, pond in ipairs(self.room_category.pond or {}) do
            if pond.temporary and pond.workshop_room == r then
                self:add_task(TASK_TYPE.monitor_farm_irrigation, pond)
                break
            end
        end
        return false, state
    end
    local bld = construct_at(r, df.building_type.FarmPlot, -1, -1, nil, width, height)
    if bld then
        r.bld_id = bld.id
        self:_log('farm plot designated at ' .. tostring(r.min.x) .. ','
            .. tostring(r.min.y) .. ',' .. tostring(r.min.z)
            .. ' (bld ' .. bld.id .. ')')
        self:add_task(TASK_TYPE.setup_farmplot, r)
        return true
    end
    return false
end

function Plan:try_construct_activityzone(r)
    if not r then return false end
    local pos = r:pos()

    local bld_id = r.bld_id
    if bld_id and bld_id >= 0 and df.building.find(bld_id) then
        return true
    end

    -- v50+: activity zones are civzone buildings; civzone type is the subtype.
    local zone_types = {
        pasture = df.civzone_type.Pen,
        pond = df.civzone_type.Pond,
        gathering = df.civzone_type.PlantGathering,
        fishing = df.civzone_type.FishingArea,
        meeting = df.civzone_type.MeetingHall,
        watersource = df.civzone_type.WaterSource,
        training = df.civzone_type.AnimalTraining,
    }
    local subtype = zone_types[r.type] or df.civzone_type.MeetingHall

    local width = (r.max.x - r.min.x) + 1
    local height = (r.max.y - r.min.y) + 1
    local extents = df.reinterpret_cast(df.building_extents_type, df.new('uint8_t', width*height))
    for i=0,width*height-1 do extents[i] = 1 end
    local bld, err = dfhack.buildings.constructBuilding{
        type = df.building_type.Civzone,
        subtype = subtype,
        abstract = true,
        pos = { x = r.min.x, y = r.min.y, z = pos.z },
        width = width,
        height = height,
        fields = {
            assigned_unit_id = -1,
            room = { x = r.min.x, y = r.min.y, width = width, height = height, extents = extents },
        },
    }
    if not bld then
        dfhack.println('[df-ai] failed to create zone ' .. r.type .. ': ' .. tostring(err))
        return false
    end

    r.bld_id = bld.id
    return true
end

function Plan:try_construct_tradedepot(r)
    if not r then return false end

    if r.bld_id and r.bld_id >= 0 and df.building.find(r.bld_id) then
        return true
    end

    -- C++: the depot is built from exactly 3 blocks (constructWithItems)
    local blocks = find_build_materials('BLOCKS', 3)
    if #blocks < 3 then
        local last = WORKSHOP_MATERIAL_MISS.rate_limit['depot blocks']
        local now = df.global.cur_year_tick or 0
        if not last or now - last > 6000 then
            WORKSHOP_MATERIAL_MISS.rate_limit['depot blocks'] = now
            dfhack.println('[df-ai:plan] waiting for depot blocks ('
                .. #blocks .. '/3)')
        end
        return false, 'depot blocks'
    end

    local bld = construct_at(r, df.building_type.TradeDepot, -1, -1, nil,
        nil, nil, nil, blocks)
    if bld then
        r.bld_id = bld.id
        return true
    end
    return false
end

function Plan:try_construct_windmill(r)
    if not r then return false end

    if r.bld_id and r.bld_id >= 0 and df.building.find(r.bld_id) then
        return true
    end

    local bld = construct_at(r, df.building_type.Windmill)
    if bld then
        r.bld_id = bld.id
        return true
    end
    return false
end

-- ============================================================
-- Furniture placement helpers
-- ============================================================

-- Safe building lookup by id: df.building.find is a binary search over
-- world.buildings.all (sorted by id) — correct while no buildings are
-- removed, but the wagon deconstructs and canceled constructions get
-- culled early in fort life. Scan-compare never lies.
function Plan:_find_building(id)
    if id == nil or id < 0 then return nil end
    local ok, bld = pcall(df.building.find, id)
    if ok and bld and bld.id == id then return bld end
    local ok2, all = pcall(function() return df.global.world.buildings.all end)
    if ok2 and all then
        for _, b in ipairs(all) do
            if b.id == id then return b end
        end
    end
    return nil
end

-- job_item filter per furniture type. The r3.6 bug: buildings were
-- created with NO items and NO filters, so DF created them, found the
-- construction job unfulfillable, deleted the building, and checkroom
-- "recovered" it — the 120-cage-trap loop. With a filter the job is
-- real and dwarves fetch the item themselves.
-- Built lazily: enum names are probed once (53.16-safe, no throws).
local FURNITURE_FILTERS

local function tool_use_filter(use_name)
    local ok, v = pcall(function() return df.tool_use[use_name] end)
    if not ok or v == nil then return nil end
    return { item_type = df.item_type.TOOL, has_tool_use = v }
end

local function item_type_filter(tname)
    local ok, v = pcall(function() return df.item_type[tname] end)
    if not ok or v == nil then return nil end
    return { item_type = v }
end

local function furniture_filters()
    if FURNITURE_FILTERS ~= nil then return FURNITURE_FILTERS end
    local IT = df.item_type
    local f = {}
    local function add(name, filter)
        if filter then f[name] = filter end
    end
    add('bed', { item_type = IT.BED })
    add('chair', { item_type = IT.CHAIR })
    add('table', { item_type = IT.TABLE })
    add('door', { item_type = IT.DOOR })
    add('cabinet', { item_type = IT.CABINET })
    add('chest', { item_type = IT.BOX })
    add('coffin', { item_type = IT.COFFIN })
    add('statue', { item_type = IT.STATUE })
    add('weapon_rack', { item_type = IT.WEAPONRACK })
    add('armor_stand', { item_type = IT.ARMORSTAND })
    add('cage', { item_type = IT.CAGE })
    add('restraint', { item_type = IT.CHAIN })
    add('quern', { item_type = IT.QUERN })
    add('millstone', { item_type = IT.MILLSTONE })
    add('traction_bench', { item_type = IT.TRACTION_BENCH })
    add('splint', { item_type = IT.SPLINT })
    add('crutch', { item_type = IT.CRUTCH })
    add('floodgate', { item_type = IT.FLOODGATE })
    add('hatch', { item_type = IT.HATCH_COVER })
    -- TRAPPARTS = mechanisms (the confusingly-named "trap parts" item
    -- type — NOT weapon-trap components, which are TRAPCOMP)
    add('cage_trap', item_type_filter('TRAPPARTS'))
    add('lever', item_type_filter('TRAPPARTS'))
    add('gear_assembly', item_type_filter('TRAPPARTS'))
    add('track_stop', item_type_filter('TRAPPARTS'))
    add('pressure_plate', item_type_filter('TRAPPARTS'))
    add('nest_box', tool_use_filter('NEST_BOX'))
    add('hive', tool_use_filter('HIVE'))
    add('offering_place', tool_use_filter('PLACE_OFFERING'))
    add('pedestal', tool_use_filter('DISPLAY_OBJECT'))
    add('bookcase', tool_use_filter('BOOKCASE'))
    add('instrument', item_type_filter('INSTRUMENT'))
    FURNITURE_FILTERS = f
    return f
end

function Plan:try_furnish(r, f)
    if not r or not f then return false end
    -- 'none' furniture are layout placeholders from the templates, not
    -- real buildings — complete silently (they were spamming the log:
    -- "furniture has no building mapping: none", live-verified r3.6)
    if f.type == 'none' then return true end

    -- already placed (and the building still exists) → run the C++
    -- furnish_check completion phase once, then done
    if f.bld_id and f.bld_id >= 0 then
        local fb = self:_find_building(f.bld_id)
        if fb then
            if f.pos and (fb.x1~=f.pos.x or fb.y1~=f.pos.y or fb.z~=f.pos.z) then
                f.bld_id,f._checked = -1,nil
                f._wait_reason = 'building moved'
                return false
            end
            if not f._checked then
                local ok_c, done = pcall(function()
                    return self:_furnish_check(r, f, fb)
                end)
                if not ok_c then
                    f._wait_reason = 'furnish check failed: ' .. tostring(done)
                    return false
                end
                if not done then return false end
                f._checked = true
            end
            return true
        end
        f.bld_id = -1
    end
    -- ignored furniture (activation gates: cage-trap rings, optional
    -- doors/statues) complete without building — priority rules flip
    -- the ignore flag later
    if f.ignore then return true end
    if r.type == 'pond' and r.temporary and f.type == 'hatch' and r.workshop_room and r.workshop_room.bld_id < 0 then return false end
    if f.gave_up then return true end
    -- A pending furniture task can outlive its dig task across a reload.
    if f.type == 'hatch' and f.dig == df.tile_dig_designation.DownStair
        and r:missing_down_stair() then
        f._wait_reason = 'waiting for excavation'
        return false
    end

    local pos = f.pos
    if not pos then
        pos = r:pos()
    end

    local BT = df.building_type
    local name_map = {
        bed = { BT.Bed },
        chair = { BT.Chair },
        table = { BT.Table },
        door = { BT.Door },
        cabinet = { BT.Cabinet },
        chest = { BT.Box },
        coffin = { BT.Coffin },
        statue = { BT.Statue },
        weapon_rack = { BT.Weaponrack },
        armor_stand = { BT.Armorstand },
        cage = { BT.Cage },
        cage_trap = { BT.Trap, df.trap_type.CageTrap },
        nest_box = { BT.NestBox },
        hive = { BT.Hive },
        offering_place = { BT.OfferingPlace },
        pedestal = { BT.DisplayFurniture },
        traction_bench = { BT.TractionBench },
        floodgate = { BT.Floodgate },
        hatch = { BT.Hatch },
        gear_assembly = { BT.GearAssembly },
        lever = { BT.Trap, df.trap_type.Lever },
        roller = { BT.Rollers },
        track_stop = { BT.Trap, df.trap_type.TrackStop },
        vertical_axle = { BT.AxleVertical },
        horizontal_axle = { BT.AxleHorizontal },
        water_wheel = { BT.WaterWheel },
        screw_pump = { BT.ScrewPump },
        archery_target = { BT.ArcheryTarget },
        restraint = { BT.Chain },
        bookcase = { BT.Bookcase },
        well = { BT.Well },
        slab = { BT.Slab },
        window = { BT.WindowGlass },
    }

    local spec = name_map[f.type]
    if not spec then
        task_log_once(self, { room = r, type = 'furnish' },
            'furniture has no building mapping: ' .. tostring(f.type))
        f.gave_up = true
        return true
    end

    -- never furnish into solid rock (C++: "waiting for wall to be
    -- excavated")
    local block = dfhack.maps.getTileBlock(pos.x, pos.y, pos.z)
    if block then
        local lx, ly = pos.x % 16, pos.y % 16
        local ok_t, tt = pcall(function() return block.tiletype[lx][ly] end)
        local shape = nil
        if ok_t and tt ~= nil then
            pcall(function() shape = df.tiletype.attrs[tt].shape end)
        end
        if shape ~= nil and (shape == df.tiletype_shape.WALL
            or shape == df.tiletype_shape.TREE) then
            f._wait_reason = 'waiting for excavation'
            return false
        end
        -- tile already has a building (ours tracked above): a foreign
        -- building means this spot is permanently taken
        local ok_o, occ = pcall(function() return block.occupancy[lx][ly] end)
        if ok_o and occ and occ.building and occ.building ~= 0 then
            f._attempts = (f._attempts or 0) + 1
            if f._attempts > 3 then
                f.gave_up = true
                task_log_once(self, { room = r, type = 'furnish' },
                    'tile occupied by another building: ' .. tostring(f.type)
                    .. ' at ' .. pos.x .. ',' .. pos.y .. ',' .. pos.z)
                return true
            end
            f._wait_reason = 'tile occupied'
            return false
        end
    end

    -- the filter: without one DF deletes the building almost
    -- immediately (unfulfillable job) — THE r3.6 trap-loop cause
    local filters = furniture_filters()[f.type]
    if filters == nil and f.type ~= 'well' and f.type ~= 'window'
        and f.type ~= 'roller' and f.type ~= 'vertical_axle'
        and f.type ~= 'horizontal_axle' and f.type ~= 'water_wheel'
        and f.type ~= 'screw_pump' and f.type ~= 'archery_target' then
        -- no filter mapping and the type needs materials: skip for now
        -- (retry-capped) instead of creating a doomed building
        f._attempts = (f._attempts or 0) + 1
        if f._attempts > 6 then
            f.gave_up = true
            task_log_once(self, { room = r, type = 'furnish' },
                'no item filter known for ' .. tostring(f.type) .. ' — skipped')
            return true
        end
        f._wait_reason = 'no item filter for ' .. tostring(f.type)
        return false
    end

    -- Reserve a real door or bed instead of repeatedly creating jobs
    -- that DF cancels while the workshop is still producing furniture.
    local items
    local material = ({bed='BED',door='DOOR',statue='STATUE',lever='TRAPPARTS',
        cage_trap='TRAPPARTS',hatch='HATCH_COVER',floodgate='FLOODGATE',
        chair='CHAIR',table='TABLE',cabinet='CABINET',coffin='COFFIN',chest='BOX'})[f.type]
    if f.type == 'well' then
        items = {}
        for _,category in ipairs{'BLOCKS','CHAIN','BUCKET','TRAPPARTS'} do
            local item = find_build_materials(category,1)[1]
            if not item then f._wait_reason = 'waiting for '..category return false end
            table.insert(items,item)
        end
    elseif material then
        if f.type == 'cage_trap' then
            -- A large trap ring can consume each mechanism as it is made.
            -- Leave enough for a rescue lever and both ends of its link.
            for _,task in ipairs(self.tasks_generic) do
                if task.type == TASK_TYPE.rescue_caged and #find_build_materials(material,4) < 4 then
                    f._wait_reason = 'mechanisms reserved for rescue'
                    return false
                end
            end
        end
        items = find_build_materials(material, 1)
        if #items == 0 then
            if f.type == 'statue' and self.ai.stocks then self.ai.stocks.need_statue = true end
            f._wait_reason = 'waiting for ' .. f.type
            return false
        end
    end
    local spec_table = {
        type = spec[1],
        subtype = spec[2] or -1,
        custom = -1,
        pos = { x = pos.x, y = pos.y, z = pos.z },
    }
    if items then spec_table.items = items
    elseif filters then spec_table.filters = { filters } end

    local ok, bld = pcall(dfhack.buildings.constructBuilding, spec_table)
    if ok and bld then
        f.bld_id = bld.id
        f._checked = nil
        f._wait_reason = nil
        -- C++ try_furnish_archerytarget: aim direction from the target's
        -- position — without it v50 archery targets are unusable for
        -- practice (no valid firing direction)
        if f.type == 'archery_target' then
            pcall(function()
                if df.building_archerytargetst:is_instance(bld)
                    and df.building_archerytargetst.TopToBottom then
                    bld.archery_direction = (pos.y > 2)
                        and df.building_archerytargetst.TopToBottom
                        or df.building_archerytargetst.BottomToTop
                end
            end)
        end
        self:_log('placed ' .. tostring(f.type) .. ' at '
            .. pos.x .. ',' .. pos.y .. ',' .. pos.z
            .. ' (bld ' .. bld.id .. ')')
        return false
    end
    f.bld_id = -1
    f._attempts = (f._attempts or 0) + 1
    if f._attempts > 6 then
        f.gave_up = true
        task_log_once(self, { room = r, type = 'furnish' },
            'placement kept failing: ' .. tostring(f.type) .. ' at '
            .. pos.x .. ',' .. pos.y .. ',' .. pos.z .. ': ' .. tostring(bld))
        return true
    end
    f._wait_reason = 'construct failed: ' .. tostring(bld)
    return false
end

local ROOM_ZONE_TYPE = {
    bedroom = 'Bedroom',
    dormitory = 'Dormitory',
    dininghall = 'DiningHall',
    nobleroom = 'Office',
    office = 'Office',
    barracks = 'Barracks',
    cemetery = 'Tomb',
    tomb = 'Tomb',
    jail = 'Dungeon',
    -- infirmary intentionally absent: v50 hospitals are LOCATIONS
    -- (abstract buildings), not civzones — df.civzone_type has no
    -- Hospital member on 53.16 (live-verified). The room is still
    -- dug and furnished with beds/restraints; hospital registration
    -- belongs to the game's location system.
    meeting = 'MeetingHall',
    location = 'MeetingHall',
}

-- does this room type get a v50 civzone at all? (invalid/missing enum
-- members must NOT fall through to a wrong-zone default)
local function room_zone_subtype(rtype)
    local zt = ROOM_ZONE_TYPE[rtype]
    if not zt then return nil end
    local ok, sub = pcall(function() return df.civzone_type[zt] end)
    if not ok or not sub then return nil end
    return sub
end

-- C++ Plan::furnish_check — the completion phase after a furniture
-- building exists: wait for construction, then apply the type-specific
-- configuration (door flags, hatch behavior, jail justice, archery
-- target) and finally makeroom (v50: create the room's civzone).
-- Returns true when this furniture is fully DONE.
function Plan:_furnish_check(r, f, bld)
    -- destroyed building? try_furnish's caller resets bld_id
    if not bld then return true end

    -- wait for the construction job to finish
    local ok_s, stage, max = pcall(function()
        return bld:getBuildStage(), bld:getMaxBuildStage()
    end)
    if not ok_s or not stage or not max then return false end
    if stage < max then
        f._wait_reason = 'waiting for construction (' .. tostring(stage)
            .. '/' .. tostring(max) .. ')'
        return false
    end

    -- type-specific post-construct configuration (C++ furnish_check)
    if f.type == 'archery_target' then
        f.makeroom = true
    elseif f.type == 'door' then
        if df.building_doorst:is_instance(bld) then
            pcall(function()
                bld.door_flags.pet_passable = true
                bld.door_flags.internal = f.internal == true
            end)
        end
    elseif f.type == 'hatch' then
        if df.building_hatchst:is_instance(bld) then
            pcall(function()
                if r.type == 'pitcage' then
                    bld.door_flags.forbidden = true
                    bld.door_flags.pet_passable = false
                else
                    bld.door_flags.pet_passable = true
                end
                bld.door_flags.internal = f.internal == true
            end)
        end
    end

    -- jail cages/restraints: justice buildings (C++ sets a 1x1 room +
    -- justice flag; v50 keeps the flag on the building)
    if r.type == 'jail' and (f.type == 'cage' or f.type == 'restraint') then
        pcall(function() bld.flags.justice = true end)
    end

    -- r3.8 C++ furnish_check: coffins allow burial, no pets (the
    -- cemetery zone flags handle the rest; without allow_burial DF
    -- never buries anyone in them)
    if f.type == 'coffin' and df.building_coffinst:is_instance(bld) then
        pcall(function()
            bld.burial_mode.allow_burial = true
            bld.burial_mode.no_citizens = false
            bld.burial_mode.no_pets = true
        end)
    end

    -- r3.8 C++ setup_lever: once the lever is BUILT, link it to its
    -- target (floodgate) while closed, then start the
    -- cistern monitor for input levers.
    if f.type == 'lever' and f.target then
        local ok_l, done = pcall(function()
            return self:setup_lever(r, f)
        end)
        if not ok_l then
            f._wait_reason = 'lever setup failed: ' .. tostring(done)
            return false
        end
        if not done then
            f._wait_reason = 'lever link pending'
            return false
        end
        return true
    end

    -- makeroom (v50: zone the room once dug)
    if f.makeroom and r.status ~= 'plan' then
        local reason
        if not r:is_dug(reason) then
            f._wait_reason = 'waiting to make room'
            return false
        end
        -- rooms with no v50 civzone equivalent (infirmary → location,
        -- not zone) are done once dug — do not block on a zone that
        -- will never exist
        if room_zone_subtype(r.type) then
            local zb = self:_ensure_room_zone(r)
            if not zb then
                f._wait_reason = 'zone creation pending'
                return false
            end
            -- The planner may reserve a bedroom before it is dug. At
            -- that point set_owner had no zone to give to the resident.
            if r.type=='bedroom' and r.owner and r.owner>=0 and zb.assigned_unit_id<0 then
                local resident = df.unit.find(r.owner)
                if resident then dfhack.buildings.setOwner(zb,resident) end
            end
        end
    end

    return true
end

-- ============================================================
-- Levers & cisterns (plan_cistern.cpp port, r3.8)
--
-- The well template places two levers: `internal` = the INPUT gate
-- (river → reserve), non-internal = the OUTPUT gate (reserve → the
-- cistern under the well). setup_lever links each lever to its
-- floodgate with a real LinkBuildingToTrigger job (2 mechanisms);
-- monitor_cistern then coordinates the gates so the cistern fills
-- without flooding the fort. Only the monitor authorizes a pull.
-- ============================================================

-- C++ Plan::pull_lever: queue a PullLever job on the lever building
-- (same shape as DFHack's own lever.lua leverPullJob).
function Plan:pull_lever(f)
    local bld = self:_find_building(f.bld_id or -1)
    if not bld then return false, 'lever missing' end
    for _, job in ipairs(bld.jobs or {}) do
        if job.job_type == df.job_type.PullLever then
            return true, 'waiting for someone to pull the lever'
        end
    end
    if #(bld.jobs or {}) >= 10 then
        return false, 'lever job list is full'
    end
    local ok, err = pcall(function()
        local ref = df.general_ref_building_holderst:new()
        ref.building_id = bld.id
        local job = df.job:new()
        job.job_type = df.job_type.PullLever
        job.pos = { x = bld.x1, y = bld.y1, z = bld.z }
        job.general_refs:insert('#', ref)
        bld.jobs:insert('#', job)
        dfhack.job.linkIntoWorld(job, true)
        dfhack.job.checkBuildingsNow()
    end)
    if not ok then
        dfhack.printerr('[df-ai] pull lever failed: ' .. tostring(err))
        return false, 'pull lever failed'
    end
    return true, 'waiting for someone to pull the lever'
end

-- A linkage is safe only when every mechanism leads to the one
-- intended building. In particular a player's second target vetoes pulls.
local function linkage(lever, target)
    if not lever or lever:getType() ~= df.building_type.Trap
        or lever:getSubtype() ~= df.trap_type.Lever then return 'invalid' end
    if #lever.linked_mechanisms == 0 then return 'unlinked' end
    for _,m in ipairs(lever.linked_mechanisms) do
        if not target or dfhack.items.getHolderBuilding(m) ~= target then return 'foreign' end
    end
    return 'linked'
end

function Plan:cage_status(item)
    local found = false
    for _,ref in ipairs(item.general_refs) do
        if ref:getType() == df.general_ref_type.CONTAINS_UNIT then
            local u = ref:getUnit()
            if not u or not dfhack.units.isAlive(u) or not dfhack.units.isCitizen(u)
                or dfhack.units.isInvader(u) then return 'unsafe' end
            found = true
        end
    end
    return found and 'citizens' or 'empty'
end

function Plan:rescue_caged(t)
    local r,f = t.room,t.furniture
    if not r or r.type ~= 'releasecage' or not f or f.type ~= 'lever' or f.target then
        return self:quarantine(t,'missing dedicated rescue lever')
    end
    local item = df.item.find(t.item_id)
    if not item or item:getType() ~= df.item_type.CAGE then return true,'cage gone' end
    local status = self:cage_status(item)
    local b = t.building_id and self:_find_building(t.building_id)
    if b and (b:getType() ~= df.building_type.Cage or not r:include{x=b.x1,y=b.y1,z=b.z}) then
        return self:quarantine(t,'unexpected cage building')
    end
    if status == 'unsafe' then return true,'unsafe cage occupants' end
    if status == 'empty' then
        if b and dfhack.items.getHolderBuilding(item) == b then dfhack.buildings.deconstruct(b) end
        return true,'cage emptied'
    end
    local lever = self:_find_building(f.bld_id)
    if not lever or lever:getBuildStage() < lever:getMaxBuildStage() then return false,'waiting for lever' end
    local state = linkage(lever,b)
    if state == 'foreign' or state == 'invalid' then return false,'unsafe lever target' end
    if #lever.jobs > 0 then return false,'lever busy' end
    if not b then
        if not item.flags.on_ground or not item_free_for_build(item) then return false,'waiting for cage' end
        for x=r.min.x,r.max.x do for y=r.min.y,r.max.y do
            local pos = {x=x,y=y,z=r.min.z}
            local des,occ = dfhack.maps.getTileFlags(pos)
            if des and not des.hidden and des.flow_size == 0 and occ.building == 0
                and df.tiletype.attrs[dfhack.maps.getTileType(pos)].shape == df.tiletype_shape.FLOOR then
                local cage = dfhack.buildings.constructBuilding{type=df.building_type.Cage,pos=pos,items={item}}
                if cage then t.building_id = cage.id end
                return false,'securing cage'
            end
        end end
        return false,'waiting for release space'
    end
    if b:getBuildStage() < b:getMaxBuildStage() then return false,'securing cage' end
    if dfhack.items.getHolderBuilding(item) ~= b then return self:quarantine(t,'cage replaced') end
    if state == 'unlinked' then return self:link_lever(f,{bld_id=b.id}) end
    local _,reason = self:pull_lever(f)
    return false,reason
end

-- C++ Plan::link_lever: queue a LinkBuildingToTrigger job wiring the
-- lever building to its target floodgate. Idempotent: returns true
-- once linked (or a link job is pending returns false-wait).
function Plan:link_lever(src, dst)
    local bld = self:_find_building(src.bld_id or -1)
    if not bld then return false, 'lever not constructed' end
    local ok_s, stage, max = pcall(function()
        return bld:getBuildStage(), bld:getMaxBuildStage()
    end)
    if not ok_s or not stage or not max or stage < max then
        return false, 'lever not constructed'
    end

    local tbld = self:_find_building(dst.bld_id or -1)
    if not tbld then return false, 'lever target not constructed' end
    local ok_t, tstage, tmax = pcall(function()
        return tbld:getBuildStage(), tbld:getMaxBuildStage()
    end)
    if not ok_t or not tstage or not tmax or tstage < tmax then
        return false, 'lever target not constructed'
    end

    local state = linkage(bld,tbld)
    if state == 'linked' then return true,'linked' end
    if state ~= 'unlinked' then return false,'unexpected lever target' end
    if #bld.jobs > 0 then return false,'lever busy' end

    local mechas = find_build_materials('TRAPPARTS', 2)
    if #mechas < 2 then
        return false, 'need 2 mechanisms'
    end

    local ok, err = pcall(function()
        local reflink = df.general_ref_building_triggertargetst:new()
        reflink.building_id = tbld.id
        local refhold = df.general_ref_building_holderst:new()
        refhold.building_id = bld.id

        local job = df.job:new()
        job.job_type = df.job_type.LinkBuildingToTrigger
        job.pos = {x=bld.centerx, y=bld.centery, z=bld.z}
        job.general_refs:insert('#', reflink)
        job.general_refs:insert('#', refhold)
        bld.jobs:insert('#', job)
        dfhack.job.linkIntoWorld(job, true)

        -- role constants live in job_role_type in 53.16 (live-verified:
        -- df.job_item_ref has no LinkToTrigger/LinkToTarget members)
        dfhack.job.attachJobItem(job, mechas[1],
            df.job_role_type.LinkToTarget, -1, 0)
        dfhack.job.attachJobItem(job, mechas[2],
            df.job_role_type.LinkToTrigger, -1, 0)
        dfhack.job.checkBuildingsNow()
    end)
    if not ok then
        dfhack.printerr('[df-ai] lever link failed: ' .. tostring(err))
        return false, 'lever link failed'
    end
    return false, 'waiting for lever to be linked to target'
end

-- C++ Plan::setup_lever — called from furnish_check when a lever with
-- a target finishes construction.
function Plan:setup_lever(r, f)
    if not f.target then return true end
    local linked = self:link_lever(f, f.target)
    if not linked then
        return false
    end
    if f.internal then
        self:add_task(TASK_TYPE.monitor_cistern)
    end
    return true
end

local function water_tile(p)
    local block = dfhack.maps.getTileBlock(p.x,p.y,p.z)
    if not block then return end
    local i,j = p.x%16,p.y%16
    local des = block.designation[i][j]
    local attr = df.tiletype.attrs[block.tiletype[i][j]]
    if not attr or not des or des.liquid_type or des.water_table then return end
    return des.flow_size,attr.shape,attr.material
end

-- Work back towards the access stair, one column at a time. Never
-- channel the bottom floor or designate work under an occupied tile.
function Plan:dig_cistern(r)
    if not r or r.cistern_type ~= 'well' or r.max.z<=r.min.z then return true,'invalid basin' end
    local shape = df.tiletype_shape
    local stair
    for _,f in ipairs(r.layout) do
        if f.pos.x==r.min.x-1 and f.dig==df.tile_dig_designation.UpStair then stair=f.pos.y end
    end
    if not stair then return false,'missing west access stair' end
    -- A breach in the permanent floor drains into the level below. Do not
    -- remove the intermediate floors until the entire bottom is intact.
    for x=r.min.x,r.max.x do for y=r.min.y,r.max.y do
        local depth,t = water_tile{x=x,y=y,z=r.min.z}
        if depth~=0 or t~=shape.FLOOR then return false,'unsafe basin floor' end
    end end
    for z=r.min.z+1,r.max.z do
        for x=r.max.x,r.min.x,-1 do
            local next_tile,dist = nil,-1
            for y=r.min.y,r.max.y do
                local p = {x=x,y=y,z=z}
                local depth,t = water_tile(p)
                if depth~=0 then return false,'wet or unknown basin' end
                if t == shape.FLOOR then
                    if math.abs(y-stair)>dist then next_tile,dist=p,math.abs(y-stair) end
                elseif t ~= (shape.EMPTY or shape.OPEN_SPACE) and t ~= shape.RAMP_TOP then
                    return false,'waiting for excavation'
                end
            end
            if next_tile then
                for _,u in ipairs(df.global.world.units.active) do
                    if u.pos.x==x and u.pos.y==next_tile.y and u.pos.z<=z and u.pos.z>=r.min.z then
                        return false,'waiting for basin to clear'
                    end
                end
                local below = water_tile{x=x,y=next_tile.y,z=z-1}
                if below~=0 then return false,'unsafe lower basin' end
                self:dig_tile(x,next_tile.y,z,df.tile_dig_designation.Channel)
                return false,'channeling intermediate floor'
            end
        end
    end
    r.channeled = true
    return true,'basin ready'
end

local function complete(b,kind)
    return b and b:getType()==kind and b:getBuildStage()==b:getMaxBuildStage()
end

-- Never command both gates in the same pass. In DF an opening/closing
-- gate remains in transit after the lever job itself disappears.
function Plan:gate_action(input,output,reserve,basin,safe)
    if input.opening or input.closing or output.opening or output.closing then return nil,'gate in motion' end
    if not safe or not reserve or not basin or basin>=6 then
        if not input.closed then return 'input','isolating river' end
        if not output.closed then return 'output','isolating well' end
        return nil,'isolated'
    end
    if not input.closed then
        if not output.closed or reserve>=6 then return 'input','closing input' end
        return nil,'filling reserve'
    end
    if not output.closed then
        -- Flow can stop when the connected levels equalize, well before
        -- the reserve empties. Isolate it before requesting another batch.
        if reserve<=1 or reserve<=basin then return 'output','closing output' end
        return nil,'filling well'
    end
    if reserve>=6 then return 'output','opening output' end
    return 'input','opening input'
end

function Plan:monitor_cistern()
    local c,r,well,input,output
    for _,room in ipairs(self.room_category.cistern or {}) do
        if room.cistern_type=='reserve' then r=room elseif room.cistern_type=='well' then c=room end
    end
    if not c or not r or not r.intake or not r.workshop_room or c.workshop_room~=r.workshop_room then
        return false,'no validated intake'
    end
    for _,f in ipairs(r.workshop_room.layout) do
        if f.type=='well' then well=self:_find_building(f.bld_id) end
        if f.type=='lever' and f.target then
            for _,gate in ipairs(r.layout) do
                if gate==f.target and gate.type=='floodgate' then
                    if f.internal then input=f else output=f end
                end
            end
        end
    end
    if not input or not output then return false,'missing controls' end
    local function control(f)
        local gate = self:_find_building(f.target.bld_id)
        local lever = self:_find_building(f.bld_id)
        if complete(gate,df.building_type.Floodgate) and complete(lever,df.building_type.Trap)
            and linkage(lever,gate)=='linked' and #lever.jobs==0 then return gate.gate_flags end
    end
    local gi,go = control(input),control(output)
    if not gi then
        if go and not go.closed and not go.opening and not go.closing then self:pull_lever(output) end
        return false,'waiting for input link'
    end
    local safe = c.channeled and complete(well,df.building_type.Well) and r:is_dug()
    local route = false
    for _,hall in ipairs(self.corridors) do
        if hall.corridor_type=='aqueduct' and hall.workshop_room==r then
            route = true
            if not hall:is_dug() then safe=false end
        elseif not hall.outdoor and hall.status~='plan' and hall.corridor_type~='aqueduct' then
            for x=hall.min.x,hall.max.x do for y=hall.min.y,hall.max.y do
                for z=hall.min.z,hall.max.z do if water_tile{x=x,y=y,z=z}~=0 then safe=false end end
            end end
        end
    end
    for _,u in ipairs(df.global.world.units.active) do
        if r:include(u.pos) or c:include(u.pos) then safe=false end
        for _,hall in ipairs(self.corridors) do
            if hall.workshop_room==r and hall:include(u.pos) then safe=false end
        end
    end
    if safe and route and output.target.ignore then
        output.target.ignore=false
        self:furnish_room(r)
    end
    if not go then
        if not gi.closed and not gi.opening and not gi.closing then self:pull_lever(input) end
        return false,'waiting for output link'
    end
    local p = r.intake
    local river,_,mat = water_tile{x=p.rx,y=p.ry,z=p.z}
    local _,plug = water_tile(p)
    local m = df.tiletype_material
    safe = safe and route and river and river>0 and (mat==m.RIVER or mat==m.BROOK)
    if safe and plug==df.tiletype_shape.WALL and gi.closed and go.closed
        and not gi.opening and not go.opening and not gi.closing and not go.closing then
        local depth,shape = water_tile{x=p.x,y=p.y,z=p.z+1}
        if depth==0 and shape==df.tiletype_shape.FLOOR and not dfhack.buildings.findAtTile(p.x,p.y,p.z+1) then
            self:dig_tile(p.x,p.y,p.z+1,df.tile_dig_designation.Channel)
        end
        return false,'opening sealed intake from bank'
    end
    safe = safe and (plug==df.tiletype_shape.RAMP or plug==df.tiletype_shape.FLOOR)
    local basin = c:pos()
    basin.z = c.max.z
    local action,why = self:gate_action(gi,go,water_tile(r:pos()),water_tile(basin),safe)
    if action then self:pull_lever(action=='input' and input or output) end
    return false,why
end

-- ============================================================
-- Room assignment (plan_assign.cpp port, v50 civzone-based rooms)
--
-- v50/53.16 has no building.is_room / bld.owner any more: "rooms" are
-- CIVZONE buildings (Bedroom / DiningHall / Office / Barracks / Tomb
-- / Dungeon zones) with assigned_unit_id + squad_room_info. The C++
-- makeroom(set_extents + is_room) translates to "create the matching
-- zone over the dug room". dfhack.buildings.setOwner(zone, unit)
-- handles owned_buildings + spouse sharing.
-- ============================================================

-- create (or find) the civzone covering a dug room. Returns the
-- building or nil. One zone per room (tracked on the room itself).
-- Rooms whose type has no v50 civzone (infirmary, corridors, ...) get
-- no zone at all — never a wrong-zone fallback.
function Plan:_ensure_room_zone(r)
    if not r or r.status == 'plan' then return nil end
    if r.zone_id and r.zone_id >= 0 then
        local zb = df.building.find(r.zone_id)
        if zb then return zb end
        r.zone_id = -1
    end
    local subtype = room_zone_subtype(r.type)
    if not subtype then return nil, 'no zone type for ' .. tostring(r.type) end
    -- permanent give-up: a room whose zone cannot be created must not
    -- retry forever (the r3.6 trap-loop lesson, applied to zones)
    if r.zone_gave_up then return nil, 'zone creation gave up' end
    -- the room must be dug before zoning it (C++ makeroom waited for
    -- is_dug the same way)
    local reason
    if not r:is_dug(reason) then return nil end

    local pos = r:pos()
    local width = (r.max.x - r.min.x) + 1
    local height = (r.max.y - r.min.y) + 1
    -- quickfort's zone.lua pattern: a civzone needs room.extents to
    -- cover tiles, plus assigned_unit_id (live-verified DFHack API)
    local bld, err
    local ok_c = pcall(function()
        local area = width * height
        local extents = df.reinterpret_cast(df.building_extents_type,
            df.new('uint8_t', area))
        for i = 0, area - 1 do extents[i] = 1 end
        bld, err = dfhack.buildings.constructBuilding{
            type = df.building_type.Civzone,
            subtype = subtype,
            abstract = true,
            pos = { x = r.min.x, y = r.min.y, z = pos.z },
            width = width,
            height = height,
            fields = {
                assigned_unit_id = -1,
                room = { x = r.min.x, y = r.min.y, width = width,
                    height = height, extents = extents },
            },
        }
    end)
    if not ok_c then err = err or 'constructBuilding threw' end
    if not bld then
        r.zone_fail = (r.zone_fail or 0) + 1
        if r.zone_fail <= 3 or r.zone_fail % 20 == 0 then
            dfhack.println('[df-ai] zone creation failed for ' .. r.type
                .. ': ' .. tostring(err))
        end
        if r.zone_fail >= 10 then
            r.zone_gave_up = true
            self:_log('giving up zoning ' .. r.type .. ' room at '
                .. r.min.x .. ',' .. r.min.y .. ',' .. pos.z)
        end
        return nil, tostring(err)
    end
    r.zone_id = bld.id
    -- tomb zones: citizens allowed, pets not (C++ coffin burial_mode)
    if df.building_civzonest:is_instance(bld) and subtype == df.civzone_type.Tomb then
        pcall(function()
            bld.type_data.flags.no_pets = true
            bld.type_data.flags.no_citizens = false
        end)
    end
    self:_log('zoned ' .. r.type .. ' room at ' .. r.min.x .. ',' .. r.min.y
        .. ',' .. pos.z .. ' (bld ' .. bld.id .. ')')
    return bld
end

-- C++ Plan::set_owner — assign/release a room's owner (v50: zone
-- assigned_unit_id via dfhack.buildings.setOwner)
-- r3.9: "Kadol Nanirzefon, Peasant" for the assign logs (old-build log
-- parity). Best effort: falls back to the raw unit id.
function Plan:describe_unit(uid)
    local u = df.unit.find(uid)
    if not u then return 'unit ' .. tostring(uid) end
    local name = nil
    pcall(function()
        name = dfhack.units.getReadableName(u)
    end)
    if not name or name == '' then
        pcall(function()
            name = dfhack.units.getRaceNameById(u.race)
        end)
    end
    name = (name and name ~= '') and name or ('unit ' .. tostring(uid))
    local prof = ''
    pcall(function()
        local cap = dfhack.units.getProfessionName(u)
        if cap and cap ~= '' then prof = ', ' .. cap end
    end)
    return name .. prof
end

function Plan:set_owner(r, uid)
    r.owner = uid
    local zb = self:_ensure_room_zone(r)
    if not zb then return end
    local u = uid and uid >= 0 and df.unit.find(uid) or nil
    pcall(function() dfhack.buildings.setOwner(zb, u) end)
end

function Plan:getbedroom(unit_id)
    if not self.ai.population then return end
    local rooms = self.room_category['bedroom']
    if not rooms then return end
    -- C++ three-tier search: (1) already mine, (2) any dug unowned
    -- room, (3) dig a FRESH planned bedroom on demand — without tier 3
    -- migrants stayed homeless forever once pre-dug rooms ran out.
    for _, r in ipairs(rooms) do
        if r.owner == unit_id then
            self:wantdig(r,-1)
            return r
        end
    end
    for _, r in ipairs(rooms) do
        if r.owner < 0 and r.status ~= 'plan' then
            self:set_owner(r, unit_id)
            -- old-build log parity: "assign bedroom (owned by X, Y)"
            self:_log('assign bedroom (owned by ' .. self:describe_unit(unit_id) .. ')')
            if r.status == 'finished' then self:furnish_room(r) end
            return r
        end
    end
    for _, r in ipairs(rooms) do
        if r.owner < 0 and r.status == 'plan' and not r.queue_dig then
            self:wantdig(r, -1)
            self:set_owner(r, unit_id)
            self:_log('assign bedroom (owned by ' .. self:describe_unit(unit_id)
                .. ') (plan)')
            return r
        end
    end
    return nil
end

-- shared-furniture user count helper (must be declared before the
-- functions below use it as an upvalue)
local function count_users(o)
    local n = 0
    for _ in pairs(o.users or {}) do n = n + 1 end
    return n
end

-- C++ Plan::getcoffin — claim the next unused coffin of a cemetery
-- room that still has unclaimed has_users coffins, and dig that room.
-- Population::update_deads calls this once per NEEDED coffin after its
-- own census (3 + unburied - free - planned).
function Plan:getcoffin()
    if not self.ai.population then return end
    for _, r in ipairs(self.room_category['cemetery'] or {}) do
        local has_free = false
        for _, f in ipairs(r.layout) do
            if f.has_users and count_users(f) == 0 then
                has_free = true break
            end
        end
        if has_free then
            self:wantdig(r, -1)
            for _, f in ipairs(r.layout) do
                if f.type == 'coffin' and count_users(f) == 0 then
                    f.users = f.users or {}
                    f.users[-1] = true -- claimed (C++ inserts -1)
                    f.ignore = false
                    self:_log('claimed a coffin in the cemetery')
                    break
                end
            end
            if r.status == 'finished' then
                self:furnish_room(r)
            end
            return
        end
    end
end

-- Consume planned capacity before looking for another site. At most one
-- addition per day, including when a migration wave arrives all at once.
function Plan:expand_capacity(citizens)
    if not self.setup_done or not self.fort_entrance or not blueprint_module
        or not blueprint_module.extension or self:_tick_now() < (self.next_growth or 0) then return end
    self.next_growth = self:_tick_now()+1200
    local pop, seats = count_users({users=citizens}), 0
    for _,r in ipairs(self.room_category.dininghall or {}) do
        local chairs,tables = 0,0
        for _,f in ipairs(r.layout) do
            if f.type == 'chair' then chairs = chairs + (f.has_users or 0) end
            if f.type == 'table' then tables = tables + (f.has_users or 0) end
        end
        seats = seats + math.min(chairs,tables)
    end
    local requests = {}
    if #(self.room_category.bedroom or {}) < pop then table.insert(requests,{'bedroom',-1}) end
    if seats < pop then table.insert(requests,{'dininghall',-2}) end
    for _,subtype in ipairs{df.workshop_type.Still,df.workshop_type.Kitchen} do
        local required = math.ceil(pop/20)
        for _,r in ipairs(self.room_category.workshop or {}) do
            if r.workshop_type == subtype and required > 0 then
                self:wantdig(r,0)
                required = required-1
            end
        end
        if required > 0 then table.insert(requests,{'workshop',0,subtype}) end
    end
    if #requests == 0 then return end
    self.growth_kind = (self.growth_kind or 0)%#requests+1
    local kind,q,subtype = table.unpack(requests[self.growth_kind])
    local r = blueprint_module.extension(self,rooms_module,kind,subtype)
    if not r then return end
    table.insert(self.rooms,r)
    self.room_category[kind] = self.room_category[kind] or {}
    table.insert(self.room_category[kind],r)
    self:wantdig(r,q)
    self:_log('expanded for ' .. pop .. ' citizens: ' .. describe_room(r))
end

-- C++ Plan::getdiningroom — shared-furniture users: farm work rights +
-- one table + one chair per dwarf in the dining hall.
function Plan:getdiningroom(unit_id)
    if not self.ai.population then return end

    local seated = false
    for _, r in ipairs(self.room_category['dininghall'] or {}) do
        for _, f in ipairs(r.layout) do
            if f.users and f.users[unit_id] then seated = true end
        end
    end

    -- Keep the opening miners on underground access and food production.
    local farm_specs = {
        { 'food', false }, { 'cloth', false },
    }
    if self.past_initial_phase then
        farm_specs[3] = { 'food', true }
        farm_specs[4] = { 'cloth', true }
    end
    for _, spec in ipairs(farm_specs) do
        local plots = self.room_category['farmplot'] or {}
        local assigned = false
        for _, r in ipairs(plots) do
            if r.users and r.users[unit_id] and (r.farm_type or 'food') == spec[1]
                and r.outdoor == spec[2] then assigned = true break end
        end
        for _, r in ipairs(plots) do
            if assigned then break end
            if (r.farm_type or 'food') == spec[1]
                and r.outdoor == spec[2]
                and (not r.users or count_users(r) < (r.has_users or 1)) then
                self:wantdig(r, -3)
                r.users = r.users or {}
                r.users[unit_id] = true
                break
            end
        end
    end

    for _, r in ipairs(self.room_category['dininghall'] or {}) do
        if seated then return true end
        local free_table, free_chair
        for _, f in ipairs(r.layout) do
            if f.type == 'table' and f.has_users
                and (not f.users or count_users(f) < f.has_users) then
                free_table = f
            end
            if f.type == 'chair' and f.has_users
                and (not f.users or count_users(f) < f.has_users) then
                free_chair = f
            end
        end
        if free_table and free_chair then
            self:wantdig(r, -2)
            for _, f in ipairs { free_table, free_chair } do
                if f then
                    f.users = f.users or {}
                    f.users[unit_id] = true
                    f.ignore = false
                end
            end
            if r.status == 'finished' then
                self:furnish_room(r)
            end
            return true
        end
    end
end

-- C++ Plan::getsoldierbarrack — squad barracks + furniture users
-- (weapon_rack/armor_stand/bed/cabinet/chest/archery_target per dwarf)
function Plan:getsoldierbarrack(unit_id)
    if not self.ai.population then return nil end
    local u = df.unit.find(unit_id)
    if not u then return nil end
    local ok_s, squad_id = pcall(function() return u.military.squad_id end)
    if not ok_s or not squad_id or squad_id < 0 then return nil end

    local rooms = self.room_category['barracks']
    if not rooms then return nil end
    local r
    for _, rr in ipairs(rooms) do
        if rr.squad_id == squad_id then r = rr break end
    end
    if not r then
        for _, rr in ipairs(rooms) do
            if rr.squad_id < 0 then
                r = rr
                r.squad_id = squad_id
                self:wantdig(r, -2)
                self:_log('squad ' .. squad_id .. ' assigned a barracks')
                break
            end
        end
    end
    if not r then return nil end

    -- squad room use flags (C++ assign_barrack_squad: sleep+train+eq).
    -- r3.8: dfhack.military.updateRoomAssignments wires BOTH sides
    -- (zone.squad_room_info AND squad.rooms) — the manual write only
    -- did the zone side, so the game did not register the barracks.
    local zb = self:_ensure_room_zone(r)
    if zb then
        pcall(function()
            local flags = df.squad_use_flags:new()
            flags.sleep = true
            flags.train = true
            flags.indiv_eq = true
            flags.squad_eq = true
            dfhack.military.updateRoomAssignments(squad_id, zb.id, flags)
            flags:delete()
        end)
    end

    -- per-dwarf barracks furniture users
    local wanted = { 'weapon_rack', 'armor_stand', 'bed', 'cabinet',
        'chest', 'archery_target' }
    for _, wtype in ipairs(wanted) do
        local mine
        for _, f in ipairs(r.layout) do
            if f.type == wtype and f.users and f.users[unit_id] then
                mine = f break
            end
        end
        if not mine then
            for _, f in ipairs(r.layout) do
                if f.type == wtype and f.has_users
                    and (not f.users or count_users(f) < f.has_users) then
                    f.users = f.users or {}
                    f.users[unit_id] = true
                    f.ignore = false
                    break
                end
            end
        end
    end

    if r.status == 'finished' then
        self:furnish_room(r)
    end
    return r
end

-- C++ Plan::freesoldierbarrack — release a soldier's per-dwarf
-- barracks furniture users (the squad keeps the room).
function Plan:freesoldierbarrack(unit_id)
    for _, r in ipairs(self.room_category['barracks'] or {}) do
        for _, f in ipairs(r.layout or {}) do
            if f.users and f.users[unit_id] then
                f.users[unit_id] = nil
            end
        end
    end
end

-- C++ Plan:attribute_noblerooms — noble suites for position holders
-- (office/dining/bedroom/tomb per required_* of the position).
-- pos_by_uid (optional, from Population:check_noble_apartments) maps
-- unit id -> list of position objects; rooms only dig + gain
-- required_value for subtypes the noble's position actually requires
-- (C++ DIG_ROOM_IF gates).
function Plan:attribute_noblerooms(id_list, pos_by_uid)
    if not id_list or #id_list == 0 then return end
    local rooms = self.room_category['nobleroom']
    if not rooms then return end

    -- free suites owned by now-removed nobles (and drop their value
    -- requirement — C++ sets required_value = 0 on release)
    local keep = {}
    for _, uid in ipairs(id_list) do keep[uid] = true end
    for _, r in ipairs(rooms) do
        if r.owner >= 0 and not keep[r.owner] then
            r.required_value = 0
            self:set_owner(r, -1)
        end
    end

    for _, uid in ipairs(id_list) do
        local base
        for _, r in ipairs(rooms) do
            if r.owner == uid then base = r break end
        end
        if not base then
            for _, r in ipairs(rooms) do
                if r.owner < 0 then
                    base = r
                    self:set_owner(r, uid)
                    break
                end
            end
        end
        if base then
            -- claim the whole suite (same noblesuite number), but each
            -- room only digs when the position requires its subtype
            local positions = pos_by_uid and pos_by_uid[uid] or nil
            for _, r in ipairs(rooms) do
                if r.noblesuite == base.noblesuite and r.owner < 0 then
                    self:set_owner(r, uid)
                    local wanted = false
                    if positions then
                        local req_field = ({
                            tomb = 'required_tomb',
                            dining = 'required_dining',
                            bedroom = 'required_bedroom',
                            office = 'required_office',
                        })[r.nobleroom_type]
                        if req_field then
                            for _, pos in ipairs(positions) do
                                local ok_v, req = pcall(function()
                                    return pos[req_field] end)
                                if ok_v and req and req > 0 then
                                    wanted = true
                                    if req > (r.required_value or 0) then
                                        r.required_value = req
                                    end
                                end
                            end
                        end
                    else
                        -- no position info: claim + dig everything (the
                        -- pre-r3.10 behavior)
                        wanted = true
                    end
                    if wanted then
                        self:wantdig(r, -2)
                    end
                end
            end
        end
    end
end

-- C++ Plan::new_citizen — rooms for a fresh citizen: dining spot +
-- bedroom + jail cells for citizens/10.
function Plan:new_citizen(uid)
    self:add_task(TASK_TYPE.check_idle)
    local seated = self:getdiningroom(uid)
    local bedroom = self:getbedroom(uid)

    local pop = self.ai.population
    local required_jail_cells = pop and math.floor(pop:citizen_count() / 10) or 0
    if required_jail_cells > 0 then
        for _, r in ipairs(self.room_category['jail'] or {}) do
            if r.status ~= 'plan' then
                for _, f in ipairs(r.layout) do
                    if (f.type == 'cage' or f.type == 'restraint')
                        and required_jail_cells > 0 then
                        if f.ignore then
                            f.ignore = false
                            if r.status == 'finished' then
                                self:furnish_room(r)
                            end
                        end
                        required_jail_cells = required_jail_cells - 1
                    end
                end
            end
        end
    end
    return seated and bedroom ~= nil
end

-- C++ Plan::del_citizen — free the bedroom/dining spot of a lost dwarf
function Plan:del_citizen(uid)
    for _, r in ipairs(self.room_category['bedroom'] or {}) do
        if r.owner == uid then
            self:set_owner(r, -1)
        end
    end
    for _, r in ipairs(self.room_category['dininghall'] or {}) do
        for _, f in ipairs(r.layout) do
            if f.users and f.users[uid] then
                f.users[uid] = nil
            end
        end
    end
    for _, r in ipairs(self.room_category['farmplot'] or {}) do
        if r.users and r.users[uid] then
            r.users[uid] = nil
        end
    end
    for _, r in ipairs(self.room_category['barracks'] or {}) do
        for _, f in ipairs(r.layout) do
            if f.users and f.users[uid] then
                f.users[uid] = nil
            end
        end
    end
end

-- C++ room::low_grass — a pasture is exhausted when fewer than 20% of
-- its tiles still carry grass (GRASS_LIGHT / GRASS_DARK materials).
local function pasture_low_grass(r)
    local w = (r.max.x - r.min.x) + 1
    local h = (r.max.y - r.min.y) + 1
    local total = w * h
    if total <= 0 then return true end
    local grass = 0
    local TM = df.tiletype_material
    for dx = 0, w - 1 do
        for dy = 0, h - 1 do
            local ok, tt = pcall(dfhack.maps.getTileType,
                r.min.x + dx, r.min.y + dy, r.min.z)
            if ok and tt ~= nil then
                local okm, mat = pcall(function()
                    return df.tiletype.attrs[tt].material
                end)
                if okm and (mat == TM.GRASS_LIGHT or mat == TM.GRASS_DARK) then
                    grass = grass + 1
                end
            end
        end
    end
    return grass < math.floor(total / 5)
end

-- grazing pressure of a unit (C++: 11*11*1000/grazer; non-grazers are
-- effectively free — their grazer is 0 → pcall-guarded to a huge value)
local function grazing_pressure(unit)
    local ok, p = pcall(function()
        local race = df.creature_raw.find(unit.race)
        local caste = race and race.caste[unit.caste]
        local grazer = caste and caste.misc.grazer or 0
        if grazer <= 0 then return math.huge end
        return 11 * 11 * 1000 / grazer
    end)
    return ok and p or math.huge
end

local function unit_is_grazer(unit)
    local ok, p = pcall(function()
        local race = df.creature_raw.find(unit.race)
        local caste = race and race.caste[unit.caste]
        return caste and (caste.misc.grazer or 0) > 0 or false
    end)
    return ok and p or false
end

-- C++ Plan::getpasture — capacity-managed pasture assignment. Each
-- pasture holds grazing pressure < 1000 (a grazer 1000 animal costs
-- 121; ~8 large grazers per 11x11 pasture). Returns the zone building
-- or nil.
function Plan:getpasture(pet_id)
    local pet = df.unit.find(pet_id)
    if not pet then return nil end

    -- already assigned to one of OUR pastures? (keep it unless the
    -- grass ran out — then the pet is released to find a fresh field)
    local ok_r, cur_zone = pcall(function()
        local ref = dfhack.units.getGeneralRef(pet,
            df.general_ref_type.BUILDING_CIVZONE_ASSIGNED)
        return ref and ref:getBuilding() or nil
    end)
    if ok_r and cur_zone then
        for _, r in ipairs(self.room_category['pasture'] or {}) do
            if r.bld_id == cur_zone.id then
                if pasture_low_grass(r) then
                    r.users = r.users or {}
                    r.users[pet_id] = nil
                else
                    return cur_zone
                end
            end
        end
    end

    local pressure = grazing_pressure(pet)
    if pressure == math.huge then return nil end
    local limit = 1000 - pressure

    for _, r in ipairs(self.room_category['pasture'] or {}) do
        if r.status ~= 'plan' and not pasture_low_grass(r) then
            local sum = 0
            for uid in pairs(r.users or {}) do
                local u = df.unit.find(uid)
                if u then
                    sum = sum + grazing_pressure(u)
                end
            end
            if sum < limit then
                r.users = r.users or {}
                r.users[pet_id] = true
                if not r.bld_id or r.bld_id < 0 then
                    self:construct_room(r)
                end
                local bld = r.bld_id and self:_find_building(r.bld_id) or nil
                return bld
            end
        end
    end
    return nil
end

-- C++ Plan::freepasture
function Plan:freepasture(pet_id)
    for _, r in ipairs(self.room_category['pasture'] or {}) do
        if r.users and r.users[pet_id] then
            r.users[pet_id] = nil
        end
    end
end

-- C++ Plan::pastures_ready — true when every non-plan pasture has its
-- zone building; kicks off digging for still-planned pastures.
function Plan:pastures_ready()
    local any_dig = false
    for _, r in ipairs(self.room_category['pasture'] or {}) do
        if r.status ~= 'plan' then
            if not r.bld_id or r.bld_id < 0
                or not self:_find_building(r.bld_id) then
                return false
            end
        end
    end
    for _, r in ipairs(self.room_category['pasture'] or {}) do
        if r.status == 'plan' then
            r.queue = -4
            self:wantdig(r, -4)
            any_dig = true
        end
    end
    return not any_dig
end

-- ============================================================
-- Misc utilities
-- ============================================================

-- ============================================================
-- Ore / vein search (C++ plan.cpp Plan::start_ore_search + search_metal)
-- Priority rule 18 sets should_search_for_metal; from then on the plan
-- designates mineral tiles near the fort so smelters/forges have ore.
-- ============================================================
local ORE_SEARCH_CAP = 80
local ORE_SCAN_RADIUS = 32

local function tile_is_ore(tt)
    local ok, mat = pcall(function() return df.tiletype.attrs[tt].material end)
    if not ok or mat == nil then return false end
    local M = df.tiletype_material
    return M ~= nil and M.MINERAL ~= nil and mat == M.MINERAL
end

function Plan:search_metal()
    if not self.should_search_for_metal then return end
    local ent = self.fort_entrance
    if not ent or not ent.x then return end

    -- bounded cube per pass; a full 65x65x12 scan is too slow to run every
    -- update, so only one z-level slice is examined per call
    self.ore_found = self.ore_found or 0
    if self.ore_found >= ORE_SEARCH_CAP then return end
    local mw, mh = 0, 0
    pcall(function() mw, mh = dfhack.maps.getTileSize() end)
    if not mw or mw <= 0 then return end

    self.ore_slice = (self.ore_slice or 0) % 12
    local z = ent.z - 1 - self.ore_slice
    self.ore_slice = self.ore_slice + 1
    if z < 0 then return end

    local new = 0
    for dx = -ORE_SCAN_RADIUS, ORE_SCAN_RADIUS do
        for dy = -ORE_SCAN_RADIUS, ORE_SCAN_RADIUS do
            local x, y = ent.x + dx, ent.y + dy
            if x >= 0 and y >= 0 and x < mw and y < mh then
                local block = dfhack.maps.getTileBlock(x, y, z)
                if block then
                    local tt = nil
                    pcall(function() tt = block.tiletype[x % 16][y % 16] end)
                    if tt ~= nil and tile_is_ore(tt) then
                        local des = nil
                        pcall(function()
                            des = block.designation[x % 16][y % 16]
                        end)
                        if des and des.dig == df.tile_dig_designation.No then
                            des.dig = df.tile_dig_designation.Default
                            block.flags.designated = true
                            new = new + 1
                            self.ore_found = self.ore_found + 1
                            if self.ore_found >= ORE_SEARCH_CAP then
                                if new > 0 then
                                    dfhack.println('[df-ai:plan] ore search: '
                                        .. new .. ' ore tile(s) designated at z='
                                        .. z .. ' (' .. self.ore_found .. '/'
                                        .. ORE_SEARCH_CAP .. ')')
                                end
                                return
                            end
                        end
                    end
                end
            end
        end
    end
    if new > 0 then
        dfhack.println('[df-ai:plan] ore search: ' .. new
            .. ' ore tile(s) designated at z=' .. z
            .. ' (' .. self.ore_found .. '/' .. ORE_SEARCH_CAP .. ')')
    end
end

function Plan:categorize_all()
    self.room_category = self.room_category or {}
    for _, r in ipairs(self.rooms or {}) do
        local cat = self.room_category[r.type]
        if not cat then
            cat = {}
            self.room_category[r.type] = cat
        end
        local present = false
        for _, existing in ipairs(cat) do
            if existing == r then present = true break end
        end
        if not present then table.insert(cat, r) end
    end
end

function Plan:_find_room_at(x, y, z, exclude)
    local c = { x = x, y = y, z = z }
    for _, r in ipairs(self.rooms or {}) do
        if r ~= exclude and r.include and r:include(c) then return r end
    end
    for _, r in ipairs(self.corridors or {}) do
        if r ~= exclude and r.include and r:include(c) then return r end
    end
    return nil
end

-- Simplified C++ Plan::find_typed_corridor: bounded BFS through rock to an
-- existing corridor of the requested type. When the corridor is not
-- actually containing the tile, a new connector room is created from the
-- first reachable tile back toward the origin, matching the C++ shape.
function Plan:find_typed_corridor(room_type, origin, no_attach)
    if not compat or not compat.tile_in_rock then return nil end
    no_attach = no_attach or {}
    local queue = { { x = origin.x, y = origin.y, z = origin.z } }
    local source = {}
    local seen = {}
    seen[origin.x .. ',' .. origin.y .. ',' .. origin.z] = true
    local head = 1
    while head <= #queue do
        local cur = queue[head]
        head = head + 1
        local found = self:_find_room_at(cur.x, cur.y, cur.z)
        if found and not no_attach[found] then
            if found.type == 'corridor' and found.corridor_type == room_type then
                if found:include(origin) then return found end
                local touches = false
                for _, d in ipairs({ { -1, 0, 0 }, { 1, 0, 0 }, { 0, -1, 0 }, { 0, 1, 0 } }) do
                    if found:include({ x = cur.x + d[1], y = cur.y + d[2], z = cur.z }) then
                        touches = true
                        break
                    end
                end
                if touches then
                    local prev = source[cur.x .. ',' .. cur.y .. ',' .. cur.z] or cur
                    local first = cur
                    local last = prev
                    while prev ~= first and source[prev.x .. ',' .. prev.y .. ',' .. prev.z] do
                        last = prev
                        prev = source[last.x .. ',' .. last.y .. ',' .. last.z]
                    end
                    local connector = rooms_module.room.new('corridor',
                        { x = math.min(first.x, last.x), y = math.min(first.y, last.y), z = math.min(first.z, last.z) },
                        { x = math.max(first.x, last.x), y = math.max(first.y, last.y), z = math.max(first.z, last.z) },
                        { corridor_type = room_type })
                    connector.accesspath = { found }
                    table.insert(self.corridors, connector)
                    return connector
                end
            end
        else
            for _, d in ipairs({ { -1, 0, 0 }, { 1, 0, 0 }, { 0, -1, 0 }, { 0, 1, 0 }, { 0, 0, -1 }, { 0, 0, 1 } }) do
                local nx, ny, nz = cur.x + d[1], cur.y + d[2], cur.z + d[3]
                local key = nx .. ',' .. ny .. ',' .. nz
                if not seen[key] and compat.tile_in_rock(nx, ny, nz, self.allow_ice) then
                    seen[key] = true
                    source[key] = cur
                    queue[#queue + 1] = { x = nx, y = ny, z = nz }
                end
            end
        end
        if #queue > 30000 then break end
    end
    return nil
end

-- C++ Plan::setup_blueprint_caverns, made resumable: the priority action
-- may scan a bounded slice per evaluation instead of freezing for a
-- whole-map search. Returns true only when a new outpost was created.
function Plan:setup_blueprint_caverns()
    if not self.setup_done or not compat or not rooms_module then return false end
    local mw, mh, mz = 0, 0, 0
    local ok_size = pcall(function() mw, mh, mz = dfhack.maps.getTileSize() end)
    if not ok_size or not mw or mw <= 0 or not mh or mh <= 0 or not mz or mz <= 0 then return false end
    if self.cavern_max_level == nil or self.cavern_max_level < 0 then
        self.cavern_max_level = mz - 1
    end
    local scan = self.cavern_scan
    if not scan then
        scan = { z = self.cavern_max_level, x = 0, y = 0 }
        self.cavern_scan = scan
    end
    local wall, target
    local budget = 4000
    while budget > 0 and scan.z > 0 and not wall do
        local x, y, z = scan.x, scan.y, scan.z
        if compat.tile_in_rock(x, y, z, self.allow_ice) then
            local candidate = compat.spiral_search({ x = x, y = y, z = z }, 2, 2, function(t)
                return compat.tile_cavern_floor(t.x, t.y, t.z)
                    and compat.tile_undiscovered_cavern(t.x, t.y, t.z)
            end)
            if candidate then
                wall = { x = x, y = y, z = z }
                target = candidate
            end
        end
        budget = budget - 1
        scan.y = scan.y + 1
        if scan.y >= mh then
            scan.y = 0
            scan.x = scan.x + 1
            if scan.x >= mw then
                scan.x = 0
                scan.z = scan.z - 1
                self.cavern_max_level = scan.z
            end
        end
    end
    if not wall then
        self.cavern_max_level = scan.z
        return false
    end
    local dup = false
    for _, r in ipairs(self.rooms or {}) do
        if r.type == 'outpost' and r.outpost_type == 'cavern'
            and r.min and r.min.x == target.x and r.min.y == target.y and r.min.z == target.z then
            dup = true
            break
        end
    end
    if dup then return false end
    local function coord(c) return { x = c.x, y = c.y, z = c.z } end
    local outpost = rooms_module.room.new('outpost', coord(target), coord(target), { outpost_type = 'cavern' })
    local no_attach = {}
    if wall.x ~= target.x then
        local cor = rooms_module.room.new('corridor',
            { x = wall.x, y = wall.y, z = wall.z },
            { x = target.x, y = wall.y, z = wall.z },
            { corridor_type = 'outpost' })
        table.insert(self.corridors, cor)
        no_attach[cor] = true
        table.insert(outpost.accesspath, cor)
    end
    if wall.y ~= target.y then
        local cor = rooms_module.room.new('corridor',
            { x = target.x, y = wall.y, z = wall.z },
            { x = target.x, y = target.y, z = wall.z },
            { corridor_type = 'outpost' })
        table.insert(self.corridors, cor)
        no_attach[cor] = true
        table.insert(outpost.accesspath, cor)
    end
    table.insert(self.rooms, outpost)
    self:categorize_all()
    local up = self:find_typed_corridor('outpost', wall, no_attach)
    if not up then
        self:_log('cavern outpost: no existing outpost corridor reachable from ('
            .. wall.x .. ',' .. wall.y .. ',' .. wall.z .. ')')
        return false
    end
    table.insert(outpost.accesspath, up)
    self:categorize_all()
    self:_log('cavern outpost created at (' .. target.x .. ',' .. target.y .. ',' .. target.z .. ')')
    return true
end

function Plan:dig_tile(x, y, z, dig_type)
    local dt = dig_type or df.tile_dig_designation.Default
    local block = dfhack.maps.getTileBlock(x, y, z)
    if block then
        local des = block.designation[x % 16][y % 16]
        if des and des.dig == df.tile_dig_designation.No then
            des.dig = dt
            block.flags.designated = true
        end
    end
end

function Plan:find_building(bld)
    for _, r in ipairs(self.rooms) do
        if r.bld_id >= 0 then
            local rb = r:dfbuilding()
            if rb == bld then
                return r, nil
            end
        end
        for _, f in ipairs(r.layout) do
            if f.bld_id >= 0 then
                local fb = df.building.find(f.bld_id)
                if fb == bld then
                    return r, f
                end
            end
        end
    end
    return nil, nil
end

-- ============================================================
-- Status
-- ============================================================

function Plan:status()
    local parts = {}
    local room_counts = {}
    for _, r in ipairs(self.rooms) do
        room_counts[r.type] = (room_counts[r.type] or 0) + 1
    end
    for t, c in pairs(room_counts) do
        table.insert(parts, '  ' .. t .. ': ' .. c)
    end
    table.insert(parts, '  Tasks: ' .. #self.tasks_generic .. ' generic, ' .. #self.tasks_furniture .. ' furniture')
    table.insert(parts, '  Priority rules: ' .. #self.priority_rules
        .. (self.plan_config and self.plan_config.priorities
            and (' (' .. #self.plan_config.priorities .. ' loaded)') or ''))
    local working_rules = {}
    for _, rule in ipairs(self.priority_rules) do
        if rule.working then table.insert(working_rules, rule.name) end
    end
    if #working_rules > 0 then
        table.insert(parts, '  Rules in progress: ' .. table.concat(working_rules, ', '))
    end
    if self.builder and not self.builder.done then
        table.insert(parts, '  Placement: ' .. self.builder.status)
    end
    table.insert(parts, '  Past initial phase: ' .. tostring(self.past_initial_phase))
    table.insert(parts, '  Unsupported tasks: ' .. #self.unsupported_tasks)
    table.insert(parts, '  Setup done: ' .. tostring(self.setup_done))
    table.insert(parts, '  Fort entrance: ' .. tostring(self.fort_entrance))
    return table.concat(parts, '\n')
end

return Plan
