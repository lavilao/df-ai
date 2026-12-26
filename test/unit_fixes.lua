-- unit_fixes.lua — targeted unit tests for the r3.3 fixes
--
-- Runs with PLAIN lua5.3 (same Lua as DFHack 53.16-r3). Complements
-- ci_smoke.lua: instead of only LOADING modules, it CALLS the fixed
-- functions under typed mocks that reproduce DFHack Lua's harshest
-- behavior — reading or writing a struct field that does not exist
-- THROWS (that is what killed AI startup via plotinfo.embark_pos).
--
-- Covered:
--   1. Plan:find_fort_entrance  — odd map sizes (integer coords), tree
--      canopy skipped, no plotinfo.embark_pos anywhere; WAGON anchor and
--      citizen centroid fallback (r3.4); getTileSize 3-value semantics
--   2. AI:watch_announcements   — 53.16 report layout (no flags.danger),
--      no history replay, danger detection by type
--   3. Embark:handle_title      — title screen state machine: Continue /
--      Start / NewWorld, list pages, struct-throw survival
--   4. click_frac               — coordinate scaling 160x66 -> 170x64
--   5. Plan setup retry         — setup_done only on success, capped retries
--   6. Stocks                   — phase-isolated update, plant_raw_flags
--      WITHOUT EDIBLE_RAW (BitArray read must not throw)
--   7. Camera                   — 3-value getPosition, revealInDwarfmodeMap
--      with cursor fallback
--   8. Population + compat      — prisoner/criminal bits gone, assignments
--      flattened from assignments_by_type (e.assignments throws)
--
-- Usage: lua5.3 test/unit_fixes.lua   (from the repository root)

local SCRIPTS = 'hack/scripts'
local failures = 0

local function check(cond, msg)
    if cond then
        print('OK   ' .. msg)
    else
        failures = failures + 1
        print('FAIL ' .. msg)
    end
end

-- ============================================================
-- Mock environment
-- ============================================================

local keys_sent = {}      -- gui.simulateInput recorder
local mouse_pos = {}      -- last gps.mouse_x/y
local cur_screen_mock = nil
local recorded_blocks = {} -- coords passed to getTileBlock

local function make_struct(backing, missing)
    missing = missing or {}
    local proxy = {}
    setmetatable(proxy, {
        __index = function(_, k)
            if missing[k] then
                error('Cannot read field ' .. k .. ': not found.', 2)
            end
            return backing[k]
        end,
        __newindex = function(_, k, v)
            if missing[k] then
                error('Cannot write field ' .. k .. ': not found.', 2)
            end
            backing[k] = v
        end,
    })
    return proxy
end

-- DFHack vector mock: 0-based indexing AND 0-based ipairs (verified live
-- on DF 53.16-r3: `for i,v in ipairs(vec)` starts at i=0). Lua 5.3 honors
-- the __ipairs metamethod, exactly like DFHack's embedded 5.3.6.
local function dfvec(items)
    local n = #items
    local store = {}
    for i, v in ipairs(items) do store[i - 1] = v end
    local proxy = {}
    setmetatable(proxy, {
        __index = function(_, k)
            if type(k) == 'number' then return store[k] end
            return nil
        end,
        __len = function() return n end,
        __ipairs = function()
            local i = -1
            return function()
                i = i + 1
                if i < n then return i, store[i] end
                return nil
            end
        end,
    })
    return proxy
end

-- df: auto-vivifying for everything not explicitly mocked below (modules
-- reference many enums at load time; a plain table would crash on them),
-- with REAL tables assigned on top for the behavior under test.
local function generic(name)
    local t = {}
    setmetatable(t, {
        __index = function(self, k)
            local v = generic(name .. '.' .. tostring(k))
            rawset(self, k, v)
            return v
        end,
        __newindex = function(self, k, v)
            rawset(self, k, v)
        end,
        __call = function() return nil end,
        __tostring = function() return '<mock:' .. name .. '>' end,
    })
    return t
end

local df_mock = generic('df')

df_mock.gps = make_struct({ dimx = 160, dimy = 66, mouse_x = 0, mouse_y = 0 })
df_mock.viewscreen_titlest = { is_instance = function(_, s) return false end }
df_mock.viewscreen_new_regionst = { is_instance = function(_, s) return false end }
df_mock.viewscreen_choose_game_typest = { is_instance = function(_, s) return false end }
df_mock.viewscreen_choose_start_sitest = { is_instance = function(_, s) return false end }
df_mock.viewscreen_setupdwarfgamest = { is_instance = function(_, s) return false end }
df_mock.viewscreen_dwarfmodest = { is_instance = function(_, s) return false end }

df_mock.tiletype_shape = {
    NONE = -1, EMPTY = 0, FLOOR = 1, WALL = 2, RAMP = 3, STAIR_UP = 4,
    STAIR_DOWN = 5, STAIR_UPDOWN = 6, BROOK_TOP = 7, TREE = 8,
    FORTIFICATION = 12, PEBBLES = 13, BOULDER = 14, SAPLING = 15, SHRUB = 16,
}
-- tile value == shape value for simplicity
df_mock.tiletype = {
    attrs = setmetatable({}, { __index = function(_, t) return { shape = t } end }),
}

df_mock.announcement_type = {
    Siege = 1, Ambush = 2, Migrant = 3, CombatAttack = 4, StruckVein = 5,
}
df_mock.title_mode_type = {
    NONE = -1, MAIN_MENU = 0, CONTINUE_INACTIVE = 1,
    CONTINUE_ACTIVE_WORLD = 2, CONTINUE_ACTIVE = 3, ABOUT = 4,
}
df_mock.main_choice_type = {
    NONE = -1, Continue = 0, Start = 1, NewWorld = 2,
    TestingArena = 3, Mods = 4, Settings = 5, AboutDF = 6, Quit = 7,
}
df_mock.help_context_type = { [1] = 'POPUP_A', [2] = 'POPUP_B', [3] = 'OTHER_X' }
df_mock.game_type = { DWARF_MAIN = 0, ADVENTURE_MAIN = 1 }

df_mock.tile_dig_designation = {
    No = 0, Default = 1, Channel = 2, UpDownStair = 3, DownStair = 4,
    UpStair = 5, Ramp = 6,
}
df_mock.tiletype_shape.OPEN_SPACE = 10
df_mock.tiletype_shape.RAMP_TOP = 11

