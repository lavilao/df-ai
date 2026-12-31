-- Run from the repository root with lua5.3 test/test_live_resources.lua.
-- These mocks verify counting and pause behavior without launching DF.
local files, scheduled = {}, {}
local world = {units={active={}}, buildings={all={}}, items={all={}}}
local state = {world=world, cur_year=5, cur_year_tick=16800, pause_state=true}
local loaded = true
local env = setmetatable({
    df={global=state, building_type={Bed='Bed', Workshop='Workshop'},
        item_type=setmetatable({}, {__index=function(_, key) return key end})},
    dfhack={
        isMapLoaded=function() return loaded end,
        units={isCitizen=function(unit) return unit.citizen end,
            isAlive=function(unit) return unit.alive end},
        matinfo={decode=function(item)
            if item.metal == nil then return nil end
            return {material={flags={IS_METAL=item.metal}}}
        end},
        onStateChange={},
        timeout=function(delay, unit, callback)
            assert(delay == 1 and unit == "ticks")
            scheduled[#scheduled+1] = callback
        end,
    },
    SC_MAP_LOADED=1, os={time=function() return 12345 end}, print=function() end,
    io={open=function(path, mode)
        if mode == "r" and files[path] == nil then return nil end
        if mode == "w" then files[path] = "" end
        return {write=function(_, ...)
            local parts = {...}
            for index, value in ipairs(parts) do parts[index] = tostring(value) end
            files[path] = (files[path] or "") .. table.concat(parts)
        end, close=function() end}
    end},
}, {__index=_G})
local function run(event)
    return assert(loadfile('test/live_resources.lua', 't', env))(event)
end
local function item(kind, count, flags, metal)
    world.items.all[#world.items.all+1] = {flags=flags or {}, metal=metal,
        getType=function() return kind end, getStackSize=function() return count end}
end
local function building(kind, stage)
    world.buildings.all[#world.buildings.all+1] = {getType=function() return kind end,
        getBuildStage=function() return stage end, getMaxBuildStage=function() return 3 end}
end
local function latest()
    local rows = {}
    for line in files['df-ai-resources.tsv']:gmatch('[^\n]+') do
        local fields = {}
        for field in line:gmatch('[^\t]+') do fields[#fields+1] = field end
        rows[#rows+1] = fields
    end
    local result = {}
    for index, key in ipairs(rows[1]) do
        result[key] = tonumber(rows[#rows][index]) or rows[#rows][index]
    end
    return result, #rows
end
world.units.active = {{citizen=true, alive=true}, {citizen=true, alive=true},
    {citizen=true, alive=false}, {citizen=false, alive=true}}
building('Bed', 3)
building('Bed', 2)
building('Workshop', 3)
building('Workshop', 0)
building('Stockpile', 3)
for kind, count in pairs({DRINK=5, FOOD=9, PLANT=11, MEAT=13, FISH=17,
    FISH_RAW=19, EGG=23, CHEESE=29, SEEDS=31, WOOD=37, BOULDER=43,
    BLOCKS=61, TRAPPARTS=67}) do item(kind, count) end
item('DRINK', 2, {forbid=true, dump=true})
item('WOOD', 41, {in_job=true})
item('BAR', 53, {}, true)
item('BAR', 59, {}, false)
item('BAR', 71)
item('WEAPON', 73)
for _, flag in ipairs({'garbage_collect', 'removed', 'trader', 'in_building',
    'construction'}) do item('DRINK', 100, {[flag]=true}) end
run('start')
assert(state.pause_state == false)
local first = latest()
for key, expected in pairs({event='start', unix=12345, year=5, tick=16800,
    citizens=2, beds=1, workshops=1, drinks=7, meals=9, plants=11, meat=13,
    fish=36, eggs=23, cheese=29, seeds=31, wood=78, stone=43, metal_bars=53,
    blocks=61, mechanisms=67}) do
    assert(first[key] == expected, key .. ' was ' .. tostring(first[key]))
end
state.cur_year_tick = 18000
run('finish')
assert(state.pause_state == true)
local last, row_count = latest()
assert(last.event == 'finish' and last.tick == 18000 and row_count == 3)
state.pause_state = false
run()
assert(state.pause_state == false and latest().event == 'sample')
loaded = false
local before = files['df-ai-resources.tsv']
assert(not pcall(run, 'start'))
assert(files['df-ai-resources.tsv'] == before and state.pause_state == false)
run('prepare')
local callback = env.dfhack.onStateChange['df-ai-resources-ready']
callback(99)
assert(#scheduled == 0 and files['benchmark-ready'] == nil)
callback(env.SC_MAP_LOADED)
assert(#scheduled == 1)
scheduled[1]()
assert(state.pause_state == true and files['benchmark-ready'] == '12345')
assert(files['df-ai-resources.tsv'] == before)
print('Resource observer counting and pause tests passed')
