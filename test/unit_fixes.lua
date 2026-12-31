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
    function proxy:insert(at, value)
        assert(at == '#')
        store[n], n = value, n+1
    end
    function proxy:erase(i)
        assert(i>=0 and i<n)
        for j=i,n-1 do store[j]=store[j+1] end
        n=n-1
    end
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
print('--- Automatic embark ---')
do
    local Embark = dfhack_mock.run_script_with_env(nil, 'df-ai/embark', {module = true})
    local config = {random_embark = true, embark_mode = 'finder', world_size = 1,
        world_history = 2, world_minerals = 3, embark_options = {DimensionX = 3,
        DimensionY = 2, AquiferLight = 0, AquiferHeavy = 0, Savagery = 0, Soil = 2}}
    local bot = Embark.new({config = config})
    local labels = {}
    dfhack_mock.screen = {
        getWindowSize = function() return 128, 64 end,
        readTile = function(col, row) return {ch = (labels[row] or ''):byte(col + 1)} end,
    }
    keys_sent = {}
    cur_screen_mock = {}
    check(not bot:dismiss_popup() and #keys_sent == 0,
        'no arrival button: no blind click')
    labels[41] = '                         Okay'
    bot:dismiss_popup()
    check(df_mock.gps.mouse_y == 41 and keys_sent[#keys_sent] == '_MOUSE_L',
        'arrival uses the visible Okay button in the lower half')
    labels = {[34] = '                                                            More     '}
    local world = df_mock.global.world
    local old_status = world.status
    world.status = {popups={{},{}}}
    check(bot:dismiss_popup() and df_mock.gps.mouse_y == 34 and df_mock.gps.mouse_x == 61,
        'stacked appointments advance through the More button')
    world.status.popups[2] = nil
    check(not bot:dismiss_popup(), 'last popup waits for Okay')
    world.status = old_status
    labels = {}
    local previous_state, previous_data = world.worldgen_status, world.world_data
    cur_screen_mock = {mode=0, menu_line_id=dfvec({1,2,3})}
    labels[35] = 'Start new game in existing world'
    labels[38] = 'Create new world'
    bot:handle_title(cur_screen_mock)
    check(df_mock.gps.mouse_y == 35, 'selects an existing world by its 53.16 label')
    labels, keys_sent = {}, {}
    world.worldgen_status = {state = 0}
    world.world_data = {world_width = 33, world_height = 33}
    local screen = {doing_simple_params = 1}
    cur_screen_mock = screen
    labels[60] = '    Create world'
    labels[25] = '              Okay'
    bot:handle_new_region(screen)
    check(df_mock.gps.mouse_y == 25 and not screen.simple_history, 'welcome blocks world creation')
    labels[25] = nil
    bot:handle_new_region(screen)
    check(screen.simple_history == 2 and screen.simple_world_size == 1 and screen.simple_minerals == 3
        and df_mock.gps.mouse_y == 60, 'worldgen applies settings before clicking Create world')
    world.worldgen_status.state = 10
    bot:handle_new_region(screen)
    check(#keys_sent == 2, 'finalization does not click before Play now appears')
    labels = {[22] = '   Play now!'}
    bot:handle_new_region(screen)
    bot:handle_new_region(screen)
    check(#keys_sent == 3 and df_mock.gps.mouse_y == 22 and bot.export_pending,
        'world report accepted once and export expected')
    screen = {find_block_x = -1, setting_up_map_timer = 0, animating_quick_start_timer = 0,
        find_param = {}, find_missed_param = {}, find_results = -1}
    cur_screen_mock = screen
    local help = df_mock.global.game.main_interface.help
    help.open = true
    labels = {[17] = 'Start tutorial', [21] = 'Skip tutorial', [61] = 'Find embark location'}
    bot:handle_site(screen)
    check(df_mock.gps.mouse_y == 21, 'finder skips tutorial instead of picking a random map')
    config.embark_mode = 'quick'
    Embark.new({config = config}):handle_site(screen)
    check(df_mock.gps.mouse_y == 17, 'explicit quick mode uses the visible tutorial button')
    config.embark_mode = 'finder'
    help.open = false
    bot:handle_site(screen)
    check(df_mock.gps.mouse_y == 61, 'opens finder from bottom bar')
    screen.doing_site_finder = true
    labels = {[37] = ' Begin'}
    bot:handle_site(screen)
    check(screen.find_param.DimensionX == 3 and screen.find_param.DimensionY == 2
        and screen.find_param.Savagery == 0 and screen.find_param.AquiferHeavy == 0
        and screen.find_param.Soil == 2 and screen.find_param.Rain == -1, 'finder options match config')
    screen.find_block_x, screen.find_results = 0, 1
    bot:handle_site(screen)
    check(not bot.target and #keys_sent == 7, 'no duplicate clicks during search')
    screen.find_block_x, screen.find_block_y, screen.find_results = -1, 0, 1
    screen.find_missed_param.Soil = true
    screen.find_ax, screen.find_ay = 15, 17
    screen.find_mm_sx, screen.find_mm_sy = 6, 11
    screen.find_mm_ex, screen.find_mm_ey = 8, 12
    bot:handle_site(screen)
    check(screen.zoom_cent_x == 246 and screen.zoom_cent_y == 283 and screen.embark_dx == 3
        and screen.embark_dy == 2, 'partial match with missed soil uses native local offsets')
    labels = {[56] = 'Click "Embark" to place', [61] = '         Embark    Show elevation'}
    bot:handle_site(screen)
    check(df_mock.gps.mouse_y == 61, 'clicks Embark button instead of instruction text')
    screen.choosing_embark = true
    screen.location = {embark_pos_min = {x = 245, y = 283}, embark_pos_max = {x = 248, y = 284}}
    bot:handle_site(screen)
    check(#keys_sent == 8, 'waits for exact site preview')
    screen.location.embark_pos_min.x = 246
    bot:handle_site(screen)
    bot:handle_site(screen)
    check(#keys_sent == 9 and df_mock.gps.mouse_x == 64 and df_mock.gps.mouse_y == 32,
        'confirms exact rectangle only once')
    screen.find_missed_param.AquiferHeavy = true
    bot:reset()
    screen.doing_site_finder = true
    labels = {[37] = ' Begin'}
    bot:handle_site(screen)
    bot:handle_site(screen)
    check(bot.retry_pending and screen.find_param.Soil == -1 and screen.find_param.AquiferHeavy == 0
        and screen.find_param.Savagery == 0, 'retry drops soft preferences, not safety filters')
    bot:handle_site(screen)
    check(bot.stopped and not bot.target, 'rejects an unmatched aquifer preference')
    bot:reset()
    config.embark_allow_wilderness = true
    screen.find_missed_param.Savagery = true
    bot:handle_site(screen)
    bot:handle_site(screen)
    check(screen.find_param.Savagery == 1 and screen.find_param.AquiferHeavy == 0,
        'optional wilderness fallback keeps aquifer constraints')
    world.worldgen_status, world.world_data = previous_state, previous_data
    dfhack_mock.screen = nil
end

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
    s.trim_stalled_orders = function() ran.trim = true end
    local ok_u = pcall(function() s:update() end)
    check(ok_u, 'stocks update survives a crashing phase')
    check(ran.needs and ran.plants and ran.trim,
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
    local plot = {plant_id={[0]=-1,-1,-1,-1}, stage=0,
        getBuildStage=function(self) return self.stage end, getMaxBuildStage=function() return 1 end}
    local room = {type='farmplot', bld_id=5, min={x=1,y=2}, pos=function() return {} end}
    local farm = Stocks.new({plan={rooms={room}}})
    farm.plant_edible = function() return true end
    local old_find, old_plot, old_cmd = df_mock.building, df_mock.building_farmplotst, dfhack_mock.run_command_silent
    df_mock.building = {find=function() return plot end}
    df_mock.building_farmplotst = {is_instance=function() return true end}
    df_mock.global.world.items = {all=dfvec({})}
    df_mock.global.world.raws.plants.all = dfvec({{id='PLUMP',flags=flags}})
    farm:farm_setup()
    check(plot.plant_id[0] == -1, 'no planting before field construction finishes')
    plot.stage = 1
    dfhack_mock.run_command_silent = function() return 'autofarm: on\n' end
    farm:farm_setup()
    check(plot.plant_id[0] == -1, 'autofarm retains crop control')
    dfhack_mock.run_command_silent = function() return 'autofarm: off\n' end
    farm:farm_setup()
    check(plot.plant_id[0] == -1, 'missing seeds leave plot fallow')
    local function stack(kind, amount, forbidden)
        return {getType=function() return df_mock.item_type[kind] end, stack_size=amount,
            flags={forbid=forbidden}, mat_type=1, mat_index=0}
    end
    df_mock.global.world.items.all = dfvec({stack('SEEDS', 12), stack('SEEDS', 8, true),
        stack('PLANT', 5), stack('DRINK', 10), stack('LIQUID_MISC', 15)})
    farm._plant_memo = {['1:0']=0}
    farm:farm_setup()
    for season=0,3 do check(plot.plant_id[season]==0, 'crop zero in season '..season) end
    local seeds, grown = farm:plant_census()
    check(seeds[0] == 12 and grown[0] == 5, 'farm census counts usable stack sizes')
    -- Real item flags reject removed members instead of returning nil.
    for _, item in ipairs(df_mock.global.world.items.all) do
        setmetatable(item.flags, {__index=function(_, key)
            if key == 'in_chest' then error('item_flags.in_chest no longer exists') end
        end})
    end
    farm:count_stocks()
    check(farm.count_free.drink == 10, 'miscellaneous liquids are not drink stocks')
    check(farm.count_free.seeds == 12 and farm.count_free.plants == 5,
        '53.16 stocks count usable supplies without reading removed flags')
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
    local saved_pause = df_mock.global.pause_state
    df_mock.global.pause_state = false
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

    local saved_block, saved_unit = dfhack_mock.maps.getTileBlock, df_mock.unit
    local saved = {}
    for _,name in ipairs{'creature_raw','creature_raw_flags','job_type','job_type_class',
            'activity_entry','activity_event_conflictst','conflict_level',
            'syndrome','creature_interaction_effect_body_transformationst'} do
        saved[name] = {df_mock[name]}
    end
    dfhack_mock.maps.getTileBlock = function(x)
        local des = make_struct({hidden=x==1},{d=true})
        return {designation={[x]={[1]=des}}}
    end
    df_mock.creature_raw_flags = {HAS_ANY_MEGABEAST=1}
    df_mock.creature_raw = {find=function(race)
        return {flags=make_struct({[1]=race==1},{is_set=true})}
    end}
    df_mock.job_type = {Sleep=3,attrs={{type=1},{type=2}}}
    df_mock.job_type_class = {'Digging','Medicine'}
    local units = {}
    for id=1,7 do
        units[id] = {id=id,pos={x=id,y=1,z=1},race=id<=3 and 1 or 2,
            flags1=make_struct({caged=id==2},{skeleton=true}),citizen=id==4 or id==5}
    end
    units[4].job = {current_job={job_type=1}}
    units[5].job = {current_job={job_type=2}}
    df_mock.unit = {find=function(id) return units[id] end}
    df_mock.global.world.units.active = dfvec(units)
    c:stop()
    c:startup()
    c:update()
    check(follow_backing.follow_unit==3, 'visible beast wins, hidden and caged beasts ignored')
    for _=1,39 do c:update() end
    check(follow_backing.follow_unit==3, 'no premature rotation')
    c:update()
    check(follow_backing.follow_unit==5, 'medicine before mining after 2000 ticks')
    for _=1,40 do c:update() end
    check(follow_backing.follow_unit==4, 'rotation skips recent targets')
    local enemy = {conflict_level=2}
    df_mock.conflict_level = {Training=2,Encounter=0}
    df_mock.activity_event_conflictst = {is_instance=function() return true end}
    df_mock.activity_entry = {find=function() return {events=dfvec({{sides=dfvec({{enemies=dfvec({enemy})}})}})} end}
    units[6].activities = dfvec({1})
    c:pick_target()
    check(c.following==3, 'training ignored, return to oldest when everyone is recent')
    enemy.conflict_level=3
    c:pick_target()
    check(c.following==6, 'combat participant followed')
    units[7].syndromes = {active=dfvec({{type=42}})}
    df_mock.syndrome = {find=function() return {ce=dfvec({{}})} end}
    df_mock.creature_interaction_effect_body_transformationst = {is_instance=function() return true end}
    c:pick_target()
    check(c.following==7, 'transformation followed')
    follow_backing.follow_unit=4
    c:follow_unit(3)
    c:stop()
    check(follow_backing.follow_unit==4, 'defense and stop respect a player-selected unit')
    follow_backing.follow_unit,follow_backing.follow_item=-1,100
    c:startup()
    c:update()
    check(follow_backing.follow_item==100 and c.following==-1, 'item tracking takes precedence')
    follow_backing.follow_item=-1
    for _=1,48 do c:update() end
    check(c.following==3, 'bot resumes when the item is released and cooldown expires')
    for _,u in ipairs(units) do u.alive=false end
    c:update()
    check(follow_backing.follow_unit==-1, 'release stale native target with no candidates')
    for name,value in pairs(saved) do df_mock[name]=value[1] end
    dfhack_mock.maps.getTileBlock,df_mock.unit=saved_block,saved_unit
    df_mock.global.world.units.active=df_mock.global.world.units.all

    -- reveal API missing -> the cursor fallback still works on demand
    dfhack_mock.gui.revealInDwarfmodeMap = nil
    follow_backing.follow_unit = -1
    local ok_c3 = pcall(function() c:update() end)
    check(ok_c3, 'camera update survives a missing reveal API')
    local ok_rv = pcall(function() c:reveal(df_mock.unit.find(7)) end)
    check(ok_rv and df_mock.global.cursor.x == 11 and df_mock.global.cursor.z == 3,
        'cursor fallback wrote the followed dwarf position')

    df_mock.global.plotinfo = saved_plotinfo
    df_mock.global.pause_state = saved_pause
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
    check(r.status ~= 'plan' and not r.queue_dig,
        'want_dig converted without waiting for a viewscreen change')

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
    check(#p2.tasks_generic == 2 and p2.tasks_generic[1].retry_at and p2.bg_idx_generic == 3,
        'broken task delayed while check_idle still runs')
    p2.tasks_generic = {}
    p2.bg_idx_generic = 1
    p2:add_task('future_task',nil,nil,42)
    p2:add_task('check_construct')
    p2:process_tasks_generic(2)
    p2:add_task('future_task',nil,nil,42)
    check(#p2.tasks_generic == 0 and #p2.unsupported_tasks == 1
        and p2.unsupported_tasks[1].last_status:match('no generic handler'),
        'unknown task kept once off queue and next task runs')
end

-- ============================================================

-- ============================================================
print('--- Bounded task throughput ---')
do
    local Plan = dfhack_mock.run_script_with_env(nil, 'df-ai/plan', {module=true})
    local p = Plan.new({})
    p.setup_done = true
    local visited, furniture = {}, {}
    for i=1,96 do
        p.tasks_generic[i] = {type='probe', id=i}
        p.tasks_furniture[i] = {type='probe', id=i}
    end
    p._run_generic_task = function(_, t) visited[t.id]=true; return false end
    p._run_furniture_task = function(_, t) furniture[t.id]=true; return false end
    p.search_metal = function() end
    for _=1,4 do p:update() end
    local count, fcount = 0,0
    for _ in pairs(visited) do count=count+1 end
    for _ in pairs(furniture) do fcount=fcount+1 end
    check(count==96 and fcount==96, '96-task queues visited in four updates, without viewscreen changes')
    local old_clock, now, calls = os.clock, 0, 0
    os.clock = function() now=now+0.010; return now end
    p.bg_idx_generic = 1
    p._run_generic_task = function() calls=calls+1; return false end
    local ok, err = pcall(function() p:process_tasks_generic(32) end)
    os.clock = old_clock
    check(ok and calls==1 and p.bg_idx_generic==2,
        '8ms CPU budget yields after expensive task, preserving cursor: '..tostring(err))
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
        local request
        dfhack_mock.buildings.constructBuilding = function(spec)
            request = spec
            return {id=42}
        end
        local field = rooms_mod_r.room.new('farmplot', sp.min, sp.max, {})
        local old_map, old_tile = dfhack_mock.maps.getTileBlock, df_mock.tiletype.attrs[99]
        local soil = {shape=df_mock.tiletype_shape.FLOOR,material=df_mock.tiletype_material.SOIL}
        df_mock.tiletype.attrs[99] = soil
        local block = {tiletype={},designation={},block_events={}}
        for i=0,15 do
            block.tiletype[i],block.designation[i] = {},{}
            for j=0,15 do block.tiletype[i][j],block.designation[i][j] = 99,{flow_size=0} end
        end
        dfhack_mock.maps.getTileBlock = function() return block end
        soil.material = df_mock.tiletype_material.STONE
        check(not pl:try_construct_farmplot(field) and not request,'dry rock needs irrigation')
        local p={x=11,y=11,z=6}
        local pond=rooms_mod_r.room.new('pond',p,p,{temporary=true,bld_id=7})
        pond.workshop_room,pond.is_dug=field,function() return true end
        local flag={keep_filled=false}
        local zone={x1=11,x2=11,y1=11,y2=11,z=6,spec_sub_flag={},zone_settings={pond={flag=flag}},
            getType=function() return df_mock.building_type.Civzone end,
            getSubtype=function() return df_mock.civzone_type.Pond end}
        pl._find_building=function(_,id) if id==7 then return zone end end
        check(not pl:monitor_farm_irrigation(pond) and flag.keep_filled and zone.spec_sub_flag.active,
            'single outlet enables bucket irrigation over dry rock')
        block.designation[11][11].flow_size=1
        pl:check_irrigation()
        check(not flag.keep_filled and not zone.spec_sub_flag.active and not pl.irrigating,
            'a new wet tile promptly stops bucket jobs')
        pl:monitor_farm_irrigation(pond)
        block.designation[11][11].flow_size=2
        pl:check_irrigation()
        check(not flag.keep_filled and not pl:monitor_farm_irrigation(pond) and not flag.keep_filled,
            'depth above one prevents refilling')
        block.designation[11][11].flow_size=0
        pl:monitor_farm_irrigation(pond)
        block.designation[9][10].flow_size=1
        pl:check_irrigation()
        check(not flag.keep_filled and not pl:monitor_farm_irrigation(pond) and not flag.keep_filled,
            'water in an access tile shuts down the pond')
        block.designation[9][10].flow_size=0
        local mud={getType=function() return df_mock.block_square_event_type.material_spatter end,
            mat_type=df_mock.builtin_mats.MUD,amount={}}
        block.block_events={mud}
        for i=10,12 do mud.amount[i]={[10]=25,[11]=25,[12]=25} end
        mud.amount[12][12]=0
        check(not pl:monitor_farm_irrigation(pond) and flag.keep_filled,'eight muddy tiles do not finish a 3x3 plot')
        mud.amount[12][12]=25
        block.designation[11][11].flow_size=1
        pl:check_irrigation()
        check(not flag.keep_filled and not pl:monitor_farm_irrigation(pond),'wait for remaining water to evaporate')
        block.designation[11][11].flow_size=0
        check(pl:monitor_farm_irrigation(pond) and not zone.spec_sub_flag.active,'muddy dry plot retires pond')
        local persist=dfhack_mock.run_script_with_env(nil,'df-ai/persist',{module=true})
        local data=persist.serialize({rooms={field,pond}})
        data.rooms[2].wk=nil
        local restored={}
        check(persist.deserialize(restored,data,rooms_mod_r) and restored.rooms[2].workshop_room==restored.rooms[1],
            'restore missing legacy irrigation reference from unique field beneath outlet')
        data.rooms[3]=data.rooms[1]
        check(persist.deserialize(restored,data,rooms_mod_r) and not restored.rooms[2].workshop_room,
            'ambiguous farm references stay disabled')
        pl._find_building=nil
        block.block_events={}
        soil.material = df_mock.tiletype_material.SOIL
        block.designation[9][10].flow_size = 1
        check(not pl:try_construct_farmplot(field),'wet access blocks plot construction')
        block.designation[9][10].flow_size = 0
        check(pl:try_construct_farmplot(field) and field.bld_id == 42 and not request.abstract
            and request.type == df_mock.building_type.FarmPlot and request.width == 3,
            'farm uses native construction filters instead of an abstract building')
        dfhack_mock.maps.getTileBlock, df_mock.tiletype.attrs[99] = old_map, old_tile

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
        new_citizen = function(_, uid) nc2[#nc2 + 1] = uid return uid == 102 end,
        del_citizen = function(_, uid) dc2[#dc2 + 1] = uid end,
        room_category = { bedroom = { { owner = 102 } } },
    } }
    df_mock.global.world = {
        units = { all = dfvec({ mkunit(101), mkunit(102) }) },
    }
    pop2:update_citizenlist()
    check(pop2._pending_rooms[102] == nil,
        'citizen with a bedroom and dining place is drained from pending')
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

    -- Arrival is modal on dwarfmode itself, independent of pause_state.
    local popups = {{text = 'You have arrived'}}
    df_mock.global.world.status.popups = popups
    local view = {}
    local old_screen, old_type = dfhack_mock.gui.getCurViewscreen, df_mock.viewscreen_dwarfmodest
    local gui = require('gui')
    local old_input = gui.simulateInput
    dfhack_mock.gui.getCurViewscreen = function() return view end
    df_mock.viewscreen_dwarfmodest = {is_instance = function(_, s) return s == view end}
    gui.simulateInput = function(s, key)
        if s == view and key == 'CLOSE_MEGA_ANNOUNCEMENT' then table.remove(popups) end
    end
    check(ai3:unpause() and #popups == 0 and not df_mock.global.pause_state,
        'arrival modal is dismissed even with pause_state false')
    check(not ai3:unpause(), 'no input needed after the popup is gone')
    popups[1] = {text='You have arrived'}
    local old_embark, clicks = ai3.embark, 0
    gui.simulateInput = function() end -- legacy key ignored by DF 53
    ai3.embark = {dismiss_popup=function() clicks=clicks+1; table.remove(popups) end}
    check(ai3:unpause() and #popups == 0 and clicks == 1,
        'mouse confirmation handles the ignored legacy close key')
    popups[1] = {text='You have arrived'}
    ai3.embark.dismiss_popup = function() clicks=clicks+1 end
    check(not ai3:unpause() and #popups == 1 and clicks == 2,
        'ignored input is bounded and is not reported as an unpause')
    dfhack_mock.gui.getCurViewscreen = function() return {} end
    check(not ai3:unpause() and clicks == 2,
        'an unrelated screen is never clicked to dismiss a modal')
    ai3.embark = old_embark
    gui.simulateInput = old_input
    dfhack_mock.gui.getCurViewscreen, df_mock.viewscreen_dwarfmodest = old_screen, old_type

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
    ai3.embark = {export_pending = true}
    ai3:on_state_change(_G.SC_WORLD_UNLOADED)
    check(_G.the_ai == ai3 and _G.ai_enabled and not ai3.embark.export_pending,
        'worldgen export preserves the watcher for exactly one unload')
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

do
    local Plan = dfhack_mock.run_script_with_env(nil,'df-ai/plan',{module=true})
    local planner = Plan.new({})
    local shaft = {type='outpost',missing_down_stair=function() return true end}
    local hatch = {type='hatch',dig=df_mock.tile_dig_designation.DownStair,bld_id=-1}
    check(not planner:try_furnish(shaft,hatch) and hatch._wait_reason=='waiting for excavation',
        'pending hatch task cannot cover an unexcavated shaft after reload')
end

print('--- Bedroom completion ---')
do
    local Plan = dfhack_mock.run_script_with_env(nil,'df-ai/plan',{module=true})
    local planner = Plan.new({})
    local old_zone,old_unit,old_buildings = df_mock.civzone_type,df_mock.unit,dfhack_mock.buildings
    local resident={id=129}
    local zone={assigned_unit_id=-1}
    local assignments=0
    df_mock.civzone_type={Bedroom=92}
    df_mock.unit={find=function(id) if id==resident.id then return resident end end}
    dfhack_mock.buildings={setOwner=function(z,u)
        assignments=assignments+1
        z.assigned_unit_id=u.id
    end}
    local room={type='bedroom',owner=resident.id,status='finished',is_dug=function() return true end}
    local bed={type='bed',makeroom=true}
    local b={getBuildStage=function() return 1 end,getMaxBuildStage=function() return 1 end}
    planner._ensure_room_zone=function() return nil end
    check(not planner:_furnish_check(room,bed,b) and assignments==0,'a bedroom waits for its zone')
    planner._ensure_room_zone=function() return zone end
    check(planner:_furnish_check(room,bed,b) and zone.assigned_unit_id==resident.id,
        'finishing a bed applies the reservation made before excavation')
    zone.assigned_unit_id=130
    check(planner:_furnish_check(room,bed,b) and assignments==1,'rechecks respect existing zone ownership')
    room.type='infirmary'
    planner._ensure_room_zone=function() error('infirmary has no bedroom zone') end
    check(planner:_furnish_check(room,bed,b),'unzonable rooms finish without a civzone')
    df_mock.civzone_type,df_mock.unit,dfhack_mock.buildings=old_zone,old_unit,old_buildings
end

print('--- Manager order scheduling ---')
do
    local compat = dfhack_mock.run_script_with_env(nil, 'df-ai/compat', {module=true})
    local old_order, old_freq, old_world = df_mock.manager_order, df_mock.workquota_frequency_type, df_mock.global.world
    df_mock.manager_order = {new=function() return {status={},frequency=-1} end}
    df_mock.workquota_frequency_type = {OneTime=0, Daily=1}
    local entries = {}
    local vector = {insert=function(_,_,o) entries[#entries+1]=o end}
    df_mock.global.world = {manager_orders={all=vector,manager_order_next_id=5}}
    compat.order_is_valid = function() return true end
    local order = compat.create_order{job_type=10,item_type=4,amount=6}
    check(order.frequency==0 and order.status.validated and not order.status.active,
        'finite manager batch has a valid OneTime schedule and awaits activation')
    check(order.id==5 and order.amount_left==6 and entries[1]==order,
        'scheduled batch is inserted with correct id and quantity')
    local legacy = {frequency=-1,status={active=true},reaction_name=''}
    local daily = {frequency=1,status={active=true},reaction_name=''}
    df_mock.global.world.manager_orders.all = dfvec({legacy,daily})
    local result = compat.sanitize_manager_orders()
    check(result.repaired==1 and legacy.frequency==0 and not legacy.status.active,
        'invalid legacy schedule repaired on load')
    check(daily.frequency==1 and daily.status.active,
        'valid user repeating order remains untouched')
    df_mock.manager_order, df_mock.workquota_frequency_type, df_mock.global.world = old_order, old_freq, old_world
end

do
    local Plan = dfhack_mock.run_script_with_env(nil,'df-ai/plan',{module=true})
    local pl = Plan.new({})
    local closed,open = {closed=true},{closed=false}
    check(pl:gate_action(closed,closed,0,0,true)=='input','dry reserve fills through input')
    check(pl:gate_action(open,closed,6,0,true)=='input','full reserve isolates source before draining')
    check(not pl:gate_action({closing=true},closed,7,0,true),'transitions cannot race another pull')
    check(pl:gate_action(closed,closed,7,0,true)=='output','isolated reserve fills well')
    check(not pl:gate_action(closed,open,5,3,true),'allow water to flow downhill')
    check(pl:gate_action(closed,open,3,3,true)=='output','equal levels trigger isolation before refilling')
    check(pl:gate_action(closed,closed,3,3,true)=='input','refill only after output closes')
    check(pl:gate_action(closed,open,3,6,true)=='output','stop on full cistern')
    check(not pl:gate_action(closed,closed,6,6,true),'full cistern stays isolated')
    check(pl:gate_action(open,closed,nil,0,false)=='input' and not pl:gate_action(closed,closed,0,0,false),
        'unknown water or unsafe corridors never open a gate')
    do
        local shape,dig = df_mock.tiletype_shape,df_mock.tile_dig_designation
        local old_map,old_world = dfhack_mock.maps.getTileBlock,df_mock.global.world
        local blocks = {}
        for z=1,2 do
            blocks[z]={tiletype={{shape.FLOOR},{shape.FLOOR}},
                designation={{{flow_size=0}},{{flow_size=0}}}}
        end
        dfhack_mock.maps.getTileBlock=function(x,y,z) return blocks[z] end
        df_mock.global.world={units={active={}}}
        local basin={cistern_type='well',min={x=1,y=1,z=1},max={x=2,y=1,z=2},
            layout={{pos={x=0,y=1,z=1},dig=dig.UpStair}}}
        local cuts={}
        local planner=Plan.new({})
        planner.dig_tile=function(_,x,y,z,d)
            check(z==2 and y==1 and d==dig.Channel,'only channel the intermediate floor')
            table.insert(cuts,x)
        end
        blocks[1].tiletype[1][1]=shape.EMPTY
        check(not planner:dig_cistern(basin) and #cuts==0,'a hole anywhere in the bottom vetoes excavation')
        blocks[1].tiletype[1][1]=shape.FLOOR
        df_mock.global.world.units.active={{pos={x=2,y=1,z=1}}}
        check(not planner:dig_cistern(basin) and #cuts==0,'wait for workers under the channel')
        df_mock.global.world.units.active={}
        check(not planner:dig_cistern(basin) and #cuts==1 and cuts[1]==2,'start opposite the stair')
        blocks[2].tiletype[2][1]=shape.EMPTY
        check(not planner:dig_cistern(basin) and #cuts==2 and cuts[2]==1,'retreat toward the stair')
        blocks[2].tiletype[1][1]=shape.EMPTY
        check(planner:dig_cistern(basin) and basin.channeled and #cuts==2,'finish after all channels open')
        dfhack_mock.maps.getTileBlock,df_mock.global.world=old_map,old_world
    end
    local old_units = dfhack_mock.units
    dfhack_mock.units={isAlive=function() return true end,isCitizen=function(u) return u.citizen end,
        isInvader=function(u) return u.invader end}
    local function ref(citizen,invader)
        return {getType=function() return df_mock.general_ref_type.CONTAINS_UNIT end,
            getUnit=function() return {citizen=citizen,invader=invader} end}
    end
    local cage = {general_refs={ref(true,false)}}
    check(pl:cage_status(cage)=='citizens','identify trapped citizen')
    table.insert(cage.general_refs,ref(false,true))
    check(pl:cage_status(cage)=='unsafe','mixed cage vetoes rescue')
    cage.general_refs={}
    check(pl:cage_status(cage)=='empty','empty cage finishes rescue')
    local old_item,old_items,old_buildings=df_mock.item,dfhack_mock.items,dfhack_mock.buildings
    local lever={id=30,jobs={},linked_mechanisms={},getType=function() return df_mock.building_type.Trap end,
        getSubtype=function() return df_mock.trap_type.Lever end,
        getBuildStage=function() return 1 end,getMaxBuildStage=function() return 1 end}
    local built={id=314,x1=3,y1=4,z=5,getType=function() return df_mock.building_type.Cage end,
        getBuildStage=lever.getBuildStage,getMaxBuildStage=lever.getMaxBuildStage}
    cage.getType=function() return df_mock.item_type.CAGE end
    cage.general_refs={ref(true,false)}
    df_mock.item={find=function() return cage end}
    dfhack_mock.items={getHolderBuilding=function(i) if i==cage then return built end return i.target end}
    do
        local planner = Plan.new({})
        local inlet,outlet = {type='floodgate',bld_id=40},{type='floodgate',bld_id=41}
        local output = {type='lever',target=outlet,bld_id=30}
        local room = {layout={{type='lever',internal=true,target=inlet,bld_id=31},output}}
        planner.room_category.cistern={{cistern_type='reserve',workshop_room=room,
            intake={},layout={inlet,outlet}},{cistern_type='well',workshop_room=room}}
        local gate = {gate_flags=open,getType=function() return df_mock.building_type.Floodgate end,
            getBuildStage=lever.getBuildStage,getMaxBuildStage=lever.getMaxBuildStage}
        local buildings={[30]=lever,[41]=gate}
        planner._find_building=function(_,id) return buildings[id] end
        lever.linked_mechanisms={{target=gate}}
        local pulled={}
        planner.pull_lever=function(_,f) table.insert(pulled,f) end
        planner:monitor_cistern()
        check(#pulled==1 and pulled[1]==output,'lost input control isolates the well')
        gate.gate_flags={closing=true}
        planner:monitor_cistern()
        gate.gate_flags=closed
        planner:monitor_cistern()
        check(#pulled==1,'missing input never reverses a closing or closed output')
        lever.linked_mechanisms={}
    end
    local released,pulls,links=false,0,0
    dfhack_mock.buildings={deconstruct=function(b) released=b==built end}
    pl._find_building=function(_,id) if id==30 then return lever elseif id==314 then return built end end
    pl.pull_lever=function() pulls=pulls+1 return true,'pull' end
    pl.link_lever=function(_,f,target) links=links+1 return false,'link' end
    local t={room={type='releasecage',include=function() return true end},building_id=314,item_id=1,
        furniture={type='lever',bld_id=30}}
    check(not pl:rescue_caged(t) and links==1 and pulls==0,'secure citizen cage before requesting link')
    lever.linked_mechanisms={{target=built},{target={}}}
    check(not pl:rescue_caged(t) and pulls==0,'foreign mechanism vetoes release')
    lever.linked_mechanisms[2]=nil
    cage.general_refs[2]=ref(false,true)
    check(pl:rescue_caged(t) and pulls==0 and not released,'late hostile occupant vetoes linked lever')
    cage.general_refs[2]=nil
    lever.jobs={{}}
    check(not pl:rescue_caged(t) and pulls==0,'busy lever never gets a duplicate pull')
    lever.jobs={}
    check(not pl:rescue_caged(t) and pulls==1 and not released,'pull only a dedicated linked lever')
    cage.general_refs={}
    check(pl:rescue_caged(t) and pulls==1 and released,'only an empty owned cage is dismantled')
    df_mock.item,dfhack_mock.items,dfhack_mock.buildings=old_item,old_items,old_buildings
    dfhack_mock.units = old_units

    local Stocks = dfhack_mock.run_script_with_env(nil,'df-ai/stocks',{module=true})
    local old_world,old_tick,old_job = df_mock.global.world,df_mock.global.cur_year_tick,dfhack_mock.job
    local s = Stocks.new({plan={rooms={{type='workshop',bld_id=42}}}})
    df_mock.global.cur_year,df_mock.global.cur_year_tick=5,0
    for _,k in ipairs{'drink','meal','coal','block','wood'} do
        s.count_free[k]=s:num_needed(k)+10
        check(s:target(k)==s:num_needed(k),'baseline target '..k)
    end
    df_mock.global.cur_year_tick=1200
    for _,k in ipairs{'drink','meal','coal','block','wood'} do
        s.count_free[k]=s:num_needed(k)+1
        check(s:target(k)>s.count_free[k] and s:target(k)<=2*s:num_needed(k),'early replenishment '..k)
    end
    local old_type,old_find,old_jobs = df_mock.workshop_type,df_mock.building.find,df_mock.job_type
    df_mock.workshop_type={[4]='Still'}
    df_mock.job_type = {CustomReaction=1}
    dfhack_mock.job={assignToWorkshop=function() end}
    local shop = {jobs={},profile={flags={}},getSubtype=function() return 4 end,
        getBuildStage=function() return 3 end,getMaxBuildStage=function() return 3 end}
    df_mock.building.find = function() return shop end
    df_mock.global.world={manager_orders={all={}}}
    s.count_free.plants,s.count_free.barrel=10,1
    local sent=0
    s.workshop_job=function(_,b,k,j,r)
        sent=sent+1
        b.jobs[1]={job_type=j,reaction_name=r}
        return true
    end
    s:run_workshops()
    s:run_workshops()
    check(sent==1,'declining drinks trigger one job before quota is exhausted')
    local order = shop.jobs[1]
    order.amount_left=2
    df_mock.global.world.manager_orders.all={order}
    shop.jobs={}
    s:run_workshops()
    check(sent==1,'pending manager order prevents duplicate brewing')
    df_mock.workshop_type,df_mock.building.find,df_mock.job_type=old_type,old_find,old_jobs
    df_mock.global.world,df_mock.global.cur_year_tick,dfhack_mock.job=old_world,old_tick,old_job
end

do
    -- statue_site (#14): only interior corners of largish rooms, never
    -- corridors/workshops, occupied tiles, doorways or foreign rooms
    local Plan = dfhack_mock.run_script_with_env(nil,'df-ai/plan',{module=true})
    local Rooms = dfhack_mock.run_script_with_env(nil,'df-ai/rooms',{module=true})
    local pl = Plan.new({})
    pl:load_rooms_module()
    pl.rooms = {}
    local old_flags, old_tt = dfhack_mock.maps.getTileFlags, dfhack_mock.maps.getTileType
    local occupied = {}
    dfhack_mock.maps.getTileFlags = function(pos)
        return { hidden = false, flow_size = 0 },
            { building = occupied[pos.x .. ',' .. pos.y .. ',' .. pos.z] or 0 }
    end
    dfhack_mock.maps.getTileType = function() return df_mock.tiletype_shape.FLOOR end
    local function mkrroom(typ, x, y, w, h)
        local r = Rooms.room.new(typ, {x=x,y=y,z=9}, {x=x+w,y=y+h,z=9}, {})
        pl.rooms[#pl.rooms + 1] = r
        return r
    end
    local corr = mkrroom('corridor', 0, 0, 4, 4)
    check(not pl:statue_site(corr), 'no statue in corridors')
    local shop = mkrroom('workshop', 10, 0, 4, 4)
    check(not pl:statue_site(shop), 'no statue in workshops')
    local tiny = mkrroom('bedroom', 20, 0, 1, 4)
    check(not pl:statue_site(tiny), 'no statue in narrow rooms')
    local bed = mkrroom('bedroom', 30, 30, 3, 3)
    local site = pl:statue_site(bed)
    check(site and site.type == 'statue' and site.pos.x == 30 and site.pos.y == 30,
        'statue reserved at first free corner')
    occupied['30,30,9'] = 1
    site = pl:statue_site(bed)
    check(site and site.pos.x == 30 and site.pos.y == 33,
        'occupied corner skipped for next free corner')
    bed.layout[1] = Rooms.furniture.new('door', {x=31,y=33,z=9})
    site = pl:statue_site(bed)
    check(site and site.pos.x == 33 and site.pos.y == 30,
        'door-adjacent corner skipped')
    local foreign = mkrroom('bedroom', 33, 30, 2, 1)
    site = pl:statue_site(bed)
    check(site and site.pos.x == 33 and site.pos.y == 33,
        'corner inside another room skipped')
    dfhack_mock.maps.getTileFlags, dfhack_mock.maps.getTileType = old_flags, old_tt
end

do
    -- blocked task classification and retry (#20)
    local Plan = dfhack_mock.run_script_with_env(nil,'df-ai/plan',{module=true})
    local old_year, old_tick = df_mock.global.cur_year, df_mock.global.cur_year_tick
    df_mock.global.cur_year, df_mock.global.cur_year_tick = 5, 0
    local p = Plan.new({}); p.setup_done = true
    local attempts, other_ran = 0, 0
    local room = {type='workshop', queue=0}
    p.try_construct_workshop = function()
        attempts = attempts + 1
        if attempts == 1 then return false, 'missing materials: blocks' end
        return true
    end
    p.checkrooms = function() other_ran = other_ran + 1 end
    p.tasks_generic = {
        {type='construct_workshop', room=room},
        {type='check_rooms'},
    }
    p.bg_idx_generic = 1
    p:process_tasks_generic(1)
    local t = p.tasks_generic[1]
    check(attempts == 1 and #p.tasks_generic == 2 and t.blocked == 'materials'
        and t.retry_at, 'missing materials marks construct task blocked with cooldown')
    p:process_tasks_generic(1)
    check(other_ran == 1, 'blocked task lets other tasks advance')
    df_mock.global.cur_year_tick = 100
    p.bg_idx_generic = 1
    p:process_tasks_generic(1)
    check(attempts == 1 and t.retry_at, 'blocked task not retried before cooldown')
    df_mock.global.cur_year_tick = 1300
    p.bg_idx_generic = 1
    p:process_tasks_generic(1)
    check(attempts == 2 and #p.tasks_generic == 1
        and p.tasks_generic[1].type == 'check_rooms',
        'blocked task retried after cooldown and removed on success')

    local q = Plan.new({}); q.setup_done = true
    q.try_furnish = function(_, r, f)
        if f.kind == 'labor' then f._wait_reason = 'waiting for construction (1/3)'
        elseif f.kind == 'access' then f._wait_reason = 'waiting for excavation'
        else f._wait_reason = 'waiting for bed' end
        return false
    end
    q.tasks_furniture = {
        {type='furnish', room={}, furniture={kind='labor'}},
        {type='furnish', room={}, furniture={kind='access'}},
        {type='furnish', room={}, furniture={kind='materials'}},
    }
    q.bg_idx_furniture = 1
    q:process_tasks_furniture(3)
    check(q.tasks_furniture[1].blocked == 'labor'
        and q.tasks_furniture[2].blocked == 'access'
        and q.tasks_furniture[3].blocked == 'materials',
        'furniture blocked reason distinguishes labor, access and materials')
    df_mock.global.cur_year, df_mock.global.cur_year_tick = old_year, old_tick
end

do
    -- DFHack automation coordination (#22)
    local AI = dfhack_mock.run_script_with_env(nil,'df-ai',{module=true})
    local commands = {}
    local tool_state = {}
    local fail_enable = nil
    local old_silent, old_cmd = dfhack_mock.run_command_silent, dfhack_mock.run_command
    dfhack_mock.run_command_silent = function(cmd)
        if cmd == 'enable' then
            local out = {}
            local order = {'autolabor','labormanager','autochop','seedwatch','autofarm','autoclothing'}
            for _, name in ipairs(order) do
                out[#out+1] = name .. ': ' .. (tool_state[name] and 'on' or 'off')
            end
            return table.concat(out, '\n') .. '\n'
        end
        return ''
    end
    dfhack_mock.run_command = function(cmd)
        commands[#commands+1] = cmd
        local name = cmd:match('^enable%s+(.+)$')
        if name and name == fail_enable then return 1 end
        if name then tool_state[name] = true end
        return 0
    end
    local function new_ai(overrides)
        local ai = AI:new()
        ai.config.manage_labors = 'autolabor'
        ai.config.dfhack_tools = true
        ai.config.dfhack_tools_autochop = true
        ai.config.dfhack_tools_seedwatch = true
        ai.config.dfhack_tools_autofarm = false
        ai.config.dfhack_tools_autoclothing = false
        for k, v in pairs(overrides or {}) do ai.config[k] = v end
        return ai
    end

    -- all off: enables autolabor, autochop, seedwatch only
    tool_state = {}
    commands = {}
    local ai = new_ai()
    ai:configure_tools()
    local enabled = {}
    for _, c in ipairs(commands) do enabled[c] = true end
    check(enabled['enable autolabor'] and enabled['enable autochop']
        and enabled['enable seedwatch'], 'enables configured automation when off')
    check(not enabled['enable autofarm'] and not enabled['enable autoclothing'],
        'does not enable unconfigured automation')
    check(ai.started_tools and ai.started_tools.autolabor and ai.started_tools.autochop
        and ai.started_tools.seedwatch and not ai.started_tools.autofarm,
        'records which automation df-ai started')
    local first = #commands
    for _, c in ipairs(commands) do
        check(not c:match('^disable'), 'never disables automation')
    end
    local tracked = {}
    for _, c in ipairs(commands) do tracked[c] = true end
    ai:configure_tools()
    local extra = 0
    for _, c in ipairs(commands) do
        if tracked[c] then tracked[c] = nil else extra = extra + 1 end
    end
    check(#commands == first and extra == 0,
        're-running configure_tools does not re-enable started tools')

    -- player already enabled everything: leave settings untouched
    tool_state = {autolabor=true, labormanager=true, autochop=true,
        seedwatch=true, autofarm=true, autoclothing=true}
    commands = {}
    ai = new_ai()
    ai:configure_tools()
    check(#commands == 0 and ai.started_tools ~= nil
        and next(ai.started_tools) == nil,
        'player-enabled automation is preserved untouched')

    -- failed enable is not recorded as started
    tool_state = {}
    commands = {}
    fail_enable = 'autochop'
    ai = new_ai()
    ai:configure_tools()
    check(ai.started_tools.autolabor and not ai.started_tools.autochop
        and ai.tools.autochop == false,
        'failed enable is not recorded as started')
    fail_enable = nil

    -- labormanager choice, respecting an already enabled autolabor
    tool_state = {}
    commands = {}
    ai = new_ai({manage_labors = 'labormanager'})
    ai:configure_tools()
    local lm = false
    for _, c in ipairs(commands) do if c == 'enable labormanager' then lm = true end end
    check(lm, 'manage_labors=labormanager enables the labormanager plugin')
    tool_state = {autolabor = true}
    commands = {}
    ai = new_ai({manage_labors = 'labormanager'})
    ai:configure_tools()
    local replaced = false
    for _, c in ipairs(commands) do
        if c == 'enable labormanager' then replaced = true end
    end
    check(not replaced, 'already enabled autolabor is not replaced by labormanager')

    -- dfhack_tools=false disables bundled helpers but still manages labors
    tool_state = {}
    commands = {}
    ai = new_ai({dfhack_tools = false})
    ai:configure_tools()
    local bundled = false
    for _, c in ipairs(commands) do
        if c:match('autochop') or c:match('seedwatch') then bundled = true end
    end
    check(not bundled, 'dfhack_tools=false skips bundled helpers')
    dfhack_mock.run_command_silent, dfhack_mock.run_command = old_silent, old_cmd
end

do
    -- bounded degraded-setup retries and recovery (#23)
    local Plan = dfhack_mock.run_script_with_env(nil,'df-ai/plan',{module=true})
    local p = Plan.new({}); p.setup_done = true
    p.degraded = true; p.rooms = {}; p.builder = nil
    p.degraded_backoff = 0; p.degraded_cooldown = 1
    p.priority_rules = {}; p.checkroom_idx = 0
    local retries = 0
    p.startup = function() retries = retries + 1 end
    local old_update = p.update
    -- avoid unrelated update work outside the degraded branch
    p.process_tasks_generic = function() end
    p.process_tasks_furniture = function() end
    p.search_metal = function() end
    local function step() p:update() end
    step()
    check(retries == 1 and p.degraded_backoff == 1 and p.degraded_cooldown == 20,
        'degraded setup arms first retry with backoff 1')
    for _ = 1, 19 do step() end
    check(retries == 1, 'degraded setup does not retry before its cooldown')
    step()
    check(retries == 2 and p.degraded_backoff == 2 and p.degraded_cooldown == 40,
        'second retry waits longer (exponential backoff)')
    p.degraded_backoff = 25; p.degraded_cooldown = 1
    step()
    check(p.degraded_backoff == 20 and p.degraded_cooldown == 400,
        'degraded retry backoff is capped at 20')

    -- a successful builder clears degraded and installs the rooms
    p.builder = { result = function()
        local r = {type='corridor', min={x=0,y=0,z=0}, max={x=1,y=1,z=0},
            layout={}, accesspath={}, status='plan', queue=0}
        return true, {r}, {r}, r, {placed=1, tries=1}
    end }
    p:_finish_setup()
    check(not p.degraded and p.degraded_backoff == 0 and p.setup_done
        and #p.rooms == 1 and p.fort_entrance == p.rooms[1],
        'successful retry clears degraded state and preserves rooms')
    p.update = old_update
end

do
    local AI = dfhack_mock.run_script_with_env(nil,'df-ai',{module=true})
    local P = dfhack_mock.run_script_with_env(nil,'df-ai/population',{module=true})
    local ai = AI:new()
    ai.population = P.new(ai)
    local function kill()
        return {units=dfvec({}),histfigs=dfvec({}),delete=function(o) o.deleted=true end}
    end
    df_mock.squad_order_kill_listst = {new=kill,is_instance=function(_,o) return o.units~=nil end}
    local player=kill()
    player.units:insert('#',99)
    local squads={{id=1,positions=dfvec({{occupant=-1}}),orders=dfvec({})},
        {id=2,positions=dfvec({{occupant=22}}),orders=dfvec({player})}}
    df_mock.squad={find=function(id) return squads[id] end}
    df_mock.historical_entity={find=function() return {squads=dfvec({1,2})} end}
    local alerts={list=dfvec({{id=0},{id=8,burrows=dfvec({1})},{id=9}}),civ_alert_idx=0}
    df_mock.global.plotinfo={alerts=alerts}
    df_mock.creature_raw={find=function() return {flags={}} end}
    dfhack_mock.units={isAlive=function() return true end,isOwnCiv=function() return false end,
        isDanger=function() return true end,isVisible=function(u) return u.visible end}
    dfhack_mock.maps.getTileFlags=function(p) return {hidden=p.hidden} end
    local a={id=10,flags1={},pos={},visible=true,hist_figure_id=-1}
    local b={id=11,flags1={},pos={},visible=true,hist_figure_id=101}
    df_mock.global.world={units={active=dfvec({a,b})}}
    ai:tag_enemies()
    ai:tag_enemies()
    local orders=squads[2].orders
    local own=orders[1]
    check(alerts.civ_alert_idx==1 and #squads[1].orders==0 and #orders==2 and #own.units==2,
        'defense sends civilians to safety and assigns visible threats once to staffed squads')
    a.flags1.caged=true
    ai:tag_enemies()
    check(alerts.civ_alert_idx==1 and #own.units==1 and own.units[0]==11 and own.histfigs[0]==101,
        'captured threat cleared without dropping another target or its historical figure')
    b.pos.hidden=true
    ai:tag_enemies()
    check(alerts.civ_alert_idx==0 and #orders==1 and orders[0]==player and #player.units==1 and own.deleted,
        'all clear releases civilians and removes only the defense order')
    b.pos.hidden=false
    ai:tag_enemies()
    alerts.civ_alert_idx=2
    ai:clear_defense({})
    check(alerts.civ_alert_idx==2 and #orders==1, 'shutdown respects a manual change of alert')
end

print(failures == 0 and '=== ALL UNIT TESTS PASS ==='
    or ('=== ' .. failures .. ' FAILURES ==='))
os.exit(failures == 0 and 0 or 1)
