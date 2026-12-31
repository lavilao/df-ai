-- test_room_dig.lua — mock tests for the dig -> build pipeline in
-- hack/scripts/df-ai/rooms.lua.
--
-- Runs with PLAIN lua5.3 (same Lua as DFHack 53.16-r3). No DF install:
-- a tiny block map plus typed mocks reproduce DFHack's tile/blocks/
-- designation behavior. Covers:
--
--   1. dig_mode()      — C++ room::dig_mode parity: explicit furniture
--                        digs (absolute Lua coords), channeled rooms,
--                        corridor up/down/updown stair chaining.
--   2. dig()           — C++ room::dig parity: only exact WALLs and
--                        stair/channel designations are marked, stale
--                        Default designations on floors self-heal,
--                        constructions are skipped, existing Digging/
--                        Gathering jobs are left alone, furniture digs.
--   3. is_dug()        — C++ room::is_dug parity: exact-WALL only,
--                        trees/fortifications do NOT freeze a room,
--                        furniture No => hole, Channel must be cut,
--                        ignored furniture is skipped. Shape based, so
--                        stale designations cannot keep a room in 'dig'.
--   4. constructions_done() — corridor true, live bld_id, stale bld_id
--                        rescan by center, otherwise false.
--   5. stuck-in-dig     — simulated plan loop: designated walls mined ->
--                        is_dug flips true; unreachable walls keep the
--                        room false with a reason and nonzero remaining
--                        (what the plan stall detector consumes).
--
-- Usage: lua5.3 test/test_room_dig.lua   (from the repository root)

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
-- Simulated DF / DFHack
-- ============================================================

local S = {
    WALL = 1, FLOOR = 2, OPEN_SPACE = 3, RAMP = 4, STAIR_UP = 5,
    STAIR_DOWN = 6, STAIR_UPDOWN = 7, RAMP_TOP = 8, BROOK_TOP = 9,
    PEBBLES = 10, BOULDER = 11, SAPLING = 12, SHRUB = 13,
    FORTIFICATION = 14, TREE = 15, TWIG = 16, BRANCH = 17,
    TRUNK_BRANCH = 18, ROOT = 19, ENDLESS_PIT = 20,
    BROOK_BED = 21, RIVER_BED = 22,
}
local MAT = { SOIL = 5, STONE = 6, CONSTRUCTION = 99, AIR = 0 }
local DIG = {
    No = 0, Default = 1, DownStair = 2, UpStair = 3, UpDownStair = 4,
    Channel = 5, Ramp = 6,
}

local df = {
    tiletype_shape = S,
    tiletype_material = MAT,
    tile_dig_designation = DIG,
    tiletype = { attrs = {} },
    job_type_class = { Digging = 1, Gathering = 2 },
    job_type = { attrs = {} },
    building = { find = function(id) return nil end },
}
df.job_type.attrs[11] = { type = df.job_type_class.Digging }
df.job_type.attrs[12] = { type = df.job_type_class.Gathering }
df.job_type.attrs[13] = { type = 3 } -- some other job class
-- populated by the tests below; rooms.lua reads these lazily
df.global = {
    world = {
        jobs = { list = {} },
        buildings = { all = {} },
    },
}

-- Tile ids are derived from shape so tests stay readable.
local function tile_for(shape, material)
    local id = shape + (material == MAT.CONSTRUCTION and 1000 or 0)
    df.tiletype.attrs[id] = { shape = shape, material = material }
    return id
end

local tiles = {}      -- 'x,y,z' -> { shape=, material= }
local blocks = {}
local jobs = {}
local buildings = {}
df.global.world.jobs.list = jobs
df.global.world.buildings.all = buildings

local function key(x, y, z) return x .. ',' .. y .. ',' .. z end

local function set_tile(x, y, z, shape, material)
    tiles[key(x, y, z)] = { shape = shape, material = material or MAT.SOIL }
    -- invalidate the cached block so is_dug()/dig() re-read the new shape
    blocks[key(x, y, z)] = nil
end

local function get_block(x, y, z)
    local k = key(x, y, z)
    local b = blocks[k]
    if not b then
        b = { tiletype = {}, designation = {}, occupancy = {}, flags = {} }
        local bx, by = math.floor(x / 16) * 16, math.floor(y / 16) * 16
        for lx = 0, 15 do
            b.tiletype[lx] = {}
            b.designation[lx] = {}
            b.occupancy[lx] = {}
            for ly = 0, 15 do
                local t = tiles[key(bx + lx, by + ly, z)]
                local shape = t and t.shape or S.FLOOR
                local mat = t and t.material or MAT.SOIL
                b.tiletype[lx][ly] = tile_for(shape, mat)
                b.designation[lx][ly] = { dig = DIG.No }
                b.occupancy[lx][ly] = { dig_marked = 0 }
            end
        end
        blocks[k] = b
    end
    return b
