-- Sigue amenazas y ciudadanos en actividad.
--[====[
df-ai/camera
============

Tags: fort automation

Sigue amenazas y ciudadanos en actividad.

Componente interno de df-ai. Se inicia con el bot mediante enable df-ai.
Usa df-ai enable camera para activar el seguimiento.
Usa df-ai disable camera para dejar la vista libre.
Mover la vista suspende el seguimiento durante 2400 ticks.
]====]
--@module = true
-- DF 53 tracks the selected unit between updates. Only pan on a new pick.
local Camera = {}
Camera.__index = Camera

-- Updated every 50 simulation ticks, matching Camera::update every 2000.
local ROTATE_CALLS, MANUAL_HOLD_CALLS, ANTI_REPEAT = 40, 48, 3

function Camera.new(ai)
    return setmetatable({ai=ai, following=-1, follow_prev={}, enabled=true,
        tick=0, hold_calls=0}, Camera)
end

function Camera:startup()
    self.enabled = self.ai.config.camera ~= false
    if self.ai.config.fps_meter then
        pcall(function() df.global.gps.display_frames = 1 end)
    end
end

function Camera:release_target()
    local info = df.global.plotinfo
    if self.following >= 0 and info.follow_unit == self.following then
        info.follow_unit = -1
    end
    self.following = -1
end

function Camera:stop()
    self:release_target()
    self.enabled, self.hold_calls, self.tick = false, 0, 0
    self.follow_prev = {}
end

-- Lower scores are watched first, as in camera.cpp. Randomize equal scores.
local scores = {Misc=-20, Digging=-50, Building=-35, Hauling=-40,
    LifeSupport=-10, TidyUp=-20, Leisure=-20, Gathering=-30, Manufacture=-10,
    Improvement=-10, Crime=-50, LawEnforcement=-30, StrangeMood=-20,
    UnitHandling=-30, SiegeWeapon=-50, Medicine=-70}
local function job_score(u)
    local job = u.job and u.job.current_job
    if not job then return 0 end
    if job.job_type == df.job_type.Sleep then return 100 end
    local attr = df.job_type.attrs[job.job_type]
    return attr and scores[df.job_type_class[attr.type]] or 0
end

-- A sparring session or a chance encounter is not a fight.
local function in_conflict(u)
    for _,id in ipairs(u.activities or {}) do
        local act = df.activity_entry.find(id)
        for _,event in ipairs(act and act.events or {}) do
            if df.activity_event_conflictst:is_instance(event) then
                for _,side in ipairs(event.sides) do
                    for _,enemy in ipairs(side.enemies) do
                        local level = enemy.conflict_level
                        if level > df.conflict_level.Encounter and level ~= df.conflict_level.Training then
                            return true
                        end
                    end
                end
            end
        end
    end
    return false
end

local function transforming(u)
    for _,active in ipairs(u.syndromes and u.syndromes.active or {}) do
        local syndrome = df.syndrome.find(active.type)
        for _,effect in ipairs(syndrome and syndrome.ce or {}) do
            if df.creature_interaction_effect_body_transformationst:is_instance(effect) then return true end
        end
    end
    return false
end

local beast_flags = {'HAS_ANY_MEGABEAST','HAS_ANY_SEMIMEGABEAST',
    'HAS_ANY_FEATURE_BEAST','HAS_ANY_TITAN','HAS_ANY_UNIQUE_DEMON',
    'HAS_ANY_DEMON','HAS_ANY_NIGHT_CREATURE'}
local function priority(u)
    local raw = u.race and df.creature_raw.find(u.race)
    if raw then
        for _,name in ipairs(beast_flags) do
            local flag = df.creature_raw_flags[name]
            if flag and raw.flags[flag] then return -300 end
        end
    end
    local f1,f2 = u.flags1,u.flags2
    if (not u.training_level or u.training_level ~= df.animal_training_level.Domesticated) and (
        (f1 and (f1.marauder or f1.active_invader))
        or (f2 and (f2.underworld or f2.visitor_uninvited))
        or (dfhack.units.isInvader and dfhack.units.isInvader(u))
        or (dfhack.units.isOpposedToLife and dfhack.units.isOpposedToLife(u))
        or in_conflict(u) or transforming(u)) then
        return -200
    end
    if dfhack.units.isCitizen(u,true) then return job_score(u) end
end

local function visible(u)
    if not u or (u.flags1 and (u.flags1.inactive or u.flags1.caged))
        or not dfhack.units.isAlive(u)
        or (dfhack.units.isVisible and not dfhack.units.isVisible(u)) then return false end
    local x,y,z = dfhack.units.getPosition(u)
    if not x or x<0 or not y or y<0 or not z or z<0 then return false end
    local block = dfhack.maps.getTileBlock(x,y,z)
    if not block then return false end
    local des = block.designation and block.designation[x%16][y%16]
    return not (des and des.hidden)
end

function Camera:pick_target()
    local recent = {}
    for i,id in ipairs(self.follow_prev) do recent[id] = i end
    local chosen,best,ties
    for _,u in ipairs(df.global.world.units.active) do
        if visible(u) then
            local score = priority(u)
            if score then
                -- With three or fewer candidates, return to the oldest first.
                if recent[u.id] then score = 1000 - recent[u.id] end
                if not best or score < best then
                    chosen,best,ties = u,score,1
                elseif score == best then
                    ties = ties + 1
                    if math.random(ties) == 1 then chosen = u end
                end
            end
        end
    end
    if chosen then self:follow_unit(chosen.id) else self:release_target() end
end

function Camera:reveal(unit)
    local x,y,z = dfhack.units.getPosition(unit)
    if not x or x<0 or not y or not z then return end
    if dfhack.gui.revealInDwarfmodeMap then
        dfhack.gui.revealInDwarfmodeMap({x=x,y=y,z=z},true,false)
    else
        df.global.cursor.x,df.global.cursor.y,df.global.cursor.z = x,y,z
    end
end

-- A different native follow belongs to the player. Once it clears, wait
-- before resuming. A defense order must respect the same rule as rotation.
function Camera:manual_control()
    local info = df.global.plotinfo
    local ext = info.follow_unit
    if (info.follow_item and info.follow_item >= 0) or (ext >= 0 and ext ~= self.following)
        or (ext < 0 and self.following >= 0 and visible(df.unit.find(self.following))) then
        self.following, self.hold_calls = -1, MANUAL_HOLD_CALLS
        return true
    end
    return self.hold_calls > 0
end

function Camera:update()
    if not self.enabled or df.global.pause_state or not df.global.world then return end
    if self.hold_calls > 0 then self.hold_calls = self.hold_calls - 1 end
    if self:manual_control() then return end
    self.tick = self.tick + 1
    if self.tick >= ROTATE_CALLS or self.following < 0 or not visible(df.unit.find(self.following)) then
        self:pick_target()
    end
end

function Camera:follow_unit(id)
    if not self.enabled or df.global.pause_state or self:manual_control() then return end
    local u = df.unit.find(id)
    if not visible(u) then return end
    self.tick = 0
    if self.following == id and df.global.plotinfo.follow_unit == id then return end
    self:reveal(u)
    df.global.plotinfo.follow_item = -1
    df.global.plotinfo.follow_unit = id
    self.following = id
    table.insert(self.follow_prev,1,id)
    if #self.follow_prev > ANTI_REPEAT then table.remove(self.follow_prev) end
end

function Camera:status()
    if not self.enabled then return '  Camera: disabled' end
    if self.hold_calls > 0 then return '  Camera: manual control' end
    return '  Following: '..(self.following >= 0 and tostring(self.following) or 'none')
end

return Camera
