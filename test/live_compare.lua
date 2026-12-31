-- Passive observer for DFHack 0.47.05-r8 and 53.16-r3.
-- Run once at the title screen or on a loaded map. Uses identical counters
-- for both versions instead of comparing the bots' different stock filters.
local legacy = dfhack.getDFVersion():find('0.47.05',1,true)
local function write(event,...)
    local f=assert(io.open('df-ai-compare.tsv','a'))
    f:write(df.global.cur_year,'\t',df.global.cur_year_tick,'\t',event)
    for _,v in ipairs({...}) do f:write('\t',tostring(v)) end
    f:write('\n')
    f:close()
end
local function start()
    local last,day
    local function sample()
        if not dfhack.isMapLoaded() then return end
        local world=df.global.world
        local id=legacy and df.global.ui.follow_unit or df.global.plotinfo.follow_unit
        if last~=id then
            local u=df.unit.find(id)
            local j=u and u.job.current_job
            write('camera',id,j and df.job_type[j.job_type] or '-')
            last=id
        end
        local today=df.global.cur_year*336+math.floor(df.global.cur_year_tick/1200)
        if today~=day then
            day=today
            local pop,beds,shops,drinks,meals=0,0,0,0,0
            for _,u in ipairs(world.units.active) do
                if dfhack.units.isCitizen(u) and dfhack.units.isAlive(u) then pop=pop+1 end
            end
            for _,b in ipairs(world.buildings.all) do
                if b:getBuildStage()==b:getMaxBuildStage() then
                    if b:getType()==df.building_type.Bed then beds=beds+1 end
                    if b:getType()==df.building_type.Workshop then shops=shops+1 end
                end
            end
            for _,i in ipairs(world.items.all) do
                if not i.flags.garbage_collect and not i.flags.removed then
                    if i:getType()==df.item_type.DRINK then drinks=drinks+i:getStackSize() end
                    if i:getType()==df.item_type.FOOD then meals=meals+i:getStackSize() end
                end
            end
            local orders=legacy and world.manager_orders or world.manager_orders.all
            write('daily',pop,beds,shops,drinks,meals,#orders)
        end
        dfhack.timeout(100,'ticks',sample)
    end
    sample()
end
dfhack.onStateChange['df-ai-compare']=function(sc)
    if sc==SC_MAP_LOADED then start() end
end
if dfhack.isMapLoaded() then start() end