end

-- Re-read the tile map into an existing block (simulates mining).
local function refresh_block(x, y, z)
    blocks[key(x, y, z)] = nil
    return get_block(x, y, z)
end

local dfhack = {
    maps = {
        getTileBlock = function(x, y, z)
            if x < 0 or y < 0 or z < 0 then return nil end
            return get_block(x, y, z)
        end,
    },
}

_G.df = df
_G.dfhack = dfhack

local rooms = dofile('hack/scripts/df-ai/rooms.lua')
local room, furniture = rooms.room, rooms.furniture

local function walk_designations(r, fn)
    for z = r.min.z, r.max.z do
        for x = r.min.x, r.max.x do
            for y = r.min.y, r.max.y do
                local b = get_block(x, y, z)
                local lx, ly = x % 16, y % 16
                fn(b.designation[lx][ly], b, x, y, z)
            end
        end
    end
end

-- ============================================================
-- 1. dig_mode (C++ room::dig_mode)
-- ============================================================

do
    local r = room.new('bedroom', { x = 3, y = 3, z = 10 },
        { x = 5, y = 5, z = 10 })
    check(r:dig_mode({ x = 4, y = 4, z = 10 }) == DIG.Default,
        'dig_mode: plain non-corridor room => Default')

    -- Explicit furniture dig wins. Lua stores furniture.pos in ABSOLUTE
    -- map coordinates (blueprint.lua: rec.min + f.x), unlike C++'s
    -- min-relative f->pos.
    table.insert(r.layout, furniture.new('door',
        { x = 4, y = 4, z = 10 }, { dig = DIG.DownStair }))
    check(r:dig_mode({ x = 4, y = 4, z = 10 }) == DIG.DownStair,
        'dig_mode: explicit furniture dig wins (absolute pos)')
    check(r:dig_mode({ x = 3, y = 3, z = 10 }) == DIG.Default,
        'dig_mode: furniture dig does not leak to other tiles')

    local ch = room.new('cistern', { x = 10, y = 10, z = 10 },
        { x = 11, y = 11, z = 10 }, { channeled = true })
    check(ch:dig_mode({ x = 10, y = 10, z = 10 }) == DIG.Channel,
        'dig_mode: channeled room => Channel')

    local corr = room.new('corridor', { x = 20, y = 20, z = 10 },
        { x = 20, y = 20, z = 12 }, { corridor_type = 'corridor' })
    check(corr:dig_mode({ x = 20, y = 20, z = 10 }) == DIG.UpStair,
        'dig_mode: corridor bottom => UpStair')
    check(corr:dig_mode({ x = 20, y = 20, z = 11 }) == DIG.UpDownStair,
        'dig_mode: corridor middle => UpDownStair')
    check(corr:dig_mode({ x = 20, y = 20, z = 12 }) == DIG.DownStair,
        'dig_mode: corridor top => DownStair')

    local flat = room.new('corridor', { x = 30, y = 30, z = 10 },
        { x = 30, y = 30, z = 10 }, { corridor_type = 'corridor' })
    check(flat:dig_mode({ x = 30, y = 30, z = 10 }) == DIG.Default,
        'dig_mode: single-level corridor => Default')
end

-- ============================================================
-- 2. dig() designation rules (C++ room::dig)
-- ============================================================

