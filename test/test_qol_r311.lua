-- test_qol_r311.lua — r3.11 QOL wave: idler sweep + trade automation
--
-- Runs with PLAIN lua5.3. Covers:
--   1. Population:check_idle (the "no dejar enanos en idle" sweep)
--      - missing hauling labors get enabled on idle dwarves
--      - an open unassigned job's labor gets matched to an idle dwarf
--      - busy dwarves untouched; manage_labors='none' disables the sweep
--      - many idlers + zero open jobs -> early stocks audit (once/day)
--   2. Trade automation over the MAPPED v50+ trade UI
--      (df.global.game.main_interface.trade — r3.10 wrongly claimed it
--      was unmapped; the community 'caravan' overlay proves it isn't)
--      - mark_goods policy: skip artifacts, bin contents, keep-list
--      - dedup per open session; re-arm after close
--      - automatic offers require merchant goods
--
-- Usage: lua5.3 test/test_qol_r311.lua   (from the repository root)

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
-- Mock environment (same conventions as unit_fixes.lua)
-- ============================================================

local keys_sent = {}
local cur_screen_mock = nil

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

-- 0-based DFHack vector mock (ipairs starts at 0 on 53.16-r3)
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

local function generic(name)
    local t = {}
    setmetatable(t, {
        __index = function(self, k)
            local v = generic(name .. '.' .. tostring(k))
            rawset(self, k, v)
            return v
        end,
        __newindex = function(self, k, v) rawset(self, k, v) end,
        __call = function() return nil end,
        __tostring = function() return '<mock:' .. name .. '>' end,
    })
    return t
end

local df_mock = generic('df')

local dfhack_mock = {}
dfhack_mock.println = function(...) end
dfhack_mock.printerr = function(...) end
dfhack_mock.run_command = function() end
dfhack_mock.onStateChange = {}
dfhack_mock.gui = {
    getCurViewscreen = function() return cur_screen_mock end,
    getCurFocus = function() return 'dwarfmode/Default' end,
    simulateInput = function(scr, ...)
        local ev = { ... }
        keys_sent[#keys_sent + 1] = ev[1]
        return true
    end,
}
dfhack_mock.units = {
    isCitizen = function(u) return u.citizen == true end,
    isAlive = function(u) return u.alive ~= false end,
    isBaby = function() return false end,
    isChild = function() return false end,
}
dfhack_mock.job = {
    getWorker = function(job) return job.worker end,
    checkBuildingsNow = function() end,
    checkDesignationsNow = function() end,
}
dfhack_mock.items = {
    getValue = function(item) return item.value or 0 end,
    getSubtypeCount = function() return 0 end,
    getSubtypeDef = function() return nil end,
}

dfhack_mock.run_script_with_env = function(env, name, opts)
    if opts and opts.module then
        local chunk, err = loadfile(SCRIPTS .. '/' .. name .. '.lua')
        if not chunk then error('cannot load ' .. name .. ': ' .. tostring(err)) end
        local ok, result = pcall(chunk)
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

df_mock.global = {
    world = nil,
    game = { main_interface = { help = { open = false } } },
    plotinfo = make_struct({}, { embark_pos = true }),
    cur_year = 101,
    cur_year_tick = 500,
}

-- ============================================================
-- 1. Population:check_idle — the idler sweep
-- ============================================================
print('--- r3.11 idler sweep (check_idle) ---')
do
    local ok_pop, Population = pcall(dfhack_mock.run_script_with_env,
        nil, 'df-ai/population', { module = true })
    check(ok_pop, 'population module loads')

    local HAUL_ITEM = df.unit_labor.HAUL_ITEM
    local HAUL_WOOD = df.unit_labor.HAUL_WOOD
    local MINE = df.unit_labor.MINE
    local MASON = df.unit_labor.MASON
    local CARPENTER = df.unit_labor.CARPENTER
    -- HUNT is deliberately NOT in LABOR_BASIC: it exercises the
    -- open-job -> labor matching path independently of the ready-set.
    local HUNT = df.unit_labor.HUNT
    local FISH = df.unit_labor.FISH
    local TANNER = df.unit_labor.TANNER
    check(HAUL_ITEM ~= nil and MINE ~= nil,
        'labor enums resolve under the mock')

    -- the game's job board re-scan must be requested after labor changes
    local builds_checked, desigs_checked = 0, 0
    dfhack_mock.job.checkBuildingsNow = function() builds_checked = builds_checked + 1 end
    dfhack_mock.job.checkDesignationsNow = function() desigs_checked = desigs_checked + 1 end

    -- an open unassigned job whose labor nobody has, an ALREADY-ASSIGNED
    -- job (must be ignored), and a second unassigned job (must go to a
    -- DIFFERENT idle dwarf, not the same one twice)
    df_mock.job_type = { attrs = {
        [3] = { labor = HUNT },
        [4] = { labor = TANNER },
        [5] = { labor = FISH },
    } }

    local mk = function(id, job, labors)
        return {
            id = id, citizen = true, alive = true,
            job = job and { current_job = job } or nil,
            flags1 = { bits = {} },
            status = { labors = labors },
        }
    end

    local u1 = mk(1, nil, {})                                -- idle, no labors
    local u2 = mk(2, { job_type = 0 }, { [MINE] = true })    -- busy dwarf
    local u3 = mk(3, nil, { [HAUL_ITEM] = true })            -- idle hauler

    df_mock.global.world = {
        units = { active = dfvec({ u1, u2, u3 }) },
        jobs = { list = dfvec({
            { flags = { bits = { suspend = false } }, job_type = 3 },
            { flags = { bits = { suspend = false } }, job_type = 4, worker = u2 },
            { flags = { bits = { suspend = false } }, job_type = 5 },
        }) },
    }

    local pop = Population.new({ config = { manage_labors = 'autolabor' } })
    local ok_ci = pcall(function() pop:check_idle() end)
    check(ok_ci, 'check_idle runs without crashing')

    check(u1.status.labors[HAUL_ITEM] == nil and u1.status.labors[HAUL_WOOD] == nil,
        'autolabor, not df-ai, owns routine hauling labor allocation')
    check(u1.status.labors[MASON] == nil and u1.status.labors[CARPENTER] == nil
        and u1.status.labors[MINE] == nil,
        'df-ai does not blanket-enable build labors on idlers')
    local hunt_holders = 0
    if u1.status.labors[HUNT] == true then hunt_holders = hunt_holders + 1 end
    if u3.status.labors[HUNT] == true then hunt_holders = hunt_holders + 1 end
    check(hunt_holders == 1,
        'the open job matched ONE idle dwarf to its labor (autolabor gap)')
    local fish_holders, tanner_holders = 0, 0
    local hunt_on, fish_on
    for _, u in ipairs({ u1, u3 }) do
        if u.status.labors[FISH] == true then fish_holders = fish_holders + 1; fish_on = u.id end
        if u.status.labors[TANNER] == true then tanner_holders = tanner_holders + 1 end
        if u.status.labors[HUNT] == true then hunt_on = u.id end
    end
    check(fish_holders == 1 and hunt_on ~= fish_on,
        'the second open job matched a DIFFERENT idle dwarf (no double-booking)')
    check(tanner_holders == 0,
        'an ALREADY-ASSIGNED job is skipped (dfhack.job.getWorker, not dfhack.jobs)')
    check(builds_checked == 1 and desigs_checked == 1,
        'labor changes ask the game to re-scan buildings and designations now')
    check(u2.status.labors[HAUL_ITEM] ~= true and u2.status.labors[HAUL_ITEM] == nil,
        'busy dwarf untouched (no haul-labor churn on workers)')

    -- manage_labors = 'none': the sweep must do nothing
    local u4 = mk(4, nil, {})
    df_mock.global.world.units.active = dfvec({ u4 })
    df_mock.global.world.jobs.list = dfvec({})
    local pop_none = Population.new({ config = { manage_labors = 'none' } })
    local ok_none = pcall(function() pop_none:check_idle() end)
    check(ok_none and next(u4.status.labors) == nil,
        "manage_labors='none' leaves the player's labors alone")

    -- '' is the documented no-automation value; it must be hands-off too
    local u5 = mk(5, nil, {})
    df_mock.global.world.units.active = dfvec({ u5 })
    local pop_empty = Population.new({ config = { manage_labors = '' } })
    local ok_empty = pcall(function() pop_empty:check_idle() end)
    check(ok_empty and next(u5.status.labors) == nil,
        "manage_labors='' also leaves the player's labors alone")

    -- nudge: 4 idlers + zero open jobs -> one early stocks audit per day
    -- (idlers carry the FULL ready-set already, otherwise the sweep would
    -- report haul_fixed > 0 and the queue-dry nudge stays silent)
    local nudged = 0
    local LABOR_BASIC = {
        df.unit_labor.CARPENTER, df.unit_labor.MASON, df.unit_labor.MINE,
        df.unit_labor.CUTWOOD, df.unit_labor.PLANT, df.unit_labor.COOK,
        df.unit_labor.BREWER, df.unit_labor.HAUL_STONE,
        df.unit_labor.HAUL_ITEM, df.unit_labor.HAUL_WOOD,
        df.unit_labor.HAUL_FOOD, df.unit_labor.HAUL_BODY,
        df.unit_labor.HAUL_REFUSE, df.unit_labor.HAUL_FURNITURE,
        df.unit_labor.HAUL_ANIMALS, df.unit_labor.HAUL_TRADE,
        df.unit_labor.HAUL_WATER, df.unit_labor.HANDLE_VEHICLES,
    }
    local idlers = {}
    for i = 10, 13 do
        local labors = {}
        for _, labor in ipairs(LABOR_BASIC) do labors[labor] = true end
        idlers[#idlers + 1] = mk(i, nil, labors)
    end
    df_mock.global.world.units.active = dfvec(idlers)
    df_mock.global.world.jobs.list = dfvec({})
    local pop_nudge = Population.new({
        config = { manage_labors = 'autolabor' },
        stocks = { update = function() nudged = nudged + 1 end },
    })
    pop_nudge:check_idle()
    check(nudged == 1, 'many idlers with an empty queue poked the stocks engine once')
    pop_nudge:check_idle()
    check(nudged == 1, 'the nudge is throttled to once per in-game day')
end

-- ============================================================
-- 1b. Population:update_labors — citizen labor sweep (r3.12)
-- ============================================================
print('--- r3.12 labor sweep (update_labors) ---')
do
    local ok_pop2, Population = pcall(dfhack_mock.run_script_with_env,
        nil, 'df-ai/population', { module = true })
    check(ok_pop2, 'population module reloads for labor tests')

    local commands = {}
    local old_run = dfhack_mock.run_command
    dfhack_mock.run_command = function(cmd)
        commands[#commands + 1] = tostring(cmd)
    end

    -- typed mocks: 4 live citizens keyed 2..5, plus one STALE uid (1)
    -- whose df.unit.find returns nil. pairs() visits the array part in
    -- order, so the old `break` aborted before assigning ANY live dwarf.
    local units = {}
    local units_by_id = {}
    for id = 2, 5 do
        local u = {
            id = id, status = { labors = {} },
            flags1 = { bits = {} },
        }
        units[#units + 1] = u
        units_by_id[id] = u
    end
    units_by_id[1] = nil -- stale citizen: unit already gone

    local old_find = df_mock.unit and df_mock.unit.find
    df_mock.unit = { find = function(id) return units_by_id[id] end }

    local pop = Population.new({ config = { manage_labors = 'autolabor' } })
    pop.citizen = { [1] = true, [2] = true, [3] = true, [4] = true, [5] = true }

    local ok_ul = pcall(function() pop:update_labors() end)
    check(ok_ul, 'update_labors runs with a stale citizen uid')

    local labor_bits_changed = false
    for _, u in ipairs(units) do
        if next(u.status.labors) ~= nil then labor_bits_changed = true end
    end
    check(not labor_bits_changed,
        'autolabor owns individual labor bits; df-ai does not overwrite its allocation')

    check(commands[1] and commands[1]:find('autolabor HERBALIST 1 1') ~= nil,
        'autolabor plugin delegated with HERBALIST quota (C++ parity)')

    -- manage_labors='none' is still hands-off (no plugin, no writes)
    commands = {}
    local handsoff = { id = 7, status = { labors = {} } }
    df_mock.unit = { find = function(id)
        if id == 7 then return handsoff end
        return nil
    end }
    local pop_none = Population.new({ config = { manage_labors = 'none' } })
    pop_none.citizen = { [7] = true }
    pop_none:update_labors()
    check(#commands == 0 and next(handsoff.status.labors) == nil,
        "manage_labors='none': no plugin call, player labors untouched")

    -- '' means no automated labor management (C++ parity)
    commands = {}
    local handsoff2 = { id = 8, status = { labors = {} } }
    df_mock.unit = { find = function(id)
        if id == 8 then return handsoff2 end
        return nil
    end }
    local pop_empty = Population.new({ config = { manage_labors = '' } })
    pop_empty.citizen = { [8] = true }
    pop_empty:update_labors()
    check(#commands == 0 and next(handsoff2.status.labors) == nil,
        "manage_labors='': no plugin call, player labors untouched")

    dfhack_mock.run_command = old_run
    if old_find ~= nil then df_mock.unit.find = old_find end
end

-- ============================================================
-- 2. Trade automation over the mapped v50+ trade UI
-- ============================================================
print('--- r3.11 trade marking (main_interface.trade) ---')
do
    local ok_tr, Trade = pcall(dfhack_mock.run_script_with_env,
        nil, 'df-ai/trade', { module = true })
    check(ok_tr, 'trade module loads')

    df_mock.item_type = { SEEDS = 5, PLANT = 6, DRINK = 4, CRAFTS = 20, FIGURINE = 21 }

    local crafts = {
        value = 100, flags = { artifact = false },
        getType = function() return 20 end,
    }
    local artifact = {
        value = 9999, flags = { artifact = true },
        getType = function() return 21 end,
    }
    local seeds = {
        value = 5, flags = { artifact = false },
        getType = function() return 5 end,
    }
    local bin_content = {
        value = 50, flags = { artifact = false },
        getType = function() return 21 end,
    }

    local ui = {
        open = true,
        good = { [0] = dfvec({}), [1] = dfvec({ crafts, artifact, seeds, bin_content }) },
        goodflag = { [0] = dfvec({}), [1] = dfvec({
            { selected = false, contained = false },
            { selected = false, contained = false },
            { selected = false, contained = false },
            { selected = false, contained = true },  -- inside a bin
        }) },
    }
    df_mock.global.game = { main_interface = { trade = ui } }

    local t = Trade.new({ config = { trade_confirm = false } })
    t:setup()
    check(t.state ~= 'idle', 'setup arms the trade watcher')

    local ok_p1 = pcall(function() t:perform() end)
    check(ok_p1, 'perform runs against the mapped UI')
    check(ui.goodflag[1][0].selected == true, 'crafts marked for trade')
    check(ui.goodflag[1][1].selected ~= true, 'artifact stays home')
    check(ui.goodflag[1][2].selected ~= true, 'seeds on the keep-list stay home')
    check(ui.goodflag[1][3].selected ~= true,
        'bin contents skipped (their bin carries them)')
    check(t.marked == true, 'marking deduplicated for this open session')

    -- idempotent while the screen stays open
    ui.goodflag[1][1].selected = false
    t:perform()
    check(ui.goodflag[1][1].selected ~= true,
        'no double-marking while the session stays open')

    -- screen closes: the next open re-arms
    ui.open = false
    t:perform()
    check(t.marked == false, 'closing the screen re-arms the marker')
    ui.open = true
    ui.goodflag[1][0].selected = false
    t:perform()
    check(ui.goodflag[1][0].selected == true, 'second session marks again')

    -- caravan leaves: full reset
    t:reset()
    check(t.marked == false and t.state == 'idle', 'reset re-arms for the next visit')

    -- auto-confirm refuses a one-sided offer
    keys_sent = {}
    cur_screen_mock = {}
    df_mock.interface_key = { SEC_SELECT = 85 }
    local t2 = Trade.new({ config = { trade_confirm = true } })
    ui.goodflag[1][0].selected = false
    t2:setup()
    t2:perform()
    check(#keys_sent == 0, 'never submit a gift when no merchant goods are offered')
    keys_sent = {}
    t2:perform()
    check(#keys_sent == 0, 'no repeated input without a merchant')
    local extra = {id=5,value=120,flags={},getType=function() return 21 end}
    crafts.id,artifact.id,seeds.id,bin_content.id = 1,2,3,4
    local food = {id=10,value=50,flags={},getType=function() return 5 end}
    ui.good[0],ui.goodflag[0] = dfvec({food}),dfvec({{}})
    ui.good[1],ui.goodflag[1] = dfvec({crafts,artifact,seeds,extra}),dfvec({{},{},{},{}})
    ui.mer,ui.fortress_trader,ui.stillunloading,ui.talkline = {},{},0,0
    local submitted = 0
    t2.confirm_trade = function() submitted = submitted+1 return true end
    t2:perform()
    check(submitted==1 and ui.goodflag[0][0].selected and ui.goodflag[1][0].selected
        and not ui.goodflag[1][3].selected, 'exchange selected on both sides with a limited premium')
    t2:perform()
    check(submitted==1,'no retry until merchant responds')
    ui.talkline = 1
    t2:perform()
    check(submitted==2 and ui.goodflag[1][3].selected and not ui.goodflag[1][1].selected
        and not ui.goodflag[1][2].selected,'rejection adds only another loose craft')
    ui.good[0],ui.goodflag[0] = dfvec({}),dfvec({})
    t2:perform()
    check(t2.state=='done' and not t2.is_trading,'successful exchange ends visit')
end

print(failures == 0 and '=== ALL QOL r3.11 TESTS PASS ==='
    or ('=== ' .. failures .. ' FAILURES ==='))
os.exit(failures == 0 and 0 or 1)
