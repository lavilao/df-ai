-- Run as a DFHack script before enabling df-ai at the title screen.
-- Append observations only. No changes to stocks, orders, jobs or the clock.
local key = 'df-ai-observer'
local function record(kind, ...)
    local file = assert(io.open('df-ai-survival.tsv', 'a'))
    file:write(df.global.cur_year, '\t', df.global.cur_year_tick, '\t', kind)
    for _, v in ipairs({...}) do file:write('\t', tostring(v)) end
    file:write('\n')
    file:close()
end
local function start()
    local known, uses = {}, {}
    -- Observe assigned jobs in progress. Stage and times_used are sampled
    -- separately to distinguish an assignment from actual workshop use.
    local seen = {}
    local function jobs()
        if not dfhack.isMapLoaded() then return end
        dfhack.timeout(50,'ticks',jobs)
        local link = df.global.world.jobs.list.next
        while link do
            local job = link.item
            link = link.next
            if job and not seen[job.id] and dfhack.job.getWorker(job) then
                local name = df.job_type[job.job_type]
                if name == 'PlantSeeds' or name == 'HarvestPlants' then
                    record(name,job.id,job.pos.x,job.pos.y,job.pos.z)
                elseif name ~= 'ConstructBuilding' then
                    local b = dfhack.job.getHolder(job)
                    if b and df.building_workshopst:is_instance(b) then
                        record('workshop',df.workshop_type[b:getSubtype()],b.id,
                            b.x1,b.y1,b.z,b:getBuildStage(),b:getMaxBuildStage(),
                            name,job.reaction_name,job.id)
                    end
                end
                seen[job.id] = true
            end
        end
    end
    jobs()
    local function sample()
        if not dfhack.isMapLoaded() then return end
        dfhack.timeout(1200, 'ticks', sample)
        local ai = dfhack.script_environment('df-ai').the_ai
        if not ai or not ai.plan or not ai.stocks then return end
        local plan, s = ai.plan, ai.stocks.count_free
        local pop, beds, blocked, suspended = 0, 0, 0, 0
        local reserved, assigned, pending_beds, traps, failures = 0, 0, 0, 0, 0
        for _, r in ipairs(plan.room_category.bedroom or {}) do
            if r.owner and r.owner >= 0 then
                reserved = reserved + 1
                local zone = df.building.find(r.zone_id or -1)
                if zone and df.building_civzonest:is_instance(zone) and zone.assigned_unit_id == r.owner then
                    assigned = assigned + 1
                end
            end
        end
        for _, u in ipairs(dfhack.units.getCitizens()) do
            if dfhack.units.isAlive(u) then
                pop = pop + 1
                if not known[u.id] then record('arrival', u.id) end
                known[u.id] = true
            end
        end
        for id in pairs(known) do
            local u = df.unit.find(id)
            if u and dfhack.units.isDead(u) then
                record('death', id, df.death_type[u.counters.death_cause] or 'unknown')
                known[id] = nil
            end
        end
        for _, b in ipairs(df.global.world.buildings.all) do
            if df.building_workshopst:is_instance(b) and b:getBuildStage() == b:getMaxBuildStage() then
                if uses[b.id] ~= b.times_used then
                    record('uses', df.workshop_type[b:getSubtype()], b.id, b.x1, b.y1, b.z,
                        b:getBuildStage(), b:getMaxBuildStage(), b.times_used)
                    uses[b.id] = b.times_used
                end
            end
            if df.building_bedst:is_instance(b) and b:getBuildStage() == b:getMaxBuildStage() then beds = beds + 1 end
        end
        for _, queue in ipairs{plan.tasks_generic, plan.tasks_furniture} do
            for _, task in ipairs(queue) do
                if queue == plan.tasks_furniture then
                    local kind = task.furniture and task.furniture.type
                    if kind == 'bed' then pending_beds = pending_beds + 1 end
                    if kind == 'cage_trap' then traps = traps + 1 end
                    if tostring(task.last_status):find('failed:', 1, true) then failures = failures + 1 end
                end
                if task.blocked or (task.room and (task.room._dig_stall or 0) >= 3) then blocked = blocked + 1 end
            end
        end
        local link = df.global.world.jobs.list.next
        while link do
            if link.item and link.item.flags.suspend then suspended = suspended + 1 end
            link = link.next
        end
        record('daily', pop, s.food or 0, s.meal or 0, s.drink or 0, s.seeds or 0,
            s.plants or 0, s.barrel or 0, beds, #plan.tasks_generic, #plan.tasks_furniture,
            blocked, suspended, #df.global.world.manager_orders.all)
        record('housing', reserved, assigned, pending_beds, traps, failures)
    end
    record('map')
    sample()
end
dfhack.onStateChange[key] = function(sc)
    if sc == SC_MAP_LOADED then start() end
end
if dfhack.isMapLoaded() then start() end
