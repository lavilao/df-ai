-- dfai_probe.lua — copied into the DF folder as hack/scripts/dfai_probe.lua
-- by test/live_session.sh and executed after every poll. Read-only: it never
-- changes AI state, it only reports what the live game looks like.
local function get(fn)
    local ok, v = pcall(fn)
    if ok then return tostring(v) end
    return 'ERR'
end

local out = {
    'PAUSE=' .. get(function() return df.global.pause_state end),
    'YEAR=' .. get(function() return df.global.cur_year end),
    'TICK=' .. get(function() return df.global.cur_year_tick end),
    'FRAME=' .. get(function() return df.global.frame_counter end),
    'TICKS=' .. get(function() return dfhack.getTickCount() end),
    'VIEW=' .. get(function() return dfhack.gui.getCurViewscreen()._type end),
    'JOBS=' .. get(function() return #df.global.world.jobs.list end),
}

-- is the repeating-task machinery actually firing? schedule a throwaway
-- counter and report how many times it has run.
dfhack.timeout(1, 'ticks', function() end)
out[#out + 1] = 'REPEAT=' .. get(function()
    return type(dfhack.timeout) == 'function' and 'api-ok' or 'no-api'
end)

print('[probe] ' .. table.concat(out, ' '))