do
    -- Wall gets Default, floor/open air do not.
    local r = room.new('bedroom', { x = 40, y = 40, z = 10 },
        { x = 41, y = 40, z = 10 })
    set_tile(40, 40, 10, S.WALL, MAT.STONE)
    set_tile(41, 40, 10, S.FLOOR, MAT.SOIL)
    local n = r:dig()
    local b = get_block(40, 40, 10)
    check(n == 1 and b.designation[8][8].dig == DIG.Default,
        'dig: exact WALL designated, floor untouched')
    check(b.flags.designated == true,
        'dig: block flagged designated')
    b = get_block(41, 40, 10)
    check(b.designation[9][8].dig == DIG.No,
        'dig: floor gets no designation')

    -- Stale Default left by old builds on a floor self-heals to No.
    b = get_block(41, 40, 10)
    b.designation[9][8].dig = DIG.Default
    local _, cleared = r:dig()
    check(cleared == 1 and b.designation[9][8].dig == DIG.No,
        'dig: stale Default on floor is cleared')

    -- Construction material is never touched, even if WALL shaped.
    local c = room.new('bedroom', { x = 50, y = 50, z = 10 },
        { x = 50, y = 50, z = 10 })
    set_tile(50, 50, 10, S.WALL, MAT.CONSTRUCTION)
    check(c:dig() == 0 and get_block(50, 50, 10).designation[2][2].dig == DIG.No,
        'dig: CONSTRUCTION wall skipped')

    -- Existing Digging job at the tile is not re-designated.
    local j = room.new('bedroom', { x = 60, y = 60, z = 10 },
        { x = 60, y = 60, z = 10 })
    set_tile(60, 60, 10, S.WALL, MAT.STONE)
    df.global.world.jobs.list[1] =
        { job_type = 11, pos = { x = 60, y = 60, z = 10 } }
    check(j:dig() == 0 and get_block(60, 60, 10).designation[12][12].dig == DIG.No,
        'dig: tile with a Digging job is skipped')
    df.global.world.jobs.list[1] = nil

    -- Other job class does not suppress designation.
    df.global.world.jobs.list[1] =
        { job_type = 13, pos = { x = 60, y = 60, z = 10 } }
    check(j:dig() == 1, 'dig: unrelated job does not suppress')
    df.global.world.jobs.list[1] = nil

    -- Furniture dig: DownStair forced into a wall tile.
    local f = room.new('bedroom', { x = 70, y = 70, z = 10 },
        { x = 70, y = 70, z = 10 })
    set_tile(70, 70, 10, S.WALL, MAT.STONE)
    table.insert(f.layout, furniture.new('stair',
        { x = 70, y = 70, z = 10 }, { dig = DIG.DownStair }))
    f:dig()
    check(get_block(70, 70, 10).designation[6][6].dig == DIG.DownStair,
        'dig: furniture dig applied on wall')
    set_tile(70, 70, 10, S.FLOOR, MAT.STONE)
    check(not f:is_dug(), 'intact floor still needs a down stair')
    set_tile(70, 70, 10, S.STAIR_DOWN, MAT.STONE)
    check(f:is_dug(), 'completed down stair permits construction')
    set_tile(70, 70, 10, S.STAIR_UPDOWN)
    check(f:is_dug(), 'through stair also connects the level below')
    for _,shape in ipairs{S.SHRUB, S.SAPLING, S.PEBBLES, S.STAIR_UP, S.OPEN_SPACE} do
        set_tile(70, 70, 10, shape)
        check(not f:is_dug(), 'down stair must exist before hatch placement, shape ' .. shape)
    end
    set_tile(70, 70, 10, S.SHRUB)
    check(f:dig()==1 and not f:is_dug(), 'designation on shrub is not a finished stair')
    get_block(70,70,10).designation[6][6].dig = DIG.No
    df.global.world.jobs.list[1] = {job_type=11,pos={x=70,y=70,z=10}}
    check(f:dig()==0 and not f:is_dug(), 'miner in transit keeps the hatch waiting')
    df.global.world.jobs.list[1] = nil
    f.layout[1].ignore=true
    check(f:is_dug(), 'ignored layout item does not block a surface room')
end

-- ============================================================
-- 3. is_dug() (C++ room::is_dug)
-- ============================================================

