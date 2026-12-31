-- test_blueprint_engine.lua — headless end-to-end test of the r3.7
-- blueprint placement engine + priority rule engine.
--
-- Runs with PLAIN lua5.3 (same version DFHack embeds). No DF install:
-- the map is a simulated all-rock world (surface floor at z=SURFACE_Z,
-- solid rock below, open air above) and the REAL blueprint JSON files
-- (plans/generic01.json, rooms/templates/, rooms/instances/) are loaded
-- through a small pure-Lua JSON decoder.
--
-- Usage: lua5.3 test/test_blueprint_engine.lua   (from the repo root)

local SURFACE_Z = 10
local MAP = { x = 96, y = 96, z = 16 }

-- ============================================================
-- Minimal pure-Lua JSON decoder (only what the blueprints need)
-- ============================================================

local json = {}

local function skip_ws(s, i)
    while i <= #s and s:sub(i, i):match('[ \t\r\n]') do i = i + 1 end
    return i
end

local function parse_value(s, i)
    i = skip_ws(s, i)
    local c = s:sub(i, i)
    if c == '{' then
        local t = {}
        i = skip_ws(s, i + 1)
        if s:sub(i, i) == '}' then return t, i + 1 end
        while true do
            i = skip_ws(s, i)
            local k
            k, i = parse_value(s, i)
            i = skip_ws(s, i)
            i = i + 1 -- ':'
            local v
            v, i = parse_value(s, i)
            t[k] = v
            i = skip_ws(s, i)
            local sep = s:sub(i, i)
            i = i + 1
            if sep == '}' then return t, i end
        end
    elseif c == '[' then
        local t = {}
        i = skip_ws(s, i + 1)
        if s:sub(i, i) == ']' then return t, i + 1 end
        while true do
            local v
            v, i = parse_value(s, i)
            t[#t + 1] = v
            i = skip_ws(s, i)
            local sep = s:sub(i, i)
            i = i + 1
            if sep == ']' then return t, i end
        end
    elseif c == '"' then
        local out = {}
        i = i + 1
        while true do
            local ch = s:sub(i, i)
            if ch == '"' then
                i = i + 1
                return table.concat(out), i
            elseif ch == '\\' then
                local esc = s:sub(i + 1, i + 1)
                if esc == 'n' then out[#out + 1] = '\n'
                elseif esc == 't' then out[#out + 1] = '\t'
                else out[#out + 1] = esc end
                i = i + 2
            else
                out[#out + 1] = ch
                i = i + 1
            end
        end
    elseif s:sub(i, i + 3) == 'true' then
        return true, i + 4
    elseif s:sub(i, i + 4) == 'false' then
        return false, i + 5
    elseif s:sub(i, i + 3) == 'null' then
        return nil, i + 4
    else
        local num = s:match('^-?%d+%.?%d*[eE]?[-+]?%d*', i)
        if num then
            return tonumber(num), i + #num
        end
        error('bad JSON at ' .. i .. ': ' .. s:sub(i, i + 20))
    end
end

function json.decode(s)
    local v = parse_value(s, 1)
    return v
end

function json.decode_file(path)
    local f = io.open(path, 'r')
    if not f then return nil, 'not found: ' .. path end
    local s = f:read('*a')
    f:close()
    return json.decode(s)
end

-- ============================================================
-- Simulated DF / DFHack
-- ============================================================

local TILE_ROCK, TILE_FLOOR, TILE_AIR = 1, 2, 3

local df = {}

df.tiletype_shape = {
    WALL = 1, FLOOR = 2, OPEN_SPACE = 3, RAMP = 4, STAIR_UP = 5,
    STAIR_DOWN = 6, STAIR_UPDOWN = 7, RAMP_TOP = 8, BROOK_TOP = 9,
    PEBBLES = 10, BOULDER = 11, SAPLING = 12, SHRUB = 13,
    FORTIFICATION = 14, TREE = 15, TWIG = 16, BRANCH = 17,
    TRUNK_BRANCH = 18, ROOT = 19, ENDLESS_PIT = 20,
    BROOK_BED = 21, RIVER_BED = 22,
}
df.tiletype_material = {
    TREE = 1, POOL = 2, RIVER = 3, BROOK = 4, STONE = 5, MINERAL = 6,
    FEATURE = 7, FROZEN_LIQUID = 8, SOIL = 9,
}
df.tiletype = {
    attrs = {
        [43] = {shape=df.tiletype_shape.WALL,material=df.tiletype_material.SOIL},
        [42] = {shape=df.tiletype_shape.FLOOR,material=df.tiletype_material.RIVER},
        [TILE_ROCK] = { shape = df.tiletype_shape.WALL,
            material = df.tiletype_material.STONE },
        [TILE_FLOOR] = { shape = df.tiletype_shape.FLOOR,
            material = df.tiletype_material.SOIL },
        [TILE_AIR] = { shape = df.tiletype_shape.OPEN_SPACE,
            material = df.tiletype_material.AIR or 0 },
    },
}
df.tile_dig_designation = {
    No = 0, Default = 1, DownStair = 2, UpStair = 3, UpDownStair = 4,
    Channel = 5, Ramp = 6,
}
df.building_type = {
    Bed = 1, Chair = 2, Table = 3, Door = 4, Cabinet = 5, Box = 6,
    Coffin = 7, Statue = 8, Weaponrack = 9, Armorstand = 10, Cage = 11,
    Trap = 12, NestBox = 13, Hive = 14, OfferingPlace = 15,
    DisplayFurniture = 16, TractionBench = 17, Floodgate = 18, Hatch = 19,
    GearAssembly = 20, Rollers = 21, AxleVertical = 22, AxleHorizontal = 23,
    WaterWheel = 24, ScrewPump = 25, ArcheryTarget = 26, Chain = 27,
    Bookcase = 28, Well = 29, Slab = 30, WindowGlass = 31,
    Workshop = 40, Furnace = 41, Stockpile = 42, FarmPlot = 43,
    TradeDepot = 44, Windmill = 45, Civzone = 46,
}
df.trap_type = { CageTrap = 1, Lever = 2, TrackStop = 3, StoneFall = 4 }
df.item_type = {
    BED = 1, CHAIR = 2, TABLE = 3, DOOR = 4, CABINET = 5, BOX = 6,
    COFFIN = 7, STATUE = 8, WEAPONRACK = 9, ARMORSTAND = 10, CAGE = 11,
    TRAPPARTS = 12, CHAIN = 13, QUERN = 14, MILLSTONE = 15,
    TRACTION_BENCH = 16, SPLINT = 17, CRUTCH = 18, FLOODGATE = 19,
    HATCH_COVER = 20, TOOL = 21, INSTRUMENT = 22,
}
df.tool_use = {
    NEST_BOX = 1, HIVE = 2, PLACE_OFFERING = 3, DISPLAY_OBJECT = 4,
    BOOKCASE = 5,
}
df.workshop_type = {
    Carpenters = 1, Farmers = 2, Masons = 3, Craftsdwarfs = 4,
    Jewelers = 5, MetalsmithsForge = 6, MagmaForge = 7, Bowyers = 8,
    Mechanics = 9, Siege = 10, Butchers = 11, Leatherworks = 12,
    Tanners = 13, Clothiers = 14, Fishery = 15, Still = 16, Loom = 17,
    Quern = 18, Kennels = 19, Kitchen = 20, Ashery = 21, Dyers = 22,
    Millstone = 23, Tool = 24, Custom = 25,
}
df.furnace_type = {
    Smelter = 1, WoodFurnace = 2, Kiln = 3, GlassFurnace = 4,
    MagmaSmelter = 5, MagmaKiln = 6, MagmaGlassFurnace = 7,
}

local blocks = {}

local function get_block(x, y, z)
    local bx, by = math.floor(x / 16), math.floor(y / 16)
    local k = bx .. ',' .. by .. ',' .. z
    local b = blocks[k]
    if not b then
        b = { tiletype = {}, designation = {}, occupancy = {},
            flags = {} }
        for lx = 0, 15 do
            b.tiletype[lx] = {}
            b.designation[lx] = {}
            b.occupancy[lx] = {}
            for ly = 0, 15 do
                local tile
                if z > SURFACE_Z then
                    tile = TILE_AIR
                elseif z == SURFACE_Z then
                    tile = TILE_FLOOR
                else
                    tile = TILE_ROCK
                end
                b.tiletype[lx][ly] = tile
                b.designation[lx][ly] = { dig = 0, flow_size = 0 }
                b.occupancy[lx][ly] = { building = 0 }
            end
        end
        blocks[k] = b
    end
    return b
end

local world = { buildings = { all = {} } }

local dfhack = {}
dfhack.maps = {
    getTileBlock = function(x, y, z)
        if x < 0 or y < 0 or z < 0 or x >= MAP.x or y >= MAP.y or z >= MAP.z then
            return nil
        end
        return get_block(x, y, z)
    end,
    getTileSize = function()
        return MAP.x, MAP.y, MAP.z
    end,
}
dfhack.filesystem = {
    listdir = function(dir)
        local ok, p = pcall(function()
            return io.popen('ls -1 "' .. dir .. '" 2>/dev/null'):read('*a')
        end)
        if not ok or not p or p == '' then return nil end
        local out = {}
        for line in p:gmatch('[^\n]+') do
            out[#out + 1] = line
        end
        return out
    end,
}
dfhack.println = function() end
dfhack.printerr = function() end
dfhack.run_script_with_env = function(_, _, name, opts)
    if opts and opts.module then
        return dofile('hack/scripts/' .. name .. '.lua')
    end
end

_G.df = df
_G.dfhack = dfhack
_G.json = json
_G.moduleMode = false
-- modules use require('json') etc.; plain Lua resolves through
-- package.preload, not globals
package.preload['json'] = function() return json end
package.preload['utils'] = function()
    return { normalize = function() end }
end
package.preload['repeat-util'] = function()
    return { scheduleEvery = function() end }
end

-- rooms.lua reads df.tiletype_shape at load: must be set before load ✓

-- ============================================================
-- Load the modules
-- ============================================================

local rooms_mod = dofile('hack/scripts/df-ai/rooms.lua')
local blueprint = dofile('hack/scripts/df-ai/blueprint.lua')
local priorities = dofile('hack/scripts/df-ai/priorities.lua')

local failures = 0
local function check(name, cond, detail)
    if cond then
        print('OK   ' .. name)
    else
        print('FAIL ' .. name .. (detail and (' — ' .. tostring(detail)) or ''))
        failures = failures + 1
    end
end

-- ============================================================
-- 1. Data loading + template x instance merge
-- ============================================================

do
    local plan, variants = blueprint.load_all()
    check('load plan JSON', plan ~= nil and plan.priorities ~= nil
        and #plan.priorities == 67, plan and #plan.priorities)
    check('load blueprint variants', variants ~= nil and #variants >= 80,
        variants and #variants)
    local has_carpenter = false
    local has_food_pile = false
    for _, v in ipairs(variants) do
        if v.type == 'generic01_workshop_3x3' and v.name == 'workshop_carpenters' then
            local ok_ws = false
            local ok_pile = false
            for _, r in ipairs(v.r) do
                if r.workshop_type == 'Carpenters' then ok_ws = true end
                if r.stockpile_type == 'wood' then ok_pile = true end
            end
            has_carpenter = ok_ws and ok_pile
        end
        if v.type == 'generic01_stockpile' and v.name == 'food' then
            for _, r in ipairs(v.r) do
                if r.stockpile_type == 'food' then has_food_pile = true end
            end
        end
    end
    check('instance merge: carpenter workshop + wood pile', has_carpenter)
    check('instance merge: food stockpile', has_food_pile)
end

-- ============================================================
-- 2. Full placement build on the simulated rock world
-- ============================================================

-- A valid entrance alone must never be accepted as a complete fortress.
do
    local load = blueprint.load_all
    blueprint.load_all = function()
        local plan, variants = load()
        for _, rb in ipairs(variants) do
            if rb.type == plan.start then return plan, {rb} end
        end
    end
    local ok, reason = blueprint.build(rooms_mod, {
        entrance = { x = 48, y = 48, z = SURFACE_Z }, map = MAP,
    })
    blueprint.load_all = load
    check('reject start-only layout', not ok and reason:find('missing underground room'), reason)
end

-- The live fortress had hundreds of trap requests and no place to make
-- mechanisms. A workshop count alone cannot distinguish that layout.
do
    math.randomseed(42)
    local load = blueprint.load_all
    blueprint.load_all = function()
        local plan, variants = load()
        local filtered = {}
        for _, rb in ipairs(variants) do
            if rb.name ~= 'workshop_mechanics' then filtered[#filtered+1] = rb end
        end
        return plan, filtered
    end
    local ok, reason = blueprint.build(rooms_mod, {
        entrance = { x = 48, y = 48, z = SURFACE_Z }, map = MAP,
    })
    blueprint.load_all = load
    check('reject a plan without a mechanic', not ok and reason:find('Mechanics'), reason)
end

local function check_core(result, stats)
        local found, outside = {}, 0
        for _, r in ipairs(result) do
            if not r.outdoor and r.max.z < SURFACE_Z then
                if r.type == 'workshop' and r.workshop_type then found[r.workshop_type] = true end
                if r.type == 'farmplot' and r.farm_type == 'food' then found.food = true end
                if r.type == 'bedroom' then found.bedroom = true end
            elseif r.outdoor and r.type == 'farmplot' then outside = outside + 1 end
        end
        check('underground farm and bedroom', found.food and found.bedroom)
        for _, name in ipairs({'Carpenters', 'Masons', 'Kitchen', 'Still', 'Mechanics'}) do
            check('underground workshop ' .. name, found[df.workshop_type[name]])
        end
        check('limited outdoor farming', outside <= 2, outside)
        check('strict placement respects budget', not stats.relaxed and stats.tries <= 1200)
end

local rooms, corridors, fort_entrance, stats
do
    math.randomseed(42)

    -- The enable-time freeze was the map read path: every placement try
    -- re-read hundreds of tiles across the Lua/C++ boundary. Count block
    -- lookups to prove the snapshot reads each block once (96x96x16 = 576
    -- blocks here; the old code made >1.3M lookups for this same build).
    local block_reads = 0
    local orig_get_block = dfhack.maps.getTileBlock
    dfhack.maps.getTileBlock = function(...)
        block_reads = block_reads + 1
        return orig_get_block(...)
    end

    local builder = blueprint.start_build(rooms_mod, {
        entrance = { x = 48, y = 48, z = SURFACE_Z },
        map = MAP,
        z_top = MAP.z - 1,
        log = function(msg) print('LOG] ' .. msg) end,
    })

    -- real-time budget: with a zero budget a step must stop after ONE
    -- coroutine resume, not after the requested 3 resumes. The builder
    -- slices by wall clock (r3.8), so the number of placement tries in a
    -- slice is machine-dependent and must NOT be asserted here.
    builder.time_budget = 0
    local resumes_before = builder.resumes or 0
    builder:step(3)
    check('time budget stops stepping early',
        (builder.resumes or 0) - resumes_before == 1,
        tostring((builder.resumes or 0) - resumes_before) .. ' resumes')

    builder.time_budget = 0.010
    local ok, a, b, c, d = builder:result()
    dfhack.maps.getTileBlock = orig_get_block

    check('block snapshot reads each block once', block_reads <= 600, block_reads)
    check('placement build succeeds', ok, b)
    rooms, corridors, fort_entrance, stats = a, b, c, d
    if ok then
        check_core(rooms, stats)
        check('fort has many rooms', #rooms >= 30, #rooms)
        check('fort has corridors', #corridors >= 5, #corridors)
        check('fort entrance found', fort_entrance ~= nil)
        check('blueprints placed > 10', stats.placed > 10, stats.placed)

        -- reachability invariant: every room's accesspath entries are
        -- ROOM REFERENCES (not numbers); no room is reachable from
        -- itself through a CYCLIC chain (diamonds are fine — shared
        -- ancestors are normal)
        local bad_ap, cycle = 0, 0
        for _, r in ipairs(rooms) do
            for _, ap in ipairs(r.accesspath or {}) do
                if type(ap) ~= 'table' or ap.min == nil then bad_ap = bad_ap + 1 end
            end
        end
        -- Shared ancestors need checking only once, not once per path.
        local on_path, done = {}, {}
        local function walk(room)
            if done[room] then return end
            if on_path[room] then cycle = cycle + 1; return end
            on_path[room] = true
            for _, ap in ipairs(room.accesspath or {}) do walk(ap) end
            on_path[room], done[room] = nil, true
        end
        for _, r in ipairs(rooms) do walk(r) end
        check('accesspath holds room references', bad_ap == 0, bad_ap)
        check('no accesspath cycles', cycle == 0, cycle)

        -- room type census (debug + sanity: a C++-shaped fort has
        -- corridors, workshops, stockpiles, bedrooms)
        local census = {}
        for _, r in ipairs(rooms) do census[r.type] = (census[r.type] or 0) + 1 end
        print('INFO census: ' .. (function()
            local parts = {}
            for k, v in pairs(census) do parts[#parts + 1] = v .. ' ' .. k end
            table.sort(parts)
            return table.concat(parts, ', ')
        end)())
        check('corridors survive remove_unused', (census['corridor'] or 0) >= 5,
            census['corridor'] or 0)
        check('workshops survive remove_unused', (census['workshop'] or 0) >= 3,
            census['workshop'] or 0)
        check('stockpiles survive remove_unused', (census['stockpile'] or 0) >= 3,
            census['stockpile'] or 0)

        -- workshop types resolved to enum numbers
        local ws_enum, ws_str = 0, 0
        for _, r in ipairs(rooms) do
            if r.type == 'workshop' then
                if type(r.workshop_type) == 'number' then ws_enum = ws_enum + 1
                elseif r.workshop_type ~= nil then ws_str = ws_str + 1 end
            end
            if r.type == 'furnace' and type(r.furnace_type) == 'string' then
                ws_str = ws_str + 1
            end
        end
        check('workshops have enum types', ws_enum > 0 and ws_str == 0,
            ws_enum .. ' enum, ' .. ws_str .. ' string')

        -- furniture positions are absolute and inside their room bounds
        -- (room-min-relative semantics check)
        local furn_in_bounds, furn_total = 0, 0
        for _, r in ipairs(rooms) do
            for _, f in ipairs(r.layout) do
                if f.type ~= 'none' then
                    furn_total = furn_total + 1
                    -- +-2: cistern aqueduct floodgates legitimately sit
                    -- 2 tiles outside their room (generic01_well data)
                    if f.pos.x >= r.min.x - 2 and f.pos.x <= r.max.x + 2
                        and f.pos.y >= r.min.y - 2 and f.pos.y <= r.max.y + 2
                        and f.pos.z >= r.min.z - 2 and f.pos.z <= r.max.z + 2 then
                        furn_in_bounds = furn_in_bounds + 1
                    end
                end
            end
        end
        check('furniture positions absolute + in room', furn_total > 50
            and furn_in_bounds == furn_total,
            furn_in_bounds .. '/' .. furn_total)

        -- the start stairwell: at least some stair furniture exists
        local stairs = 0
        for _, r in ipairs(rooms) do
            for _, f in ipairs(r.layout) do
                if f.dig == df.tile_dig_designation.UpDownStair
                    or f.dig == df.tile_dig_designation.DownStair
                    or f.dig == df.tile_dig_designation.UpStair then
                    stairs = stairs + 1
                end
            end
        end
        check('stairwell furniture present', stairs >= 9, stairs)
    end
end

-- ============================================================
-- 3. Priority rule engine on the placed rooms
-- ============================================================

do
    if rooms then
        local plan = blueprint.load_all()
        local rules = priorities.prepare(plan.priorities)
        check('67 rules prepared', #rules == 67, #rules)

        -- room filter matching basics
        local any_stockpile = nil
        for _, r in ipairs(rooms) do
            if r.type == 'stockpile' and not any_stockpile then any_stockpile = r end
        end
        check('food stockpile placed by engine', any_stockpile ~= nil)

        if any_stockpile then
            local m = priorities.room_matches(
                { type = 'stockpile', stockpile_type = 'food', level = 1 },
                any_stockpile)
            check('filter matches food stockpile',
                m == (any_stockpile.stockpile_type == 'food'))
        end

        -- count gate: rules[0] fires when no food stockpile is past plan
        local plan_mock = {
            rooms = rooms,
            tasks_generic = {},
            tasks_furniture = {},
            priority_rules = rules,
            past_initial_phase = false,
            should_search_for_metal = false,
            wanted = {},
            wantdig = function(self, r, q)
                self.wanted[r] = q or 0
            end,
            digroom = function(self, r, imm)
                self.wanted[r] = 'immediate'
            end,
            furnish_room = function() end,
            smooth_room = function() end,
        }
        local acted = priorities.checkidle(plan_mock)
        check('first rule acted (food stockpile dig_immediate)', acted)
        local saw_food = false
        for r, q in pairs(plan_mock.wanted) do
            if r.type == 'stockpile' and r.stockpile_type == 'food'
                and r.level == 1 and q == 'immediate' then
                saw_food = true
            end
        end
        check('food stockpile was queued dig_immediate', saw_food)

        -- latching: second call must not re-fire rule 1 while it works
        plan_mock.tasks_generic = {
            { type = 'dig_room_immediate',
                room = (function()
                    for _, r in ipairs(rooms) do
                        if r.type == 'stockpile' and r.stockpile_type == 'food' then
                            return r
                        end
                    end
                end)() },
        }
        local before = {}
        for r in pairs(plan_mock.wanted) do before[r] = true end
        priorities.checkidle(plan_mock)
        local refired = false
        for r in pairs(plan_mock.wanted) do
            if not before[r] then refired = true end
        end
        check('working rule latched (no duplicate queue)', not refired)
    end
end

-- ============================================================
-- 4. add_task dedup (uses the real Plan)
-- ============================================================

do
    local plan_mod = dofile('hack/scripts/df-ai/plan.lua')
    local p = plan_mod.new({ stocks = nil })
    local fake_room = { type = 'corridor' }
    local fake_furn = { type = 'cage_trap' }
    p:add_task('furnish', fake_room, fake_furn)
    p:add_task('furnish', fake_room, fake_furn)
    p:add_task('furnish', fake_room, fake_furn)
    check('add_task dedups furnish', #p.tasks_furniture == 1, #p.tasks_furniture)
    p:add_task('want_dig', fake_room)
    p:add_task('want_dig', fake_room)
    check('add_task dedups generic', #p.tasks_generic == 1, #p.tasks_generic)

    local order = {}
    local function room(kind, parent)
        return {type=kind, status='plan', min={x=0,y=0,z=1}, accesspath={parent},
            dig=function() order[#order+1] = kind return 1 end}
    end
    local access = room('corridor')
    local shop = room('workshop', access)
    p:digroom(shop, true)
    check('designate access before workshop', table.concat(order, ',') == 'corridor,workshop')

    local inside, outside = room('farmplot'), room('farmplot')
    inside.outdoor, outside.outdoor = false, true
    p.ai.population = {}
    p.room_category.farmplot = {outside, inside}
    p:getdiningroom(7)
    check('first citizens only request indoor plots', inside.queue_dig and not outside.queue_dig)
    p.past_initial_phase = true
    p:getdiningroom(8)
    check('later expansion can request outdoor plots', outside.queue_dig)

    local first, second = room('bedroom'), room('bedroom')
    local mock = {rooms={first, second}, tasks_generic={}, tasks_furniture={},
        priority_rules=priorities.prepare({{action='dig', match={type='bedroom'}}}),
        wantdig=function(_, r) r.tried = true return r == second end}
    check('skip refused dig requests', priorities.checkidle(mock) and first.tried and second.tried)
end

do
    local function hall(x)
        return rooms_mod.room.new('corridor',{x=x,y=20,z=8},{x=x+2,y=22,z=8},{corridor_type='corridor'})
    end
    local a,b = hall(20),hall(24)
    local p = {interior={},no_room={},no_corridor={},corridor={},room_connect={},map=MAP}
    local halls,rooms = {a,b},{a,b}
    a.layout[1] = rooms_mod.furniture.new('none',{x=22,y=20,z=8},{dig=df.tile_dig_designation.UpStair})
    b.layout[1] = rooms_mod.furniture.new('door',{x=24,y=21,z=8})
    local function doors() blueprint.add_extra_doors(p,rooms,halls,rooms_mod) end
    b.accesspath = {a}
    doors()
    check('skip short accesspaths',#rooms==2)
    b.accesspath = {}
    local wall = get_block(23,22,8).designation[7][6]
    wall.water_table = true
    doors()
    check('skip aquifer, stairs and occupied edges',#rooms==2)
    wall.water_table = false
    doors()
    doors()
    check('one extra door only on the free wall with both dependencies',#rooms==3 and #halls==3
        and rooms[3].min.x==23 and rooms[3].min.y==22 and #rooms[3].accesspath==2
        and rooms[3].layout[1].type=='door' and rooms[3].build_when_accessible)
    local shop = hall(28)
    shop.type='workshop'
    rooms[#rooms+1] = shop
    doors()
    check('workshop cannot serve as corridor',#rooms==4)

    local origin = {x=10,y=12,z=9}
    local river = get_block(8,12,9)
    river.tiletype[8][12],river.designation[8][12].flow_size = 42,7
    local route,plug = blueprint.river_route(p,origin,'well')
    check('intake stops before sealed riverbank',route and #route==1 and plug.x==9 and plug.rx==8)
    get_block(10,12,9).designation[10][12].water_table = true
    check('no route through wet entrance',not blueprint.river_route(p,origin,'well'))
    get_block(10,12,9).designation[10][12].water_table = false
    river.tiletype[8][12],river.designation[8][12].flow_size = TILE_ROCK,0
    check('landlocked well cannot register an intake',not blueprint.river_route(p,origin,'well'))

    local parent = hall(35)
    parent.status = 'finished'
df.global = df.global or {}
    local old = df.global.world
    df.global.world = {map={x_count=96,y_count=96}}
    local plan = {corridors={parent},rooms={parent}}
    local tile = get_block(35,20,8)
    tile.tiletype[3][4]=TILE_FLOOR
    for _,kind in ipairs{'bedroom','dininghall','workshop'} do
        local r = blueprint.extension(plan,rooms_mod,kind,df.workshop_type.Still)
        check('connected '..kind..' preserves existing rooms',r and r.accesspath[1]==parent and
            r.layout[1].type=='door' and plan.rooms[1]==parent and parent.status=='finished')
    end
    tile.tiletype[3][4]=TILE_ROCK
    check('changed terrain prevents expansion',not blueprint.extension(plan,rooms_mod,'bedroom'))
    df.global.world = old
end

do
    -- handle_special_exits (#13): a safe aqueduct registers its route,
    -- an unreachable or unknown '_' exit discards the whole instance
    local function exit_rec(exit_name, cistern_type)
        local sibs = { {}, {} }
        local rec = {
            data = { exits = { { exit_name, 0, 0, 0 } }, cistern_type = cistern_type },
            min = { x = 10, y = 12, z = 9 },
            rb = { type = 'cistern', tmpl_name = 'reserve', name = 'r1' },
            inst = { rooms = sibs },
        }
        return rec, sibs
    end
    local function exit_placer(recs)
        return { rooms = recs, map = MAP, interior = {}, corridor = {},
            no_room = {}, no_corridor = {}, log = function() end }
    end
    local river = get_block(8, 12, 9)
    river.tiletype[8][12], river.designation[8][12].flow_size = 42, 7
    local rec, sibs = exit_rec('_aqueduct_to_river', 'reserve')
    blueprint.handle_special_exits(exit_placer({ rec }))
    check('safe aqueduct exit registers route and intake',
        rec.route and #rec.route == 1 and rec.intake.x == 9 and rec.intake.rx == 8
        and not sibs[1].removed and not sibs[2].removed)
    river.tiletype[8][12], river.designation[8][12].flow_size = TILE_ROCK, 0
    local rec2, sibs2 = exit_rec('_aqueduct_to_river', 'reserve')
    blueprint.handle_special_exits(exit_placer({ rec2 }))
    check('landlocked aqueduct exit discards instance',
        not rec2.route and sibs2[1].removed and sibs2[2].removed)
    local rec3, sibs3 = exit_rec('_sewer_to_nowhere', 'reserve')
    blueprint.handle_special_exits(exit_placer({ rec3 }))
    check('unknown special exit discards instance',
        not rec3.route and sibs3[1].removed and sibs3[2].removed)
end

-- Rebuild the same start on independent terrains with the real templates.
do
    local function tile(x,y,z,t)
        local b=get_block(x,y,z)
        b.tiletype[x%16][y%16]=t
        return b.designation[x%16][y%16]
    end
    local function patch(x)
        for i=x-1,x+1 do for y=39,41 do tile(i,y,9,43) end end
    end
    local function terrain(name,expected_x,expect_farm)
        math.randomseed(42)
        local ok,result,_,entry=blueprint.build(rooms_mod,{entrance={x=48,y=48,z=10},map=MAP})
        check(name..' layout',ok,result)
        if not ok then return end
        local c=entry:pos()
        check(name..' entrance',c.x==expected_x and c.y==48,c.x..','..c.y)
        local farm
        for _,r in ipairs(result) do
            if r.room_record and r.room_record.rb.type=='starter_farm' then farm=r end
        end
        if expect_farm then
            local door=farm and farm.layout[1]
            local parent=farm and farm.accesspath[1]
            check(name..' 3x3 soil plot has direct, dry food-store access',farm and parent
                and parent.stockpile_type=='food' and door and door.type=='door'
                and door.pos.x==expected_x and door.pos.y==parent.min.y-1 and door.pos.z==9
                and farm.max.y==door.pos.y-1 and farm.min.x==expected_x-1 and farm.max.x==expected_x+1
                and farm.min.y==39 and farm.max.y==41)
        else
            check(name..' dry stone keeps a below-ground farm',not farm and (function()
                for _,r in ipairs(result) do
                    if r.type=='farmplot' and not r.outdoor and r.farm_type=='food' then return true end
                end
            end)())
        end
    end
    blocks={}
    patch(48);patch(53)
    terrain('equal resources favor short hauling',48,true)
    blocks={}
    patch(48);patch(53)
    tile(48,41,9,43).water_table=true
    terrain('aquifer rules out closer soil',53,true)
    blocks={}
    patch(48);patch(53)
    tile(60,48,10,42).flow_size=7
    terrain('nearby river outside footprint',53,true)
    blocks={}
    for x=47,49 do tile(x,48,8,43) end
    terrain('masonry stone near shaft',53,false)
end

print('=== ' .. (failures == 0 and 'ALL BLUEPRINT-ENGINE TESTS PASS'
    or failures .. ' FAILURES') .. ' ===')
os.exit(failures == 0 and 0 or 1)
