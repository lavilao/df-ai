-- Passive inventory snapshot for DFHack 0.47.05-r8 and 53.16-r3.
-- Run live_resources prepare at the title screen to pause just after embark.
-- Run live_resources start or live_resources finish on a loaded map.
local event = ({...})[1] or 'sample'
local function snapshot(label)
    assert(dfhack.isMapLoaded(), 'A fortress map must be loaded')
    local keys = {'citizens','beds','workshops','drinks','meals','plants','meat',
        'fish','eggs','cheese','seeds','wood','stone','metal_bars','blocks','mechanisms'}
    local counts = {}
    for _, key in ipairs(keys) do counts[key] = 0 end
    for _, unit in ipairs(df.global.world.units.active) do
        if dfhack.units.isCitizen(unit) and dfhack.units.isAlive(unit) then
            counts.citizens = counts.citizens + 1
        end
    end
    for _, building in ipairs(df.global.world.buildings.all) do
        if building:getBuildStage() == building:getMaxBuildStage() then
            if building:getType() == df.building_type.Bed then counts.beds = counts.beds + 1 end
            if building:getType() == df.building_type.Workshop then counts.workshops = counts.workshops + 1 end
        end
    end
    local types = {DRINK='drinks',FOOD='meals',PLANT='plants',MEAT='meat',
        FISH='fish',FISH_RAW='fish',EGG='eggs',CHEESE='cheese',SEEDS='seeds',
        WOOD='wood',BOULDER='stone',BLOCKS='blocks',TRAPPARTS='mechanisms'}
    for _, item in ipairs(df.global.world.items.all) do
        local flags = item.flags
        if not flags.garbage_collect and not flags.removed and not flags.trader
            and not flags.in_building and not flags.construction then
            local name = df.item_type[item:getType()]
            local key = types[name]
            if name == 'BAR' then
                local material = dfhack.matinfo.decode(item)
                if material and material.material.flags.IS_METAL then key = 'metal_bars' end
            end
            if key then counts[key] = counts[key] + item:getStackSize() end
        end
    end
    local path = 'df-ai-resources.tsv'
    local existing = io.open(path,'r')
    local file = assert(io.open(path,'a'))
    if existing then existing:close()
    else file:write('event\tunix\tyear\ttick\t',table.concat(keys,'\t'),'\n') end
    local values = {label,tostring(os.time()),tostring(df.global.cur_year),tostring(df.global.cur_year_tick)}
    for _,key in ipairs(keys) do values[#values+1] = tostring(counts[key]) end
    local row = table.concat(values,'\t')
    file:write(row,'\n')
    file:close()
    print(row)
end
if event == 'prepare' then
    dfhack.onStateChange['df-ai-resources-ready'] = function(state)
        if state ~= SC_MAP_LOADED then return end
        dfhack.timeout(1,'ticks',function()
            df.global.pause_state = true
            local file = assert(io.open('benchmark-ready','w'))
            file:write(tostring(os.time()))
            file:close()
            print('Resource benchmark ready')
        end)
    end
elseif event == 'start' then
    snapshot(event)
    df.global.pause_state = false
elseif event == 'finish' then
    df.global.pause_state = true
    snapshot(event)
else
    snapshot(event)
end