local dfhack_mock = {}
dfhack_mock.println = function(...) end
dfhack_mock.printerr = function(...) end
dfhack_mock.run_command = function() end
dfhack_mock.isMapLoaded = function() return false end
dfhack_mock.onStateChange = {}
dfhack_mock.timeout = function() end
dfhack_mock.gui = {
    getCurViewscreen = function() return cur_screen_mock end,
    getCurFocus = function() return 'title' end,
    -- revealInDwarfmodeMap is assigned per-test (recorder or nil)
}
dfhack_mock.maps = {
    -- Faithful to 53.16: there is NO getMapSize. getTileSize returns
    -- x, y, z as THREE separate values (verified against the live binary).
    getTileSize = function()
        local ms = dfhack_mock.__map_size
        return ms.x, ms.y, ms.z
    end,
    getTileBlock = function(x, y, z)
        recorded_blocks[#recorded_blocks + 1] = { x = x, y = y, z = z }
        local tile = dfhack_mock.__tile_for_z[z] or 0
        return {
            tiletype = setmetatable({}, { __index = function()
                return setmetatable({}, { __index = function() return tile end })
            end }),
        }
    end,
}
-- Faithful to 53.16: getPosition returns x, y, z as THREE values (NOT a
-- table — the r3.3 camera bug indexed the first number).
dfhack_mock.units = {
    isCitizen = function(u) return u.citizen == true end,
    isAlive = function(u) return u.alive ~= false end,
    isOwnCiv = function(u) return u.own_civ == true end,
    getPosition = function(u)
        if not u.pos then return nil end
        return u.pos.x, u.pos.y, u.pos.z
    end,
}
-- items API used by compat.subtype_by_id (raw subtype resolution);
-- 0 subtypes -> resolver returns -1 (safe "no subtype" default).
dfhack_mock.items = {
    getSubtypeCount = function(item_type) return 0 end,
    getSubtypeDef = function(item_type, i) return nil end,
}
dfhack_mock.matinfo = {
    decode = function(item) return nil end,
    find = function(token) return nil end,
}
dfhack_mock.run_script_with_env = function(env, name, opts)
    if opts and opts.module then
        local chunk, err = loadfile(SCRIPTS .. '/' .. name .. '.lua')
        if not chunk then error('cannot load ' .. name .. ': ' .. tostring(err)) end
        moduleMode = true
        local ok, result = pcall(chunk)
        moduleMode = nil
        if not ok then error('load ' .. name .. ' failed: ' .. tostring(result)) end
        return result
    end
    return nil
end

_G.df = df_mock
_G.dfhack = dfhack_mock

package.loaded['gui'] = {
    simulateInput = function(scr, ...)
        local ev = { ... }
        keys_sent[#keys_sent + 1] = ev[1]
        return true
    end,
}
package.loaded['utils'] = {}
package.loaded['repeat-util'] = { scheduleEvery = function() end, cancel = function() end }
package.loaded['json'] = {
    decode_file = function() return nil end,
    encode_file = function() return true end,
    decode = function() return nil end,
    encode = function() return '' end,
}

-- df.global (assignments after mock setup)
df_mock.global = {
    gps = df_mock.gps,
    world = nil,
    game = { main_interface = { help = { open = false } } },
    plotinfo = make_struct({
        tutorial_seen = { insert = function() end },
        tutorial_hide = { insert = function() end },
    }, { embark_pos = true }), -- plotinfo.embark_pos MUST throw if touched
    pause_state = true,
}

-- ============================================================
-- 1. Plan:find_fort_entrance
-- ============================================================
print('--- Plan:find_fort_entrance ---')
do
    local ok_plan, Plan = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/plan', { module = true })
    check(ok_plan, 'plan module loads')
    local p = Plan.new({ config = {} })

    check(dfhack_mock.maps.getMapSize == nil,
        'sanity: mock has NO getMapSize (53.16 does not have it — the r3.3 plan bug)')

    -- odd map: 97 x 99 x 5; z=4 EMPTY, z=3 TREE canopy, z=2 FLOOR
    df_mock.global.world = nil
    dfhack_mock.__map_size = { x = 97, y = 99, z = 5 }
    dfhack_mock.__tile_for_z = { [4] = 0, [3] = 8, [2] = 1 }

    recorded_blocks = {}
    local entrance = p:find_fort_entrance()
    check(entrance ~= nil, 'find_fort_entrance returns a position')
    check(entrance and entrance.x == 48 and entrance.y == 49,
        'integer map center on odd map (48,49), got '
        .. tostring(entrance and entrance.x) .. ',' .. tostring(entrance and entrance.y))
    check(entrance and entrance.z == 2,
        'skips air + tree canopy, lands on surface floor (z=2), got z='
        .. tostring(entrance and entrance.z))
    local all_int = true
    for _, b in ipairs(recorded_blocks) do
        if math.floor(b.x) ~= b.x or math.floor(b.y) ~= b.y then all_int = false end
    end
    check(all_int, 'all tile lookups used integer coordinates')
    check(not pcall(function() return df_mock.global.plotinfo.embark_pos end),
        'sanity: mock really throws on plotinfo.embark_pos (the r3.2 crash)')

    -- no ground anywhere: falls back to top of map instead of nil
    dfhack_mock.__tile_for_z = { [4] = 8, [3] = 8, [2] = 8, [1] = 8, [0] = 8 }
    entrance = p:find_fort_entrance()
    check(entrance ~= nil and entrance.z == 4, 'all-trees map falls back to z=top')

    -- title screen: getTileSize returns 0,0,0 -> nil (0 is truthy in Lua!)
    dfhack_mock.__map_size = { x = 0, y = 0, z = 0 }
    entrance = p:find_fort_entrance()
    check(entrance == nil, 'zero-size map (title screen) returns nil')
    dfhack_mock.__map_size = { x = 97, y = 99, z = 5 }

    -- the embark WAGON anchors the fort entrance (what the game places
    -- at every new embark — the original df-ai behavior)
    dfhack_mock.__tile_for_z = { [4] = 0, [3] = 0, [2] = 1 }
    df_mock.global.world = {
        buildings = {
            all = dfvec({
                { x1 = 0, x2 = 2, y1 = 0, y2 = 2, z = 2 }, -- not a wagon
                { x1 = 10, x2 = 12, y1 = 20, y2 = 22, z = 2, wagon = true },
            }),
        },
        units = { all = dfvec({ { id = 1, citizen = true, pos = { x = 50, y = 60, z = 2 } } }) },
    }
    df_mock.building_wagonst = {
        is_instance = function(_, b) return b.wagon == true end,
    }
    entrance = p:find_fort_entrance()
    check(entrance and entrance.x == 11 and entrance.y == 21 and entrance.z == 2,
        'embark wagon anchors the entrance (11,21,2), got '
        .. tostring(entrance and entrance.x) .. ',' .. tostring(entrance and entrance.y)
        .. ',' .. tostring(entrance and entrance.z))

    -- no wagon -> citizen centroid (reclaims, wagon deconstructed)
    df_mock.global.world.buildings.all = dfvec({})
    entrance = p:find_fort_entrance()
    check(entrance and entrance.x == 50 and entrance.y == 60 and entrance.z == 2,
        'no wagon: citizen centroid anchors the entrance (50,60,2), got '
        .. tostring(entrance and entrance.x) .. ',' .. tostring(entrance and entrance.y)
        .. ',' .. tostring(entrance and entrance.z))
end

-- ============================================================
-- 2. AI:watch_announcements (53.16 report layout)
-- ============================================================
print('--- AI:watch_announcements ---')
do
    local ok_ai, AI = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai', { module = true })
    check(ok_ai, 'df-ai main module loads')
    local ai = AI:new()
    ai:init()

    local tagged = 0
    ai.tag_enemies = function() tagged = tagged + 1 end

    -- history: Siege id=10 already in the list, next id = 11 -> must NOT trigger
    local anns = dfvec({ { id = 10, type = 1 }, { id = 9, type = 3 } })
    df_mock.global.world = {
        status = {
            announcements = anns,
            next_report_id = 11,
        },
    }
    ai:watch_announcements()
    check(tagged == 0, 'existing history does not re-trigger tag_enemies')
    check(ai.last_report_id == 10, 'last_report_id initialized to newest seen id')

    -- new danger report arrives (append via a fresh 0-based vector)
    anns = dfvec({ { id = 10, type = 1 }, { id = 9, type = 3 }, { id = 11, type = 1 } })
    df_mock.global.world.status.announcements = anns
    ai:watch_announcements()
    check(tagged == 1, 'new Siege report triggers tag_enemies exactly once')

    -- new harmless report
    anns = dfvec({ { id = 10, type = 1 }, { id = 9, type = 3 }, { id = 11, type = 1 }, { id = 12, type = 3 } })
    df_mock.global.world.status.announcements = anns
    ai:watch_announcements()
    check(tagged == 1, 'harmless report does not trigger tag_enemies')

    -- reports WITHOUT flags field at all (53.16 danger detection must not
    -- read flags.danger — that field does not exist and would throw)
    local ok_w = pcall(function() ai:watch_announcements() end)
    check(ok_w, 'watch_announcements never throws on the 53.16 report layout')
end

-- ============================================================
-- 3. Embark:handle_title (title state machine)
-- ============================================================
print('--- Embark:handle_title ---')
do
    local ok_emb, Embark = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/embark', { module = true })
    check(ok_emb, 'embark module loads')

    local function fresh_embark(config)
        local e = Embark.new({ config = config or {
            random_embark = true, embark_continue_fort = true,
        } })
        -- route screen dispatch straight to the title handler
        df_mock.viewscreen_titlest.is_instance = function(_, s) return s == cur_screen_mock end
        return e
    end

    local function title_screen(backing, missing)
        local scr = make_struct(backing, missing)
        cur_screen_mock = scr
        return scr, backing
    end

    -- 3a. MAIN_MENU + fort saves -> Continue highlighted + SELECT
    keys_sent = {}
    local e = fresh_embark()
    local _, backing = title_screen({
        mode = 0,
        menu_line_id = dfvec({ 0, 2, 3, 5, 7 }), -- Continue, NewWorld, Arena, Settings, Quit
        savegame_header_game = dfvec({ { id = 1 } }),
        savegame_header_world = dfvec({ { id = 1 } }),
        selected = -1,
    }, { savegame_header = true }) -- unsuffixed vector missing -> must throw, must survive
    local ok_t = pcall(function() e:on_viewscreen() end)
    check(ok_t, 'handle_title survives struct-throw on missing savegame_header')
    check(backing.selected == 0, 'Continue item highlighted (selected=0, 0-based vector)')
    check(df_mock.gps.mouse_x == 79 and df_mock.gps.mouse_y == 36,
        'Continue (item 0) clicked inside the measured button band (79,36), got '
        .. df_mock.gps.mouse_x .. ',' .. df_mock.gps.mouse_y)
    check(keys_sent[#keys_sent] == 'SELECT', 'SELECT sent for Continue (backup channel)')

    -- 3b. MAIN_MENU, no forts, worlds exist, continue disabled -> Start
    keys_sent = {}
    e = fresh_embark({ random_embark = true, embark_continue_fort = false })
    _, backing = title_screen({
        mode = 0,
        menu_line_id = dfvec({ 1, 2, 3, 5, 7 }), -- Start, NewWorld, Arena, Settings, Quit
        savegame_header_world = dfvec({ { id = 1 } }),
        selected = -1,
    })
    pcall(function() e:on_viewscreen() end)
    check(backing.selected == 0, 'Start item highlighted when continue disabled')

    -- 3c. MAIN_MENU, nothing -> NewWorld
    keys_sent = {}
    e = fresh_embark()
    _, backing = title_screen({
        mode = 0,
        menu_line_id = dfvec({ 2, 3, 5, 7 }), -- NewWorld, Arena, Settings, Quit
        selected = -1,
    })
    pcall(function() e:on_viewscreen() end)
    check(backing.selected == 0, 'NewWorld item highlighted with no saves')
    check(df_mock.gps.mouse_x == 79 and df_mock.gps.mouse_y == 36,
        'NewWorld (item 0) clicked inside the measured button band (79,36), got '
        .. df_mock.gps.mouse_x .. ',' .. df_mock.gps.mouse_y)

    -- 3d. CONTINUE_ACTIVE save list -> row 0 selected + SELECT
    keys_sent = {}
    e = fresh_embark()
    _, backing = title_screen({
        mode = 3, -- CONTINUE_ACTIVE
        savegame_header_game = dfvec({ { id = 1 } }),
        selected = -1,
        selected_r = -1,
    })
    pcall(function() e:on_viewscreen() end)
    check(backing.selected == 0 and backing.selected_r == 0,
        'save list: first row selected (selected/selected_r = 0)')
    check(df_mock.gps.mouse_x == 79,
        'save list click uses the center column (x=79), got '
        .. df_mock.gps.mouse_x)
    local has_select = false
    for _, k in ipairs(keys_sent) do if k == 'SELECT' then has_select = true end end
    check(has_select, 'SELECT sent on save list (backup channel)')

    -- 3e. saw Continue on the menu (goal cached), then landed on the
    -- Start world list -> back out to the main menu
    keys_sent = {}
    e = fresh_embark()
    title_screen({
        mode = 0,
        menu_line_id = dfvec({ 0, 2, 3, 5, 7 }), -- Continue present
        savegame_header_game = dfvec({ { id = 1 } }),
        selected = -1,
    })
    pcall(function() e:on_viewscreen() end)
    check(e.want_continue == true, 'continue goal cached from the main menu')
    title_screen({
        mode = 1, -- CONTINUE_INACTIVE (Start world list)
        selected = 0,
    })
    pcall(function() e:on_viewscreen() end)
    check(keys_sent[#keys_sent] == 'LEAVESCREEN', 'wrong list page: LEAVESCREEN back to menu')

    -- 3f. retries stop after the cap without crashing
    local e2 = fresh_embark()
    local _, b2 = title_screen({
        mode = 0,
        menu_line_id = dfvec({ 0, 2 }),
        savegame_header_game = dfvec({ { id = 1 } }),
        selected = -1,
    })
    local crashed = false
    for i = 1, 15 do
        local ok = pcall(function() e2:on_viewscreen() end)
        if not ok then crashed = true end
    end
    check(not crashed, '15 consecutive handle_title polls do not crash')
    check(b2.selected == 0, 'selection kept stable across retries')
end

-- ============================================================
-- 4. click_frac scaling (160x66 reference -> 170x64 user grid)
-- ============================================================
print('--- click_frac scaling ---')
do
    local ok_emb2, Embark2 = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/embark', { module = true })
    check(ok_emb2, 'embark module reloads for click test')
    -- reach the local click_frac through the module's public surface:
    -- Embark:select_site is not needed; instead verify through gps writes
    -- made by a handled quick-start dialog click on the site screen.
    local e = Embark2.new({ config = { random_embark = true } })
    df_mock.viewscreen_titlest.is_instance = function() return false end
    df_mock.viewscreen_choose_start_sitest.is_instance = function(_, s) return s == cur_screen_mock end

    -- site screen in quick mode with the tutorial dialog open
    df_mock.global.game.main_interface.help.open = true
    cur_screen_mock = make_struct({}, {})
    df_mock.gps.dimx = 170
    df_mock.gps.dimy = 64
    keys_sent = {}
    pcall(function() e:on_viewscreen() end)
    check(df_mock.gps.mouse_x == 98 and df_mock.gps.mouse_y == 36,
        'quick-start click scales to 170x64 (98,36), got '
        .. df_mock.gps.mouse_x .. ',' .. df_mock.gps.mouse_y)
    check(keys_sent[#keys_sent] == '_MOUSE_L', 'mouse click injected')

    -- reference grid reproduces the original 92,37 measurement
    df_mock.global.game.main_interface.help.open = true
    local e3 = Embark2.new({ config = { random_embark = true } })
    df_mock.gps.dimx = 160
    df_mock.gps.dimy = 66
    pcall(function() e3:on_viewscreen() end)
    check(df_mock.gps.mouse_x == 92 and df_mock.gps.mouse_y == 37,
        'reference 160x66 grid reproduces the measured (92,37), got '
        .. df_mock.gps.mouse_x .. ',' .. df_mock.gps.mouse_y)
end

-- ============================================================
-- 5. Plan setup retry (setup_done must depend on success)
-- ============================================================
print('--- Plan setup retry ---')
do
    local ok_plan2, Plan2 = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/plan', { module = true })
    check(ok_plan2, 'plan module reloads for retry test')

    -- failing setup (no plan_config): setup_done must STAY false
    local p = Plan2.new({ config = {} })
    p.plan_config = nil
    p:startup()
    check(p.setup_done == false, 'failed setup does not set setup_done')
    check((p.setup_attempts or 0) == 1, 'failed setup counted attempt 1')

    -- update retries, then DEGRADED mode (r3.15): placement failure must
    -- not leave setup_done=false forever, because that silences the whole
    -- plan pipeline. After 10 failed attempts the AI stays functional and
    -- retries the layout later with backoff.
    p.plan_setup = function() return false end
    local ok_all = true
    for _ = 1, 20 do
        if not pcall(function() p:update() end) then ok_all = false end
    end
    check(ok_all, '20 plan updates with a failing setup never crash')
    check(p.degraded == true,
        'failed placement enters degraded setup instead of dying silently')
    check(p.setup_done == true,
        'degraded setup keeps setup_done true so stocks/population persist')
    local degraded_check, degraded_idle = false, false
    for _, t in ipairs(p.tasks_generic) do
        if t.type == 'check_rooms' then degraded_check = true end
        if t.type == 'check_idle' then degraded_idle = true end
    end
    check(degraded_check and degraded_idle,
        'degraded setup still queues the persistent plan tasks')

    -- r3.7: setup is ASYNC. plan_setup() starts a resumable placement
    -- builder; setup_done + the check_rooms/check_idle tasks appear
    -- only when the builder completes (Plan:_finish_setup).
    local q = Plan2.new({ config = {} })
    q.plan_setup = function() return true end
    q:startup()
    check(q.builder_started == true, 'successful setup starts the builder')
    check(q.setup_done == false, 'setup_done waits for builder completion')
    -- simulate the builder finishing on the next step_builder call
    -- (r3.8: Plan:update no longer steps the builder — the dedicated
    -- time-budgeted driver Plan:step_builder does)
    q.builder = {
        done = false,
        step_ms = function(self) self.done = true end,
        result = function(self)
            local rm = { type = 'corridor', min = {x=0,y=0,z=0}, max = {x=1,y=1,z=0},
                layout = {}, accesspath = {}, owner = -1, squad_id = -1, queue = 0,
                status = 'plan', pos = function() return {x=0,y=0,z=0} end,
                distance_to = function() return 0 end }
            return true, { rm }, { rm }, rm, { placed = 1, tries = 1 }
        end,
    }
    q:update()
    check(q.setup_done == false, 'plan update does NOT step the builder (r3.8)')
    q:step_builder()
    check(q.setup_done == true, 'builder completion sets setup_done')
    local has_check, has_idle = false, false
    for _, t in ipairs(q.tasks_generic) do
        if t.type == 'check_rooms' then has_check = true end
        if t.type == 'check_idle' then has_idle = true end
    end
    check(has_check, 'check_rooms task queued after successful setup')
    check(has_idle, 'check_idle task queued (persistent, C++ parity)')
end

-- ============================================================
-- 6. Stocks: phase-isolated update + 53.16 plant flags
-- ============================================================
print('--- Stocks: update isolation + farm plant flags ---')
do
    -- faithful 53.16 plant_raw_flags: NO EDIBLE_RAW / EDIBLE_COOKED
    df_mock.plant_raw_flags = {
        SEED = 5, SPRING = 0, SUMMER = 1, AUTUMN = 2, WINTER = 3,
        GRASS = 79, TREE = 78, DRINK = 7, MILL = 13,
    }
    local ok_st, Stocks = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/stocks', { module = true })
    check(ok_st, 'stocks module loads with 53.16 plant flags')

    local s = Stocks.new({})
    local ran = {}
    s.count_stocks = function() error('boom') end
    s.check_needs = function() ran.needs = true end
    s.update_plants = function() ran.plants = true end
    s.unforbid_items = function() ran.unforbid = true end
    local ok_u = pcall(function() s:update() end)
    check(ok_u, 'stocks update survives a crashing phase')
    check(ran.needs and ran.plants and ran.unforbid,
        'remaining phases still run after a phase crash')

    -- pick_farm_plant: BitArray that THROWS on EDIBLE_RAW (the r3.3 crash).
    -- r3.5: faithful plant_rawst — `.id` is the raw STRING identifier
    -- (e.g. 'MUSHROOM_HELMET_PLUMP'); farm plot plant ids are the INDICES
    -- into raws.plants.all. r3.4 returned `plant.id` (a string) and the
    -- caller's `plant_id >= 0` died comparing number with string.
    local throwing_flags = setmetatable(
        { SEED = true, SPRING = true, GRASS = false, TREE = false, DRINK = true, MILL = false },
        { __index = function() error('Cannot read field BitArray<>.EDIBLE_RAW: not found.') end })
    df_mock.global.world = {
        raws = { plants = { all = dfvec({
            { id = 'MUSHROOM_HELMET_PLUMP', flags = throwing_flags },
            { id = 'CAVE_BLOOM', flags = { SEED = false, SPRING = true } },
        }) } },
    }
    local ok_pfp, plant_id = pcall(function() return s:pick_farm_plant() end)
    check(ok_pfp, 'pick_farm_plant survives the removed EDIBLE_RAW enum member')
    check(ok_pfp and type(plant_id) == 'number',
        'pick_farm_plant returns a NUMBER (vector index), got ' .. tostring(plant_id))
    check(ok_pfp and plant_id == 0,
        'drink plant chosen by index 0 (ipairs over a DFHack vector is 0-based), got ' .. tostring(plant_id))
    -- the caller comparison that crashed the r3.4 log must be a pure
    -- number comparison now
    local ok_cmp = pcall(function() return plant_id >= 0 end)
    check(ok_cmp and ok_cmp, 'plant_id >= 0 no longer throws (was: compare number with string)')
    local flags = {[5]=true,[7]=true,[0]=true,[1]=true,[2]=true,[3]=true}
    local plot = {plant_id={[0]=-1,-1,-1,-1}}
    local room = {type='farmplot', bld_id=5, min={x=1,y=2}, pos=function() return {} end}
    local farm = Stocks.new({plan={rooms={room}}})
    farm.plant_edible = function() return true end
    local old_find, old_plot, old_cmd = df_mock.building, df_mock.building_farmplotst, dfhack_mock.run_command_silent
    df_mock.building = {find=function() return plot end}
    df_mock.building_farmplotst = {is_instance=function() return true end}
    df_mock.global.world.items = {all=dfvec({})}
    df_mock.global.world.raws.plants.all = dfvec({{id='PLUMP',flags=flags}})
    dfhack_mock.run_command_silent = function() return 'autofarm: on\n' end
    farm:farm_setup()
    check(plot.plant_id[0] == -1, 'autofarm retains crop control')
    dfhack_mock.run_command_silent = function() return 'autofarm: off\n' end
    farm:farm_setup()
    for season=0,3 do check(plot.plant_id[season]==0, 'crop zero in season '..season) end
    df_mock.building, df_mock.building_farmplotst, dfhack_mock.run_command_silent = old_find, old_plot, old_cmd
end

-- ============================================================
-- 7. Camera: 3-value getPosition + r3.11 manual-control yield
-- ============================================================
print('--- Camera: pick reveals once, tracking silent, manual yield ---')
do
    local ok_cam, Camera = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/camera', { module = true })
    check(ok_cam, 'camera module loads')
    local c = Camera.new({ config = { camera = true } })
    c.ai = { config = { camera = true } }
    c:startup()
    check(c.enabled, 'camera enabled from config')

    df_mock.global.world = {
        units = {
            -- r3.10 camera reads units.active (C++ Camera::update parity);
            -- all is kept for the other consumers
            all = dfvec({ { id = 7, citizen = true, alive = true, pos = { x = 11, y = 22, z = 3 } } }),
            active = dfvec({ { id = 7, citizen = true, alive = true, pos = { x = 11, y = 22, z = 3 } } }),
        },
    }
    df_mock.unit = {
        find = function(id)
            if id == 7 then return { id = 7, alive = true, pos = { x = 11, y = 22, z = 3 } } end
            return nil
        end,
    }
    df_mock.global.cursor = make_struct({ x = 0, y = 0, z = 0 }, {})

    -- mutable follow_unit: the r3.11 manual-yield contract needs it
    local saved_plotinfo = df_mock.global.plotinfo
    local follow_backing = { follow_unit = -1 }
    df_mock.global.plotinfo = make_struct(follow_backing, {})

    local revealed = {}
    dfhack_mock.gui.revealInDwarfmodeMap = function(pos, hl, zoom)
        revealed[#revealed + 1] = { pos = pos, hl = hl, zoom = zoom }
    end

    local ok_c1 = pcall(function() c:update() end)
    check(ok_c1, 'camera update does not crash (r3.3 threw on pos.x)')
    check(#revealed == 1 and revealed[1].pos.x == 11
        and revealed[1].pos.y == 22 and revealed[1].pos.z == 3,
        'picking a target pans the v50 view to the followed dwarf')
    check(follow_backing.follow_unit == 7,
        'follow_unit written to the game (the real follow)')
    check(df_mock.global.cursor.x == 0 and df_mock.global.cursor.y == 0,
        'reveal path used, cursor not scribbled')

    -- tracking: while follow_unit stays ours the camera must NOT re-pan
    for _ = 1, 5 do c:update() end
    check(#revealed == 1,
        'tracking does not re-pan every update (r3.10 yanked the view back)')

    -- the player pans away: the game clears follow_unit
    follow_backing.follow_unit = -1
    local ok_c2 = pcall(function() c:update() end)
    check(ok_c2, 'camera update survives the manual pan')
    check(#revealed == 1,
        'manual pan is respected: no reveal after the user moves the camera')
    check(c.hold_calls > 0, 'following suspends (manual-control cooldown)')

    for _ = 1, 10 do c:update() end
    check(#revealed == 1, 'cooldown keeps hands off the camera')

    -- after the cooldown expires the rotation picks a target again
    for _ = 1, 120 do c:update() end
    check(#revealed >= 2, 'autonomous following resumes after the cooldown')

    -- reveal API missing -> the cursor fallback still works on demand
    dfhack_mock.gui.revealInDwarfmodeMap = nil
    follow_backing.follow_unit = -1
    local ok_c3 = pcall(function() c:update() end)
    check(ok_c3, 'camera update survives a missing reveal API')
    local ok_rv = pcall(function() c:reveal(df_mock.unit.find(7)) end)
    check(ok_rv and df_mock.global.cursor.x == 11 and df_mock.global.cursor.z == 3,
        'cursor fallback wrote the followed dwarf position')

    df_mock.global.plotinfo = saved_plotinfo
end

-- ============================================================
-- 8. Population justice gate + compat assignments flattening
-- ============================================================
print('--- Population: justice gate + assignments_by_type ---')
do
    -- faithful 53.16 unit_flags1: prisoner/criminal REMOVED (reads throw)
    df_mock.unit_flags1 = {
        new = function()
            return make_struct({ delete = function() end },
                { prisoner = true, criminal = true })
        end,
    }
    local ok_pop, Population = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/population', { module = true })
    check(ok_pop, 'population module loads with 53.16 flags')

    local pop = Population.new({ config = { manage_nobles = true } })
    pop.ai = { config = { manage_nobles = true }, plan = nil }
    df_mock.global.world = { units = { all = dfvec({ { id = 1, flags1 = {} } }) } }

    local ok_cr = pcall(function() pop:update_crimes() end)
    check(ok_cr, 'update_crimes no-ops safely without prisoner/criminal bits')
    local ok_cr2 = pcall(function() pop:update_crimes() end)
    check(ok_cr2, 'second call uses the cached probe (no crash)')

    -- nobles: entity with 53.16 positions + assignments_by_type
    -- (e.assignments THROWS — the field was removed in 53.16)
    local EPR = {
        HEALTH_MANAGEMENT = 25, MANAGE_PRODUCTION = 26, ACCOUNTING = 27,
        LAW_ENFORCEMENT = 28, EXECUTIONS = 29, TRADE = 30,
    }
    df_mock.entity_position_responsibility = EPR

    local entity = make_struct({
        positions = {
            own = {
                { id = 1, required_office = 1, required_dining = 0,
                    required_tomb = 1,
                    responsibilities = { [EPR.MANAGE_PRODUCTION] = true } },
                { id = 2, required_office = 0, required_dining = 0,
                    required_tomb = 0,
                    responsibilities = { [EPR.ACCOUNTING] = true } },
                { id = 3, required_office = 1, required_dining = 1,
                    required_tomb = 0,
                    responsibilities = { [EPR.TRADE] = true } },
            },
            assignments = {
                { id = 10, position_id = 1, histfig = 5, histfig2 = 5 },
                { id = 11, position_id = 2, histfig = -1, histfig2 = -1 },
                { id = 12, position_id = 3, histfig = 7, histfig2 = 7 },
            },
        },
        assignments_by_type = dfvec({
            dfvec({ { histfig = 5, position_id = 1 }, { histfig = -1, position_id = 2 } }),
            dfvec({ { histfig = 7, position_id = 3 } }),
        }),
    }, { assignments = true }) -- e.assignments must throw (53.16 removed it)

    local saved_plotinfo = df_mock.global.plotinfo
    df_mock.global.plotinfo = make_struct(
        { main = { fortress_entity = entity } }, { embark_pos = true })
    df_mock.historical_figure = { find = function(hid) return { unit_id = 100 + hid } end }

    local ok_cx, Cx = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/compat', { module = true })
    check(ok_cx, 'compat module loads')
    local ok_a, flat = pcall(function() return Cx.assignments() end)
    check(ok_a and type(flat) == 'table' and #flat == 3,
        'assignments_by_type flattened to 3 entries (got ' .. tostring(ok_a and #flat) .. ')')

    -- r3.8: update_nobles follows the C++ flow — nobles detected via
    -- ent.positions, apartments attributed through plan's hook
    local attributed
    pop.ai.plan = {
        getbedroom = function() return { room = true } end,
        attribute_noblerooms = function(_, ids) attributed = ids end,
        room_category = {},
    }
    local ok_nb = pcall(function() pop:update_nobles() end)
    check(ok_nb, 'update_nobles survives the removed .assignments field')
    local got_105, got_107 = false, false
    if attributed then
        for _, uid in ipairs(attributed) do
            if uid == 105 then got_105 = true end
            if uid == 107 then got_107 = true end
        end
    end
    check(got_105 and got_107,
        'noble apartments attributed to units 105, 107 via plan hook')

    df_mock.global.plotinfo = saved_plotinfo
end

-- ============================================================
-- 9. r3.5: distance_to with plain coords, update-driven task queues,
--    stocks act() furniture routing + rate-limited prints
-- ============================================================
print('--- r3.5: room distance_to (corridor connection crash) ---')
do
    local ok_rm, rooms_mod = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/rooms', { module = true })
    check(ok_rm, 'rooms module loads')

    local r = rooms_mod.room.new('bedroom', { x = 10, y = 10, z = 5 }, { x = 12, y = 12, z = 5 })
    -- center (11, 11, 5)
    check(r:distance_to({ x = 11, y = 14, z = 5 }) == 3,
        'distance_to accepts a PLAIN {x,y,z} table (r3.4 called other:pos() on it)')
    check(r:distance_to(r) == 0, 'distance_to still accepts room objects (self)')
    local r2 = rooms_mod.room.new('corridor', { x = 10, y = 20, z = 5 }, { x = 12, y = 20, z = 5 })
    check(r:distance_to(r2) == 9, 'distance_to between two room objects (centers 11,11 -> 11,20)')
    check(r:distance_to(nil) == math.huge, 'distance_to(nil) -> math.huge, no crash')
    check(r:distance_to({ x = 1 }) == math.huge, 'distance_to(partial table) -> math.huge, no crash')
end

print('--- r3.5: task queues run from update (idle-dwarf root cause) ---')
do
    local ok_pl, Plan = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/plan', { module = true })
    check(ok_pl, 'plan module loads')
    local ok_rm2, rooms_mod = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/rooms', { module = true })
    check(ok_rm2, 'rooms module loads (task types)')

    df_mock.global.cur_year = 251
    df_mock.global.cur_year_tick = 0

    local p = Plan.new({})
    p.setup_done = true -- skip the setup path; queues only run post-setup

    -- a bedroom with no map interaction (is_dug true = fresh surface room,
    -- exactly what the user's fort had: no designations yet)
    local r = rooms_mod.room.new('bedroom', { x = 10, y = 10, z = 5 }, { x = 12, y = 12, z = 5 })
    r.is_dug = function() return true end
    r.dig = function() end

    p:add_task(rooms_mod.TASK_TYPE.check_rooms)
    p:add_task(rooms_mod.TASK_TYPE.want_dig, r)

    -- NO viewscreen change ever happens — r3.4 needed one per task
    p:update()
    check(dfhack_mock.onStateChange['df-ai-plan-bg'] == nil
        and dfhack_mock.onStateChange['df-ai-furn-bg'] == nil,
        'no plan/furnish onStateChange handlers registered (r3.4 drove the queues from them)')
    check(p.bg_idx_generic ~= nil and p.bg_idx_generic >= 2,
        'queue advanced past task 1 WITHOUT any viewscreen change')
    check(#p.tasks_generic >= 2,
        'want_dig converted: dig_room queued (' .. #p.tasks_generic .. ' tasks)')

    -- drain the queue
    for _ = 1, 8 do p:update() end
    local only_check_rooms = true
    for _, t in ipairs(p.tasks_generic) do
        if t.type ~= 'check_rooms' then only_check_rooms = false end
    end
    check(only_check_rooms,
        'all dig/construct tasks completed; only recurring check_rooms remains')
    check(r.status == 'dug', 'room advanced to dug (dig->construct chain fired)')
    check(p.bg_idx_generic > #p.tasks_generic,
        'queue drained; restart gated at 1000 ticks')

    -- drain gate: before 1000 ticks pass, nothing restarts
    df_mock.global.cur_year_tick = 100
    p:update()
    check(p.bg_idx_generic > #p.tasks_generic and p.queue_wait_generic ~= nil,
        'drained queue waits out the 1000-tick cadence (tick 100 < 1000)')

    -- after the cadence: a new pass begins, check_rooms runs AGAIN
    df_mock.global.cur_year_tick = 1200
    local ran_again = 0
    local old_checkrooms = p.checkrooms
    p.checkrooms = function(self2) ran_again = ran_again + 1 old_checkrooms(self2) end
    p:update()
    p.checkrooms = old_checkrooms
    check(ran_again >= 1 and p.bg_idx_generic == 2,
        'new pass started after 1000 ticks; check_rooms recurs (never deleted)')

    -- wantdig_max follows stock picks (C++ parity)
    check(p:_wantdig_max() == 2, 'wantdig_max defaults to 2 with no stocks')
    p.ai = { stocks = { count_total = { pick = 5 } } }
    check(p:_wantdig_max() == 5, 'wantdig_max = max(stock picks, 2) -> 5')

    -- a throwing task must not wedge the queue (r3.4 semantics kept).
    -- r3.7: the room must be in status 'plan' for want_dig to act on
    -- it at all, and check_idle is now PERSISTENT (never deleted).
    local p2 = Plan.new({}); p2.setup_done = true
    local boom_room = { queue = 0, status = 'plan', is_dug = function() error('task boom') end }
    p2.tasks_generic = {
        { type = 'want_dig', room = boom_room },
        { type = 'check_idle' },
    }
    p2.bg_idx_generic = 1
    df_mock.global.cur_year_tick = 1000
    local err_seen = {}
    local old_perr = dfhack_mock.printerr
    dfhack_mock.printerr = function(msg) err_seen[#err_seen + 1] = tostring(msg) end
    local ok_proc = pcall(function() p2:process_tasks_generic(4) end)
    check(ok_proc, 'processing a throwing task does not propagate')
    dfhack_mock.printerr = old_perr
    check(#err_seen >= 1 and err_seen[1]:find('task boom', 1, true),
        'the throwing task was reported, not swallowed')
    check(#p2.tasks_generic == 1 and p2.tasks_generic[1].type == 'check_idle',
        'broken task dropped; persistent check_idle survived ('
        .. #p2.tasks_generic .. ' tasks left)')
end

print('--- r3.5: stocks act() furniture routing + print rate limit ---')
do
    df_mock.global.cur_year = 251
    local ok_st2, Stocks = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/stocks', { module = true })
    check(ok_st2, 'stocks module loads (act routing)')
    local s2 = Stocks.new({})

    local furniture_calls, order_calls = {}, {}
    s2.queue_furniture = function(self, name, amount)
        furniture_calls[#furniture_calls + 1] = { name = name, amount = amount }
        return true
    end
    s2.queue_order = function(self, jt, it, sub, amount)
        order_calls[#order_calls + 1] = { jt = jt, it = it, sub = sub, amount = amount }
        return true
    end

    -- the exact keys that spammed "Need more" in the user's log
    s2:act('bed', 20)
    s2:act('door', 20)
    s2:act('coffin', 10)
    s2:act('quern', 5)
    s2:act('traction_bench', 5)
    local routed = {}
    for _, c in ipairs(furniture_calls) do routed[c.name] = (routed[c.name] or 0) + 1 end
    check(routed['BED'] and routed['DOOR'] and routed['COFFIN']
        and routed['QUERN'] and routed['TRACTION_BENCH'],
        'furniture needs routed to queue_furniture with UPPER-case keys')

    s2:act('block', 20)
    local block_ok = false
    for _, c in ipairs(order_calls) do
        if c.jt == df.job_type.ConstructBlocks and c.it == df.item_type.BLOCKS then
            block_ok = true
        end
    end
    check(block_ok, 'block need now queues ConstructBlock (was a dead print)')

    -- stepladder still goes the MakeTool route (TOOL-typed compat entry)
    order_calls = {}
    s2:act('stepladder', 3)
    local tool_ok = false
    for _, c in ipairs(order_calls) do
        if c.jt == df.job_type.MakeTool then tool_ok = true end
    end
    check(tool_ok, 'tool-based furniture still routed via MakeTool')

    -- residual categories: informational print ONCE per changed amount
    local printed = {}
    local old_println = dfhack_mock.println
    dfhack_mock.println = function(msg) printed[#printed + 1] = tostring(msg) end
    s2:act('stone', 20)
    s2:act('stone', 20)
    s2:act('stone', 20)
    local stone_prints = 0
    for _, m in ipairs(printed) do
        if m:find('stone', 1, true) then stone_prints = stone_prints + 1 end
    end
    check(stone_prints == 1,
        'unorderable "stone" prints ONCE per amount (was every stocks update), got ' .. stone_prints)
    s2:act('stone', 60)
    local stone_prints2 = 0
    for _, m in ipairs(printed) do
        if m:find('stone', 1, true) then stone_prints2 = stone_prints2 + 1 end
    end
    check(stone_prints2 == 2, 'changed deficit prints again (once more)')
    dfhack_mock.println = old_println
end

-- ============================================================

-- ============================================================
-- 10. r3.6: shape-based dig()/is_dug() (the idle-dwarf pipeline deadlock)
-- ============================================================
do
    print('--- r3.6: room:dig designates only WALL tiles ---')
    local rooms_mod
    do
        local ok, m = pcall(dofile, SCRIPTS .. '/df-ai/rooms.lua')
        check(ok, 'rooms module loads standalone: ' .. tostring(m))
        rooms_mod = m
    end

    -- per-tile block mock: tiletype[x][y] and designation[x][y],
    -- one INDEPENDENT block per z (like the real map)
    local SHAPE = { FLOOR = 1, WALL = 2, OPEN = 10 }
    local blocks = {}
    local function make_block(z)
        local b = {}
        b.flags = { designated = false }
        b.tiletype = {}
        b.designation = {}
        for x = 0, 15 do
            b.tiletype[x] = {}
            b.designation[x] = {}
            for y = 0, 15 do
                b.tiletype[x][y] = SHAPE.FLOOR
                b.designation[x][y] = { dig = df_mock.tile_dig_designation.No }
            end
        end
        blocks[z] = b
        return b
    end
    for z = 90, 110 do make_block(z) end
    local block = blocks[100]
    -- room spans 3x3 at (10..12, 10..12, 100): walls in the middle column
    for y = 10, 12 do
        block.tiletype[11][y] = SHAPE.WALL
    end
    -- stale r3.5-era garbage: Default designation on a FLOOR corner
    block.designation[10][10].dig = df_mock.tile_dig_designation.Default
    -- and open air at another corner
    block.tiletype[12][12] = SHAPE.OPEN
    block.designation[12][12].dig = df_mock.tile_dig_designation.Default

    local TDD = df_mock.tile_dig_designation
    local old_getTileBlock = dfhack_mock.maps.getTileBlock
    dfhack_mock.maps.getTileBlock = function(x, y, z)
        return blocks[z]
    end

    local r = rooms_mod.room.new('bedroom',
        { x = 10, y = 10, z = 100 }, { x = 12, y = 12, z = 100 }, {})
    local designated, cleared = r:dig()

    check(designated == 3, 'only the 3 WALL tiles designated, got ' .. tostring(designated))
    check(cleared == 2, 'stale designations on floor+open cleared, got ' .. tostring(cleared))
    check(block.designation[11][10].dig == TDD.Default, 'wall tile got Default designation')
    check(block.designation[10][11].dig == TDD.No, 'floor tile NOT designated')
    check(block.designation[12][12].dig == TDD.No, 'open-air tile designation cleared')
    check(block.flags.designated == true, 'block marked designated')

    print('--- r3.6: room:is_dug is shape-based ---')
    local dug, why = r:is_dug()
    check(dug == false, 'room with walls is not dug (reason: ' .. tostring(why) .. ')')
    -- "mine" the walls: shape becomes floor
    for y = 10, 12 do block.tiletype[11][y] = SHAPE.FLOOR end
    local dug2 = r:is_dug()
    check(dug2 == true, 'room with no walls IS dug (designations ignored)')
    check(r:dig_remaining() == 0, 'dig_remaining == 0 after mining')
    block.tiletype[10][11] = SHAPE.WALL
    check(r:dig_remaining() == 1, 'dig_remaining counts a wall')

    print('--- r3.6: multi-z corridors dig stairs (r3.12: per-tile) ---')
    local c = rooms_mod.room.new('corridor',
        { x = 5, y = 5, z = 98 }, { x = 5, y = 5, z = 100 },
        { corridor_type = 'corridor' })
    -- all three tiles are walls (one per z-level block)
    for z = 98, 100 do
        blocks[z].tiletype[5][5] = SHAPE.WALL
    end
    -- r3.12: C++ dig_mode is per-tile: bottom=UpStair, middle=UpDownStair,
    -- top=DownStair (the old port made every tile UpDownStair, which
    -- cannot chain into the level ABOVE the corridor top)
    check(c:dig_mode({ x = 5, y = 5, z = 99 }) == TDD.UpDownStair,
        'mid stairwell tile dig_mode is UpDownStair')
    check(c:dig_mode({ x = 5, y = 5, z = 98 }) == TDD.UpStair,
        'bottom stairwell tile dig_mode is UpStair')
    check(c:dig_mode({ x = 5, y = 5, z = 100 }) == TDD.DownStair,
        'top stairwell tile dig_mode is DownStair')
    local des2 = c:dig()
    check(des2 == 3, 'stairwell tiles designated (got ' .. tostring(des2) .. ')')
    check(blocks[99].designation[5][5].dig == TDD.UpDownStair,
        'middle stairwell got UpDownStair designation')
    check(blocks[98].designation[5][5].dig == TDD.UpStair,
        'bottom stairwell got UpStair designation')
    check(blocks[100].designation[5][5].dig == TDD.DownStair,
        'top stairwell got DownStair designation')
    -- single-z corridor still Default
    local c1 = rooms_mod.room.new('corridor',
        { x = 5, y = 5, z = 99 }, { x = 5, y = 5, z = 99 },
        { corridor_type = 'corridor' })
    check(c1:dig_mode() == TDD.Default, 'flat corridor dig_mode is Default')

    print('--- r3.6: furniture digs (stairs into the room) ---')
    -- furniture with explicit dig on a wall tile
    block.tiletype[10][12] = SHAPE.WALL
    block.designation[10][12].dig = TDD.No
    local r2 = rooms_mod.room.new('cistern',
        { x = 10, y = 10, z = 100 }, { x = 12, y = 12, z = 100 }, {})
    r2.layout = { rooms_mod.furniture.new('well',
        { x = 10, y = 12, z = 100 }, { dig = TDD.UpDownStair }) }
    local fdes = r2:dig()
    check(block.designation[10][12].dig == TDD.UpDownStair,
        'furniture dig designation applied to wall tile')

    print('--- constructions_done checks expected tile shapes ---')
    local tile = block.tiletype[10][10]
    local old_world = df_mock.global.world
    df_mock.global.world = { buildings = { all = {} } }
    df_mock.building = { find = function() return nil end }
    local construct_room = rooms_mod.room.new('bedroom',
        { x = 10, y = 10, z = 100 }, { x = 12, y = 12, z = 100 }, {})
    -- NOTE: the Lua port stores furniture.pos in ABSOLUTE map coords
    -- (blueprint.lua: rec.min + f.x), unlike the C++ room-relative pos.
    construct_room.layout = { rooms_mod.furniture.new('bed', { x = 10, y = 10, z = 100 },
        { construction = 'Wall' }) }
    block.tiletype[10][10] = SHAPE.WALL
    check(construct_room:constructions_done() == true,
        'string construction Wall matches WALL shape')
    block.tiletype[10][10] = SHAPE.FLOOR
    check(construct_room:constructions_done() == false,
        'construction mismatch is not complete')
    construct_room.layout[1].construction = 'Floor'
    for _, shape_name in ipairs({ 'PEBBLES', 'BOULDER', 'BROOK_TOP' }) do
        local shape = df_mock.tiletype_shape[shape_name]
        block.tiletype[10][10] = shape
        check(construct_room:constructions_done() == true,
            'Floor allows ' .. shape_name)
    end
    construct_room.type = 'pasture'
    for _, shape_name in ipairs({ 'SAPLING', 'SHRUB' }) do
        block.tiletype[10][10] = df_mock.tiletype_shape[shape_name]
        check(construct_room:constructions_done() == true,
            'pasture Floor allows ' .. shape_name)
        construct_room.type = 'bedroom'
        check(construct_room:constructions_done() == false,
            'non-pasture Floor rejects ' .. shape_name)
        construct_room.type = 'pasture'
    end
    block.tiletype[10][10] = tile
    df_mock.global.world = old_world

    dfhack_mock.maps.getTileBlock = old_getTileBlock
end

-- ============================================================
-- 15. r3.8 regressions: construct dispatch + v50 API names
--     (all found live on DF 53.16-r3 by the q14 probe + arena E2E)
-- ============================================================
print('--- r3.8: construct dispatch + v50 API names ---')
do
    local ok_r, rooms_mod_r = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/rooms', { module = true })
    local ok_p, Plan = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai/plan', { module = true })
    check(ok_p and ok_r, 'plan + rooms modules load for r3.8 checks')

    if ok_p and ok_r then
        -- (1) every construct_* task type dispatches to a REAL Plan
        -- method. The r3.8 bug passed self.try_construct_construct_X
        -- (doubled prefix) = nil -> every stockpile/workshop construct
        -- task crashed with "attempt to call a nil value" (10 failures
        -- in the arena log before the fix).
        local pl = Plan.new({})
        for _, tt in ipairs({ 'construct_workshop', 'construct_furnace',
                'construct_stockpile', 'construct_farmplot',
                'construct_activityzone', 'construct_tradedepot',
                'construct_windmill' }) do
            local method_name = 'try_construct_' .. tt:gsub('^construct_', '')
            check(type(pl[method_name]) == 'function',
                'dispatch target Plan:' .. method_name .. ' exists')
        end

        -- (2) behavioral: a construct_stockpile task processes WITHOUT
        -- being dropped (nil-method tasks are dropped by the queue's
        -- pcall isolation; a dispatched-but-not-ready task survives)
        dfhack_mock.buildings = {
            constructBuilding = function() return nil, 'no map (mock)' end,
        }
        pl.setup_done = true
        local sp = rooms_mod_r.room.new('stockpile',
            { x = 10, y = 10, z = 5 }, { x = 12, y = 12, z = 5 },
            { stockpile_type = 'food' })
        sp.is_dug = function() return true end
        pl:add_task(rooms_mod_r.TASK_TYPE.construct_stockpile, sp)
        local ok_run, err_run = pcall(function() pl:process_tasks_generic(1) end)
        check(ok_run, 'process_tasks_generic runs without crashing (' .. tostring(err_run) .. ')')
        check(#pl.tasks_generic >= 1
            and pl.tasks_generic[1].type == rooms_mod_r.TASK_TYPE.construct_stockpile,
            'construct_stockpile task NOT dropped (dispatch resolved)')

        -- (3) source-scan: known-bad v50 API names must never return.
        -- Auto-vivifying mocks cannot catch dangling df.* names — the
        -- live probe is the gold standard; this denylist is the CI tripwire.
        local function src(p)
            local fh = assert(io.open(p, 'r'))
            local s = fh:read('*a')
            fh:close()
            return s
        end
        local s_plan = src('hack/scripts/df-ai/plan.lua')
        local s_rooms = src('hack/scripts/df-ai/rooms.lua')
        check(not s_plan:find('job_item_ref%.LinkTo'),
            'no df.job_item_ref.LinkTo* refs (53.16: constants live in job_role_type)')
        check(s_plan:find('job_role_type%.LinkToTarget') ~= nil,
            'lever link uses df.job_role_type.LinkToTarget')
        check(not s_plan:find('z_level') and not s_rooms:find('z_level'),
            'no building z_level refs (v50 renamed the field to z)')
        check(not s_plan:find("infirmary = 'Hospital'"),
            'no Hospital civzone mapping (v50 hospitals are locations, not zones)')
        check(not s_plan:find('try_construct_construct_'),
            'no doubled try_construct_construct_ dispatch names')
        check(not s_plan:find('squads_by_id') and not s_plan:find('world%.squad_next_id'),
            'no removed squad API refs (dfhack.military.makeSquad / df.squad.find)')
        check(s_plan:find('building_extents_type') ~= nil,
            'civzone creation passes room.extents (quickfort zone.lua pattern)')
    end
end

-- ============================================================
-- 9. r3.9 QOL (old-build log parity): world-unload teardown,
--    force-unsuspend, citizen-diff room assignment, pause
--    announcements, unknown viewscreen logging
-- ============================================================
print('--- r3.9 QOL: old-build parity ---')
do
    -- additive mock extensions for the r3.9 paths
    df_mock.announcement_type.DIG_CANCEL_DAMP = 6
    df_mock.announcement_type.MEGABEAST_ARRIVAL = 7
    df_mock.unit_relationship_type = { PetOwner = 0 }
    dfhack_mock.units.isOwnGroup = function(u) return u.own_group == true end
    dfhack_mock.units.isBaby = function(u) return u.baby == true end
    dfhack_mock.gui.getFocusString = function(v) return v.__focus end

    -- real DFHack injects these as globals; distinct strings so the
    -- on_state_change branches are mutually exclusive in the mock
    _G.SC_MAP_LOADED = 'map_loaded'
    _G.SC_MAP_UNLOADED = 'map_unloaded'
    _G.SC_WORLD_UNLOADED = 'world_unloaded'
    _G.SC_VIEWSCREEN_CHANGED = 'viewscreen_changed'

    local ok_ai2, AI2 = pcall(dfhack_mock.run_script_with_env, nil, 'df-ai', { module = true })
    check(ok_ai2, 'df-ai main module loads (r3.9)')
    local ai2 = AI2:new()
    ai2:init()

    -- --------------------------------------------------------
    -- 9a. force-unsuspend (C++ Population::update_jobs)
    -- --------------------------------------------------------
    local ok_pop2, Population2 = pcall(dfhack_mock.run_script_with_env,
        nil, 'df-ai/population', { module = true })
    check(ok_pop2, 'population module loads (r3.9)')
    local pop2 = Population2.new({ config = {} })

    local stalled = { flags = { bits = { suspend = true, ['repeat'] = false } } }
    local repeat_job = { flags = { bits = { suspend = true, ['repeat'] = true } } }
    local running = { flags = { bits = { suspend = false, ['repeat'] = false } } }
    df_mock.global.world = {
        jobs = { list = dfvec({ stalled, repeat_job, running }) },
    }
    local printed_u = {}
    local old_pl_u = dfhack_mock.println
    dfhack_mock.println = function(msg) printed_u[#printed_u + 1] = tostring(msg) end
    pop2:update_jobs()
    dfhack_mock.println = old_pl_u
    check(stalled.flags.bits.suspend == false,
        'suspended non-repeat job gets force-unsuspended (anti-idle)')
    check(repeat_job.flags.bits.suspend == true,
        'repeat job stays suspended (player repeat loops untouched)')
    check(running.flags.bits.suspend == false,
        'running job untouched')
    local saw_unsuspend_log = false
    for _, m in ipairs(printed_u) do
        if m:find('unsuspended 1 stalled job', 1, true) then saw_unsuspend_log = true end
    end
    check(saw_unsuspend_log, 'unsuspend is visible in the log (1 job this pass)')
    local old_manager, old_jobs = package.loaded['plugins.suspendmanager'], df_mock.job_type
    package.loaded['plugins.suspendmanager'] = {isEnabled=function() return true end}
    df_mock.job_type = {ConstructBuilding=7}
    stalled.job_type, stalled.flags.bits.suspend = 7, true
    pop2:update_jobs()
    check(stalled.flags.bits.suspend, 'suspendmanager retains suspended construction')
    package.loaded['plugins.suspendmanager'], df_mock.job_type = old_manager, old_jobs

    -- --------------------------------------------------------
    -- 9b. citizen diff -> plan:new_citizen / plan:del_citizen
    -- --------------------------------------------------------
    local newc, delc = {}, {}
    local bedroom_stub = {}
    pop2.ai = { config = {}, plan = {
        new_citizen = function(_, uid) newc[#newc + 1] = uid end,
        del_citizen = function(_, uid) delc[#delc + 1] = uid end,
        room_category = { bedroom = bedroom_stub },
    } }
    -- migrant wave: 101 already there, 102/103 arrive; baby 104 skipped
    local function mkunit(id)
        return { id = id, citizen = true, alive = true, military = { squad_id = -1 } }
    end
    df_mock.global.world = {
        units = { all = dfvec({
            mkunit(101), mkunit(102), mkunit(103),
            { id = 104, citizen = true, alive = true, baby = true,
              military = { squad_id = -1 } },
        }) },
    }
    pop2:update_citizenlist()
    check(#newc == 3 and newc[1] == 101 and newc[2] == 102 and newc[3] == 103,
        'first scan treats every non-baby citizen as new (post-load assign burst)')
    check(pop2._pending_rooms[101] and pop2._pending_rooms[102]
        and pop2._pending_rooms[103] and not pop2._pending_rooms[104],
        'babies never get rooms queued (C++ isBaby skip)')
    check(pop2.citizen[104] == nil, 'baby is not in the citizen set')

    -- retirement/death: 103 vanishes -> del_citizen + pending cleared
    df_mock.global.world = {
        units = { all = dfvec({ mkunit(101), mkunit(102) }) },
    }
    pop2:update_citizenlist()
    check(#delc == 1 and delc[1] == 103,
        'vanished citizen goes through plan:del_citizen')
    check(pop2._pending_rooms[103] == nil,
        'del_citizen clears the pending-room entry')

    -- pending retry: once plan owns the room, pending drains and
    -- new_citizen is NOT called again (idempotent drain)
    local nc2, dc2 = {}, {}
    pop2.ai = { config = {}, plan = {
        new_citizen = function(_, uid) nc2[#nc2 + 1] = uid end,
        del_citizen = function(_, uid) dc2[#dc2 + 1] = uid end,
        room_category = { bedroom = { { owner = 102 } } },
    } }
    df_mock.global.world = {
        units = { all = dfvec({ mkunit(101), mkunit(102) }) },
    }
    pop2:update_citizenlist()
    check(pop2._pending_rooms[102] == nil,
        'citizen whose bedroom got owned is drained from pending')
    check(pop2._pending_rooms[101] == true,
        'citizen without a bedroom stays pending for the next scan')

    -- --------------------------------------------------------
    -- 9c. pause announcements + dig-cancel unpause
    -- --------------------------------------------------------
    local ai3 = AI2:new()
    ai3:init()
    -- d_init announcement flags: everything PAUSEs; MEGABEAST_ARRIVAL (7)
    -- is also DO_MEGA (like the real d_init.txt defaults)
    df_mock.global.d_init = { announcements = {
        flags = setmetatable({}, {
            __index = function(_, t)
                return { bits = { PAUSE = true, DO_MEGA = (t == 7) } }
            end,
        }),
    } }
    df_mock.global.pause_state = true
    local tagged3 = 0
    ai3.tag_enemies = function() tagged3 = tagged3 + 1 end
    local printed_p = {}
    local old_pl_p = dfhack_mock.println
    -- debug_log passes label + text as SEPARATE println args — concat all
    dfhack_mock.println = function(...)
        local parts = {}
        for _, v in ipairs({ ... }) do parts[#parts + 1] = tostring(v) end
        printed_p[#printed_p + 1] = table.concat(parts)
    end

    -- fresh AI: last_report_id initializes to next_report_id - 1 = 20, so
    -- a new report must carry id >= next_report_id (game invariant:
    -- reports get id == next_report_id when they are appended)
    df_mock.global.world = {
        status = {
            announcements = dfvec({
                { id = 21, type = 6, text = 'Digging designation cancelled: damp stone located.',
                  repeat_count = 11 },
            }),
            next_report_id = 21,
        },
    }
    ai3:watch_announcements()
    dfhack_mock.println = old_pl_p
    local saw_pause_line = false
    for _, m in ipairs(printed_p) do
        if m:find('pause: Digging designation cancelled: damp stone located. x12', 1, true) then
            saw_pause_line = true
        end
    end
    check(saw_pause_line, 'pause announcement logged C++-style with repeat count xN')
    check(df_mock.global.pause_state == false,
        'DIG_CANCEL_DAMP immediately unpauses (plan re-digs this tick)')
    check(tagged3 == 0, 'dig-cancel does not trigger tag_enemies')

    -- megabeast: tag_enemies fires, still unpauses (DO_MEGA path)
    df_mock.global.pause_state = true
    df_mock.global.world = {
        status = {
            announcements = dfvec({
                { id = 21, type = 6, text = 'Digging designation cancelled: damp stone located.',
                  repeat_count = 11 },
                { id = 22, type = 7, text = 'A fearsome creature!',
                  repeat_count = 0 },
            }),
            next_report_id = 22,
        },
    }
    ai3:watch_announcements()
    check(tagged3 == 1, 'MEGABEAST_ARRIVAL triggers tag_enemies')
    check(df_mock.global.pause_state == false,
        'MEGABEAST (DO_MEGA) announcements end unpaused')

    -- --------------------------------------------------------
    -- 9d. unknown viewscreen logging (once per name)
    -- --------------------------------------------------------
    local err_seen2 = {}
    local old_pe2 = dfhack_mock.printerr
    dfhack_mock.printerr = function(msg) err_seen2[#err_seen2 + 1] = tostring(msg) end
    ai3:note_unknown_viewscreen({ __focus = 'viewscreen_civlistst' })
    ai3:note_unknown_viewscreen({ __focus = 'viewscreen_civlistst' })
    ai3:note_unknown_viewscreen({ __focus = 'viewscreen_optionst' })
    dfhack_mock.printerr = old_pe2
    local civ_errs, opt_errs = 0, 0
    for _, m in ipairs(err_seen2) do
        if m:find('paused in unknown viewscreen viewscreen_civlistst', 1, true) then civ_errs = civ_errs + 1 end
        if m:find('paused in unknown viewscreen viewscreen_optionst', 1, true) then opt_errs = opt_errs + 1 end
    end
    check(civ_errs == 1, 'unknown viewscreen logged ONCE per name')
    check(opt_errs == 1, 'each distinct viewscreen gets its own single log')

    -- --------------------------------------------------------
    -- 9e. world unloaded -> teardown + ALWAYS self-disable (r3.12)
    -- --------------------------------------------------------
    _G.ai_enabled = true
    _G.the_ai = ai2
    ai2.config.random_embark = false
    ai2:on_state_change(_G.SC_WORLD_UNLOADED)
    check(_G.the_ai == nil and _G.ai_enabled == false,
        'world unload with random_embark OFF: AI torn down AND self-disabled')

    -- r3.12: the old behavior re-created the AI and re-armed the
    -- auto-embark watcher when random_embark was on — that drove the
    -- title screen into "Continue Playing" and reloaded the save the
    -- user had JUST quit. Now a world unload ALWAYS disables: the
    -- auto-embark watcher is a one-shot helper for `enable df-ai`.
    _G.ai_enabled = true
    _G.the_ai = ai3
    ai3.config.random_embark = true
    ai3:on_state_change(_G.SC_WORLD_UNLOADED)
    check(_G.the_ai == nil and _G.ai_enabled == false,
        'world unload with random_embark ON: still self-disables (no auto reload)')
    _G.ai_enabled = false
    _G.the_ai = nil
end

-- ============================================================
-- 16. r3.12: the "dwarves never build anything" wave
--     (user fort: 455 planned rooms, 49 unreachable dig designations,
--     6 stuck dig tasks, idle miners, 1 room finished in 3 game years)
-- ============================================================
print('--- r3.12: dig_mode furniture lookup (stairs DOWN into floors) ---')
do
    local ok_rm, rooms_mod = pcall(dfhack_mock.run_script_with_env,
        nil, 'df-ai/rooms', { module = true })
    check(ok_rm, 'rooms module loads for r3.12 checks: ' .. tostring(rooms_mod))
    if ok_rm then
        -- surface z=150: everything FLOOR (open ground), the start room
        -- template is a grid of DownStair furniture — dig_mode must
        -- return the furniture's dig and dig() must designate it on a
        -- FLOOR tile (the r3.6-r3.11 code only dug stairs out of WALLS,
        -- so the fort never connected to the levels below and every
        -- underground designation sat unreachable while miners idled)
        local SHAPE = { FLOOR = 1, WALL = 2, OPEN = 10 }
        local TDD = df_mock.tile_dig_designation
        local blocks = {}
        local function make_block(z)
            local b = { flags = { designated = false },
                tiletype = {}, designation = {} }
            for x = 0, 15 do
                b.tiletype[x] = {}
                b.designation[x] = {}
                for y = 0, 15 do
                    b.tiletype[x][y] = SHAPE.FLOOR
                    b.designation[x][y] = { dig = TDD.No }
                end
            end
            blocks[z] = b
            return b
        end
        for z = 96, 104 do make_block(z) end
        local block = blocks[100]
        local old_getTileBlock = dfhack_mock.maps.getTileBlock
        dfhack_mock.maps.getTileBlock = function(x, y, z)
            return blocks[z]
        end

        local start = rooms_mod.room.new('outpost',
            { x = 10, y = 10, z = 100 }, { x = 12, y = 12, z = 100 }, {})
        start.layout = { rooms_mod.furniture.new('shaft',
            { x = 11, y = 11, z = 100 }, { dig = TDD.DownStair }) }
        check(start:dig_mode({ x = 11, y = 11, z = 100 }) == TDD.DownStair,
            'dig_mode returns the furniture dig at its tile')
        check(start:dig_mode({ x = 10, y = 10, z = 100 }) == TDD.Default,
            'dig_mode returns Default away from furniture')
        local ndes = start:dig()
        check(ndes == 1, 'start room designates exactly the DownStair (got '
            .. tostring(ndes) .. ')')
        check(block.designation[11][11].dig == TDD.DownStair,
            'DownStair designated on a FLOOR tile (THE fix: z-connection)')
        check(block.designation[10][10].dig == TDD.No,
            'plain surface floor stays undesignated')

        print('--- r3.12: is_dug only EXACT WALL blocks ---')
        -- a TREE (basic-wall in the r3.6 set) inside a room must not
        -- keep it in 'dig' forever (surface rooms froze on trees)
        block.designation[11][11].dig = TDD.No
        local r_tree = rooms_mod.room.new('outpost',
            { x = 10, y = 10, z = 100 }, { x = 12, y = 12, z = 100 }, {})
        -- tiletype mock: value == shape; use TREE = 8 (df_mock.tiletype_shape.TREE)
        block.tiletype[12][12] = 8 -- TREE
        local dug_tree, why_tree = r_tree:is_dug()
        check(dug_tree == true,
            'room with a TREE inside IS dug (exact-wall semantics), why=' ..
            tostring(why_tree))
        block.tiletype[12][12] = SHAPE.WALL
        local dug_wall = r_tree:is_dug()
        check(dug_wall == false, 'room with an EXACT WALL is not dug')
        block.tiletype[12][12] = SHAPE.FLOOR

        print('--- r3.12: stuck dig stall reset ---')
        df_mock.global.cur_year = 3
        df_mock.global.cur_year_tick = 500000
        local ok_pl, Plan = pcall(dfhack_mock.run_script_with_env,
            nil, 'df-ai/plan', { module = true })
        check(ok_pl, 'plan module loads for r3.12 checks: ' .. tostring(Plan))
        if ok_pl then
            -- solid rock room: 9 WALL tiles, never mined
            for x = 0, 15 do
                for y = 0, 15 do
                    block.tiletype[x][y] = SHAPE.WALL
                    block.designation[x][y].dig = TDD.No
                end
            end
            local pl = Plan.new({})
            local stuck = rooms_mod.room.new('stockpile',
                { x = 10, y = 10, z = 100 }, { x = 12, y = 12, z = 100 }, {})
            stuck.accesspath = {}
            pl:digroom(stuck)
            check(stuck.status == 'dig', 'digroom set status to dig')
            check(#pl.tasks_generic == 1, 'dig task queued')
            -- seven stalled passes: pass 1 opens the tracking window
            -- (fresh designation), the next 6 see zero tiles mined.
            -- Driven through the REAL queue processor: every second call
            -- hits the 1000-tick drain-wait, so 15 calls at 1001-tick
            -- spacing deliver the 7 passes (1 + 6 stalls) that reach the
            -- give-up threshold.
            for i = 1, 15 do
                df_mock.global.cur_year_tick = 500000 + i * 1001
                pl:process_tasks_generic(1)
            end
            check(#pl.tasks_generic == 0, 'stuck dig task deleted after 7 stalled passes')
            check(stuck.status == 'plan', 'stuck room returned to the plan pool')
            check(stuck._dig_gave_up ~= nil, 'give-up timestamp recorded')
            check(block.designation[10][10].dig == TDD.No,
                'stale designations cleared on give-up')
            -- backoff: wantdig refuses the room right after the give-up
            local took = pl:wantdig(stuck)
            check(took == false, 'wantdig refuses a room in give-up backoff')
            -- after the backoff window the room is wanted again
            df_mock.global.cur_year_tick = stuck._dig_gave_up + 12001
            check(pl:wantdig(stuck) == true,
                'wantdig accepts the room after the backoff window')
            df_mock.global.cur_year_tick = 500000
        end

        print('--- r3.12: checkidle guard corridor exemption ---')
        if ok_pl then
            local ok_pri, priorities = pcall(dfhack_mock.run_script_with_env,
                nil, 'df-ai/priorities', { module = true })
            check(ok_pri, 'priorities module loads: ' .. tostring(priorities))
            if ok_pri then
                for x = 0, 15 do
                    for y = 0, 15 do
                        block.tiletype[x][y] = SHAPE.FLOOR
                    end
                end
                local pl2 = Plan.new({})
                local corr = rooms_mod.room.new('corridor',
                    { x = 3, y = 3, z = 100 }, { x = 3, y = 3, z = 100 },
                    { corridor_type = 'corridor' })
                corr.status = 'dig'
                corr.accesspath = {}
                pl2.tasks_generic = { { type = 'dig_room_immediate', room = corr } }
                local bedroom = rooms_mod.room.new('bedroom',
                    { x = 6, y = 6, z = 100 }, { x = 6, y = 6, z = 100 }, {})
                pl2.rooms = { bedroom }
                pl2.priority_rules = priorities.prepare({
                    { name = 'dig all', action = 'dig', match = {} },
                })
                local acted = priorities.checkidle(pl2)
                check(acted == true and #pl2.tasks_generic == 2,
                    'corridor q0 dig does NOT block the rule engine (C++ parity)')
                local pl3 = Plan.new({})
                bedroom.status = 'dig'
                bedroom.queue = 0
                pl3.tasks_generic = { { type = 'dig_room_immediate', room = bedroom } }
                pl3.rooms = { rooms_mod.room.new('bedroom',
                    { x = 8, y = 8, z = 100 }, { x = 8, y = 8, z = 100 }, {}) }
                pl3.priority_rules = priorities.prepare({
                    { name = 'dig all', action = 'dig', match = {} },
                })
                local acted3 = priorities.checkidle(pl3)
                check(acted3 == false and #pl3.tasks_generic == 1,
                    'non-corridor q0 dig still focuses the engine (guard kept)')
            end
        end

        print('--- r3.12: persist module slot + checkpoint rename ---')
        local ok_ai, AI = pcall(dfhack_mock.run_script_with_env,
            nil, 'df-ai', { module = true })
        check(ok_ai, 'df-ai module loads: ' .. tostring(AI))
        if ok_ai then
            check(rawget(AI, 'persist') == nil,
                'AI class no longer defines a persist() method (slot collision gone)')
            check(type(AI.persist_checkpoint) == 'function',
                'AI:persist_checkpoint exists')
            local ok_pers, persist_mod = pcall(dfhack_mock.run_script_with_env,
                nil, 'df-ai/persist', { module = true })
            check(ok_pers and type(persist_mod) == 'table'
                and type(persist_mod.save) == 'function'
                and type(persist_mod.load) == 'function' and not persist_mod.new,
                'persist module is a utility table (save/load, no .new)')
            local saved, old_storage = nil, dfhack_mock.persistent
            dfhack_mock.persistent = {
                saveWorldData = function(key, data)
                    assert(key == 'df-ai-plan')
                    saved = data
                end,
                getWorldData = function() return saved end,
            }
            local rm = dfhack_mock.run_script_with_env(nil, 'df-ai/rooms', {module=true})
            local pos = {x=1, y=2, z=3}
            local hall = rm.room.new('dininghall', pos, pos, {has_users=3})
            hall.zone_id, hall.users = 77, {[421]=true}
            local chair = rm.furniture.new('chair', pos, {has_users=2})
            chair.users[421] = true
            hall.layout = {chair}
            local entry = rm.room.new('corridor', pos, pos)
            hall.accesspath = {entry}
            local ai_obj = setmetatable({
                persist = persist_mod,
                plan = {setup_done=true, rooms={entry, hall}, corridors={entry},
                        fort_entrance=entry, tasks_generic={{type='dig_room', room=entry}}},
                population = {military_min=30, military_max=70},
            }, { __index = AI })
            ai_obj:persist_checkpoint()
            check(saved and saved.military_min == 30,
                'real AI checkpoint writes the plan and population, not the module table')
            local restored = {}
            if saved then
                check(persist_mod.load(restored, rm) and restored.setup_done,
                    'restore using production constructors')
                local h, c = restored.rooms[2], restored.corridors[1]
                check(c == restored.rooms[1] and c == restored.fort_entrance
                    and c == h.accesspath[1] and c == restored.tasks_generic[1].room,
                    'corridors stay aliases of rooms, not duplicate objects')
                check(h.zone_id == 77 and h.has_users == 3 and h.users and h.users[421]
                    and h.layout[1].users[421] and h.layout[1].has_users == 2,
                    'zone, room and furniture assignments survive reload')
                ai_obj.plan.degraded = true
                ai_obj.plan.rooms = {}
                local before = saved
                ai_obj:persist_checkpoint()
                check(before == saved, 'degraded setup cannot overwrite a usable plan')
            end
            dfhack_mock.persistent = old_storage
            -- without the module: no crash (the r3.10-r3.11 code crashed
            -- here through __index with "attempt to index a function value")
            local ai_bare = setmetatable({ persist = nil, plan = nil },
                { __index = AI })
            local ok_bare, err_bare = pcall(function() ai_bare:persist_checkpoint() end)
            check(ok_bare, 'persist_checkpoint survives a missing persist module: '
                .. tostring(err_bare))
        end

        print('--- r3.12: squad.uniform_ready gone ---')
        do
            local f = io.open('hack/scripts/df-ai/population.lua', 'r')
            local src = f:read('*a')
            f:close()
            check(not src:find('squad%.uniform_ready', 1, false)
                and not src:find('squad.uniform_ready', 1, true),
                'population.lua no longer touches squad.uniform_ready')
            check(src:find('uniform_ready_ids', 1, true) ~= nil,
                'uniform latch moved to a Lua-side table (uniform_ready_ids)')
        end

        print('--- room-value monitor task ---')
        if ok_pl then
            local pl = Plan.new({})
            local r = rooms_mod.room.new('nobleroom',
                { x = 3, y = 3, z = 100 }, { x = 5, y = 5, z = 100 },
                { required_value = 100 })
            r.status = 'finished'
            r.compute_value = function() return 25 end
            local smooth_calls = {}
            function pl:smooth_room(room, engrave)
                smooth_calls[#smooth_calls + 1] = engrave
                return engrave == false -- smoothing pass complete; engraving remains
            end
            local keep, reason = pl:monitor_room_value(r)
            check(keep == false and reason:find('75 too low', 1, true)
                and reason:find('engraving', 1, true),
                'monitor_room_value keeps task and reports value shortfall')
            check(smooth_calls[1] == false and smooth_calls[2] == true,
                'monitor_room_value escalates smoothing then engraving')
            r.compute_value = function() return 100 end
            local keep_done = pl:monitor_room_value(r)
            check(keep_done == true, 'monitor_room_value deletes task at required value')
            r.compute_value = function() return 25 end
            pl.rooms = { r }
            pl:checkroom(r)
            local found = false
            for _, t in ipairs(pl.tasks_generic) do
                if t.type == 'monitor_room_value' and t.room == r then found = true end
            end
            check(found, 'checkroom queues monitor_room_value for low-value room')
        end

        dfhack_mock.maps.getTileBlock = old_getTileBlock
        df_mock.global.cur_year = nil
        df_mock.global.cur_year_tick = nil
    end
end

print(failures == 0 and '=== ALL UNIT TESTS PASS ==='
    or ('=== ' .. failures .. ' FAILURES ==='))
os.exit(failures == 0 and 0 or 1)