do
    -- All floor => dug (no layout).
    local r = room.new('bedroom', { x = 80, y = 80, z = 10 },
        { x = 81, y = 81, z = 10 })
    for x = 80, 81 do
        for y = 80, 81 do set_tile(x, y, 10, S.FLOOR, MAT.SOIL) end
    end
    local ok, why = r:is_dug()
    check(ok == true and why == nil, 'is_dug: all floor => dug')

    -- One exact WALL blocks and reports a reason.
    set_tile(81, 81, 10, S.WALL, MAT.STONE)
    ok, why = r:is_dug()
    check(ok == false and type(why) == 'string' and why:find('wall'),
        'is_dug: exact WALL => not dug + reason')

    -- Trees / fortifications are basic-Wall but NOT exact WALL: they must
    -- not keep the room in 'dig' forever (the r3.11 surface-room freeze).
    for _, shape in ipairs({ S.TREE, S.TWIG, S.BRANCH, S.TRUNK_BRANCH,
        S.ROOT, S.FORTIFICATION }) do
        set_tile(81, 81, 10, shape, MAT.STONE)
        ok = r:is_dug()
        check(ok == true, 'is_dug: shape ' .. shape .. ' does not block')
    end

    -- Stale designations on dug tiles are irrelevant: shape decides.
    set_tile(80, 80, 10, S.FLOOR, MAT.SOIL)
    get_block(80, 80, 10).designation[0][0].dig = DIG.Default
    check(r:is_dug() == true,
        'is_dug: stale Default designation on floor is ignored')

    -- Furniture tile still wall => not dug.
    set_tile(81, 81, 10, S.WALL, MAT.STONE)
    local f = room.new('bedroom', { x = 80, y = 80, z = 10 },
        { x = 81, y = 81, z = 10 })
    table.insert(f.layout, furniture.new('table',
        { x = 81, y = 81, z = 10 }, {}))
    ok = f:is_dug()
    check(ok == false, 'is_dug: furniture tile still wall => not dug')

    -- Ignored furniture does not run its dig checks. An un-cut Channel
    -- on a FLOOR would fail if it were not ignored.
    table.insert(f.layout, furniture.new('channel',
        { x = 80, y = 80, z = 10 }, { dig = DIG.Channel, ignore = true }))
    set_tile(80, 80, 10, S.FLOOR, MAT.SOIL)
    set_tile(81, 81, 10, S.FLOOR, MAT.SOIL)
    check(f:is_dug() == true,
        'is_dug: ignored furniture Channel check is skipped')

    -- Furniture f.dig == No creates a hole: underlying wall is not checked.
    local h = room.new('bedroom', { x = 90, y = 90, z = 10 },
        { x = 90, y = 90, z = 10 })
    set_tile(90, 90, 10, S.WALL, MAT.STONE)
    table.insert(h.layout, furniture.new('none',
        { x = 90, y = 90, z = 10 }, { dig = DIG.No }))
    check(h:is_dug() == true,
        'is_dug: f.dig == No marks a hole (wall not checked)')

    -- Channel-designated furniture must actually be channeled.
    local c = room.new('cistern', { x = 100, y = 100, z = 10 },
        { x = 100, y = 100, z = 10 })
    table.insert(c.layout, furniture.new('channel',
        { x = 100, y = 100, z = 10 }, { dig = DIG.Channel }))
    set_tile(100, 100, 10, S.FLOOR, MAT.SOIL)
    ok, why = c:is_dug()
    check(ok == false and type(why) == 'string' and why:find('Channel'),
        'is_dug: un-cut Channel furniture => not dug')
    set_tile(100, 100, 10, S.OPEN_SPACE, MAT.AIR)
    check(c:is_dug() == true, 'is_dug: OPEN_SPACE satisfies Channel')

    -- RAMP_TOP is "open" for the Lua port (C++ basic Open).
    set_tile(100, 100, 10, S.RAMP_TOP, MAT.AIR)
    check(c:is_dug() == true, 'is_dug: RAMP_TOP satisfies Channel')
end

-- ============================================================
-- 4. constructions_done()
-- ============================================================

do
    local corr = room.new('corridor', { x = 110, y = 110, z = 10 },
        { x = 110, y = 110, z = 10 }, { corridor_type = 'corridor' })
    check(corr:constructions_done() == true,
        'constructions_done: corridor is always done')

    local shop = room.new('workshop', {x=5,y=5,z=10}, {x=7,y=7,z=10})
    local old_types, old_find = df.building_type, df.building.find
    df.building_type = {Workshop=10}
    local stage = 0
    local b = {id=22, x1=5, y1=5, z=10, getType=function() return 10 end,
        getBuildStage=function() return stage end, getMaxBuildStage=function() return 1 end}
    df.building.find = function() return nil end
    check(not shop:constructions_done(), 'empty workshop footprint is not a workshop')
    buildings[1] = b
    check(not shop:constructions_done(), 'pending workshop job is not complete')
    stage = 1
    check(shop:constructions_done(), 'built workshop is complete')
    buildings[1] = nil
    check(not shop:constructions_done() and shop.bld_id == -1, 'cancelled building can be retried')
    df.building_type, df.building.find = old_types, old_find

    -- Live bld_id -> true.
    local r = room.new('bedroom', { x = 120, y = 120, z = 10 },
        { x = 121, y = 121, z = 10 }, { bld_id = 7 })
    df.building.find = function(id)
        if id == 7 then return { id = 7 } end
        return nil
    end
    check(r:constructions_done() == true,
        'constructions_done: live bld_id => done')

    -- Stale bld_id is cleared and the center rescan finds the building.
    r.bld_id = 8
    -- room:pos() is the min+size/2 center: (120..121) => (121,121)
    buildings[1] = { id = 42, z = 10, centerx = 121, centery = 121 }
    check(r:constructions_done() == true and r.bld_id == 42,
        'constructions_done: stale bld_id rescanned by center')

    -- No layout items at all: the C++ loop over layout finishes and
    -- returns true (nothing to construct).
    local n = room.new('bedroom', { x = 130, y = 130, z = 10 },
        { x = 131, y = 131, z = 10 })
    check(n:constructions_done() == true,
        'constructions_done: no layout => true (nothing to build)')

    -- A layout item that wants a wall over an open floor tile => false.
    local w = room.new('bedroom', { x = 140, y = 140, z = 10 },
        { x = 141, y = 141, z = 10 })
    table.insert(w.layout, furniture.new('wall',
        { x = 140, y = 140, z = 10 }, { construction = 'wall' }))
    set_tile(140, 140, 10, S.FLOOR, MAT.STONE)
    check(w:constructions_done() == false,
        'constructions_done: wall construction over floor => false')
    set_tile(140, 140, 10, S.WALL, MAT.STONE)
    check(w:constructions_done() == true,
        'constructions_done: wall construction present => true')
