-- Run 'live_checkpoint save' at a live excavation/construction, then
-- 'live_checkpoint check' on reloading the resulting save, before enable.
local json = require('json')
local mode = ...
local file = 'df-ai-checkpoint.json'
local function snapshot()
    local orders = {}
    for _, o in ipairs(df.global.world.manager_orders.all) do
        table.insert(orders, {o.id, o.job_type, o.item_type, o.item_subtype, o.reaction_name})
    end
    local plan = assert(dfhack.persistent.getWorldData('df-ai-plan'))
    return {plan=plan,orders=orders}
end
local function compare(a,b,path)
    if type(a) == 'table' and type(b) == 'table' then
        for k,v in pairs(a) do compare(v,b[k],path .. '.' .. k) end
        for k in pairs(b) do assert(a[k] ~= nil,'extra field at ' .. path .. '.' .. k) end
    else
        assert(a == b, 'mismatch at ' .. path .. ': ' .. tostring(a) .. ' vs ' .. tostring(b))
    end
end
if mode == 'save' then
    local ai = assert(dfhack.script_environment('df-ai').the_ai)
    assert(ai:persist_checkpoint())
    local data = snapshot()
    local digging, building = 0, 0
    for _,r in ipairs(data.plan.rooms) do
        if r.st == 'dig' then digging = digging + 1 end
    end
    for _,b in ipairs(df.global.world.buildings.all) do
        if b:getBuildStage() < b:getMaxBuildStage() then building = building + 1 end
    end
    print('digging rooms', digging, 'unfinished buildings', building)
    assert(digging + building > 0)
    json.encode_file(data,file)
    dfhack.run_command('quicksave')
elseif mode == 'check' then
    local before, after = json.decode_file(file), snapshot()
    compare(before, after, 'save')
    local persist = dfhack.run_script_with_env(nil, 'df-ai/persist', {module=true})
    local rooms = dfhack.run_script_with_env(nil, 'df-ai/rooms', {module=true})
    local plan, pop = {}, {}
    assert(persist.deserialize(plan,after.plan,rooms,pop))
    local rebuilt = persist.serialize(plan,pop)
    for _,k in ipairs{'rooms','corridors','tasks_generic','tasks_furniture','unsupported','fe_room'} do
        compare(after.plan[k],rebuilt[k],k)
    end
    print('Matched', #plan.rooms, 'rooms', #plan.tasks_generic+#plan.tasks_furniture, 'tasks', #after.orders, 'orders')
else qerror('use live_checkpoint save or live_checkpoint check') end