end

-- ============================================================
-- 5. Rooms stuck in 'dig': simulated plan loop
-- ============================================================

do
    -- A rock room that the miners actually mine must leave 'dig'.
    local r = room.new('bedroom', { x = 140, y = 140, z = 10 },
        { x = 141, y = 141, z = 10 })
    for x = 140, 141 do
        for y = 140, 141 do
            set_tile(x, y, 10, S.WALL, MAT.STONE)
        end
    end
    r.status = 'dig'

    local passes = 0
    local designated_total = 0
    while passes < 10 and r.status == 'dig' do
        passes = passes + 1
        if r:is_dug() then
            r.status = 'dug'
        else
            local n = r:dig()
            designated_total = designated_total + n
            -- DF finishes the jobs: every designated tile becomes floor
            -- and the designation is cleared.
            walk_designations(r, function(des, _b, x, y, z)
                if des.dig ~= DIG.No then
                    set_tile(x, y, z, S.FLOOR, MAT.SOIL)
                    des.dig = DIG.No
                end
            end)
            for x = 140, 141 do
                for y = 140, 141 do refresh_block(x, y, 10) end
            end
        end
    end
    check(r.status == 'dug', 'pipeline: mined rock room reaches dug')
    check(passes == 2, 'pipeline: one dig pass + one confirm pass')
    check(designated_total == 4, 'pipeline: all 4 walls designated')

    -- Already-dug room must not be re-designated.
    local done = room.new('bedroom', { x = 150, y = 150, z = 10 },
        { x = 150, y = 150, z = 10 })
    set_tile(150, 150, 10, S.FLOOR, MAT.SOIL)
    local n1 = done:dig()
    check(n1 == 0, 'pipeline: dug floor gets no designation')
    check(done:is_dug() == true, 'pipeline: dug floor is_dug true')

    -- Unreachable rock never finishes on its own: dig() designates once,
    -- then reports 0 new designations, is_dug stays false with a reason,
    -- and dig_remaining stays > 0. These are the exact signals the plan
    -- stall detector uses to give the room back to the plan pool.
    local stuck = room.new('bedroom', { x = 160, y = 160, z = 10 },
        { x = 161, y = 161, z = 10 })
    for x = 160, 161 do
        for y = 160, 161 do
            set_tile(x, y, 10, S.WALL, MAT.STONE)
        end
    end
    local first = stuck:dig()
    local again = stuck:dig()
    local ok, why = stuck:is_dug()
    check(first == 4 and again == 0,
        'stuck: walls designated once, then no-op')
    check(ok == false and type(why) == 'string',
        'stuck: is_dug false with reason')
    check(stuck:dig_remaining() == 4,
        'stuck: dig_remaining counts all 4 walls')
    local cleared = stuck:clear_dig_designations()
    check(cleared == 4, 'stuck: clear_dig_designations resets all 4')
end

-- ============================================================
-- Summary
-- ============================================================

if failures == 0 then
    print('=== ALL ROOM DIG/BUILD TESTS PASS ===')
else
    print(failures .. ' failure(s)')
    os.exit(1)
end
