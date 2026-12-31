-- Elige el mundo, el lugar y los preparativos del asentamiento.
--[====[
df-ai/embark
============

Tags: fort automation

Elige el mundo, el lugar y los preparativos del asentamiento.

Componente interno de df-ai. Se inicia con el bot mediante enable df-ai.
Usa enable df-ai en la pantalla inicial para comenzar.
Con el bot activo, df-ai embark avanza el paso actual.
]====]
--@module = true

local gui = require('gui')

local Embark = {}
Embark.__index = Embark

-- Persistent debug log (env global: survives module re-execution).
-- Read it with:
--   dfhack.script_environment('df-ai/embark').EMBARK_LOG
EMBARK_LOG = EMBARK_LOG or {}

local function say(msg)
    dfhack.println('[df-ai embark] ' .. msg)
    table.insert(EMBARK_LOG, msg)
    if #EMBARK_LOG > 200 then table.remove(EMBARK_LOG, 1) end
end

local function dbg(msg)
    table.insert(EMBARK_LOG, msg)
    if #EMBARK_LOG > 200 then table.remove(EMBARK_LOG, 1) end
end

local function cur_screen()
    return dfhack.gui.getCurViewscreen(true)
end

-- inject interface keys into the current screen
local function send_keys(...)
    local s = cur_screen()
    if not s then return false end
    local ok, err = pcall(gui.simulateInput, s, ...)
    if not ok then
        say('input injection failed: ' .. tostring(err))
    end
    return ok
end

-- Programmatic button click: position DF's internal mouse at grid
-- coordinates and inject a left click (technique used by DFHack's own
-- hide-tutorials script). Grid units = 8x12 font cells.
local function click_grid(gx, gy)
    local s = cur_screen()
    if not s then return false end
    pcall(function()
        df.global.gps.mouse_x = gx
        df.global.gps.mouse_y = gy
    end)
    return pcall(gui.simulateInput, s, '_MOUSE_L')
end

-- All button positions were measured on a 160x66 grid (1280x800 windowed)
-- and are stored as FRACTIONS of the screen so they scale to any grid
-- size. A 1366x768 display runs a 170x64 grid — fixed grid coordinates
-- miss every button there.
local function click_frac(fx, fy)
    local dimx, dimy = 160, 66
    pcall(function()
        dimx = df.global.gps.dimx or 160
        dimy = df.global.gps.dimy or 66
    end)
    if dimx < 40 or dimy < 20 then dimx, dimy = 160, 66 end
    return click_grid(math.floor(fx * dimx + 0.5), math.floor(fy * dimy + 0.5))
end

local function bounded(value, default, minimum, maximum)
    return math.max(minimum, math.min(maximum, math.tointeger(value) or default))
end

local function read_buttons()
    local width, height = dfhack.screen.getWindowSize()
    local rows, chars = {}, {}
    for row = 0, height - 1 do
        for col = 0, width - 1 do
            local tile = dfhack.screen.readTile(col, row)
            local code = tile and tile.ch or 0
            chars[col + 1] = code >= 32 and code < 127 and string.char(code) or ' '
        end
        rows[row] = table.concat(chars):lower()
    end
    return function(label, bottom)
        local start, finish, step = 0, height - 1, 1
        if bottom then start, finish, step = height - 1, height // 2, -1 end
        for row = start, finish, step do
            local first, last = rows[row]:find(label, 1, true)
            if first then return (first + last) // 2 - 1, row end
        end
    end
end

function Embark.new(ai)
    local instance = setmetatable({ai = ai}, Embark)
    instance:reset()
    return instance
end

function Embark:reset()
    self.handled = {}
    self.missing = 0
    self.export_pending = false
    self.retry_pending = false
    self.target = nil
    self.stopped = false
    self.title_tries = 0
    self.last_title_mode = nil
    self.want_continue = nil
    self.guided_title = false
    self.guided_title_list = false
end

function Embark:stop(reason)
    self.stopped = true
    say(reason .. ' — select manually or retry with df-ai embark')
end

function Embark:press(action, col, row)
    if not col then
        self.missing = (self.missing or 0) + 1
        if self.missing >= 15 then self:stop('button not found: ' .. action) end
        return
    end
    self.missing = 0
    local tries = self.handled[action] or 0
    if tries >= 3 then return self:stop('no response: ' .. action) end
    self.handled[action] = tries + 1
    if tries == 0 then say(action) end
    if not click_grid(col, row) then self:stop('input failed: ' .. action) end
end

-- DF 53's arrival announcement ignores the legacy close key. Click the
-- actual modal button, never a fixed screen coordinate. The caller checks
-- that a popup is present and dwarfmode is the topmost screen.
function Embark:dismiss_popup()
    local find = read_buttons()
    -- Stacked announcements show More until only the last one remains.
    local status = df.global.world.status
    local col, row
    if status and status.popups and #status.popups > 1 then col, row = find(' more ', true) end
    if not col then col, row = find('okay', true) end
    if col then return click_grid(col, row) end
    return false
end

function Embark:suppress_tutorial()
    pcall(function()
        local pi = df.global.plotinfo

        -- opt out of every fortress-mode tutorial popup (like
        -- hide-tutorials' hide_all_popups)
        for i, name in ipairs(df.help_context_type) do
            if type(name) == 'string' and name:startswith('POPUP_') then
                local seen, hide = pi.tutorial_seen, pi.tutorial_hide
                local function ins_sorted(vec, v)
                    for _, x in ipairs(vec) do if x == v then return end end
                    vec:insert('#', v)
                end
                ins_sorted(seen, i)
                ins_sorted(hide, i)
            end
        end

    end)
end

-- ============================================================
-- Site scoring — the spirit of the old find_embark: pick a
-- habitable, calm, non-evil, vegetated, temperate land tile.
-- ============================================================

function Embark:score_sites()
    local world = df.global.world
    if not world or not world.world_data then
        dbg('score: no world/world_data')
        return nil
    end
    local wd = world.world_data
    local w, h = wd.world_width, wd.world_height
    if not w or not h or w <= 0 or h <= 0 or not wd.region_map then
        dbg('score: bad dims or region_map (w=' .. tostring(w) .. ' h=' .. tostring(h) .. ')')
        return nil
    end

    local best, best_score = nil, -1e9
    local samples = 0
    -- sample the map (stride 1 on a pocket/small world is fine; larger
    -- worlds get stride sampling to keep this cheap)
    local step = (w * h > 4000) and 2 or 1
    for x = 2, w - 2, step do
        for y = 2, h - 2, step do
            local e = dfhack.maps.getRegionBiome(x, y)
            if e then
                -- one bad tile read must not abort the whole scan
                local ok, score, f1, f2, f3, f4, f5 = pcall(function()
                    local s = 0
                    -- elevation (df-structures): 0-99 = ocean, 100-149 =
                    -- all other biomes (land), 150+ = mountains
                    local elev = tonumber(e.elevation) or 0
                    if elev < 100 then s = s - 1200
                    elseif elev >= 200 then s = s - 300
                    elseif elev >= 150 then s = s - 120 end
                    -- evil: 0-32 good, 33-65 neutral, 66+ evil
                    local evil = tonumber(e.evilness) or 50
                    if evil >= 66 then s = s - 800 end
                    s = s - evil * 2
                    -- savagery: 0-32 calm, 33-65 neutral, 66+ savage
                    local sav = tonumber(e.savagery) or 50
                    if sav >= 66 then s = s - 500 end
                    s = s - sav * 2
                    -- temperature: df-structures says Urist (10000 = 0 C),
                    -- but the live 53.16 binary reads 0-100 (75 = temperate
                    -- on a pocket island) — handle BOTH scales
                    local t = tonumber(e.temperature) or 60
                    if t > 5000 then
                        if t < 9900 then s = s - 400 end   -- freezing
                        if t > 11000 then s = s - 400 end   -- scorching
                        s = s - math.abs(t - 10400) / 8
                    else
                        if t < 25 then s = s - 400 end      -- freezing
                        if t > 85 then s = s - 400 end      -- scorching
                        s = s - math.abs(t - 60) * 3
                    end
                    -- vegetation: want trees (beds!)
                    local veg = tonumber(e.vegetation) or 0
                    if veg < 10 then s = s - 300 end
                    s = s + veg * 2
                    -- salinity: prefer fresh (coastal salt = no drinking)
                    local sal = tonumber(e.salinity) or 0
                    if sal >= 66 then s = s - 100 end
                    return s, elev, evil, sav, veg, t
                end)
                if ok then
                    samples = samples + 1
                    if score > best_score then
                        best_score = score
                        -- keep the scan-time field values: the region map
                        -- can be repopulated by the site screen AFTER the
                        -- scan, so re-reading best.entry later may differ
                        best = { x = x, y = y, score = score, entry = e,
                            scan_elev = f1, scan_evil = f2, scan_sav = f3,
                            scan_veg = f4, scan_temp = f5 }
                    end
                end
            end
        end
    end
    if best then best.samples = samples end
    if not best then
        dbg('score: no candidate found (samples=' .. samples .. ')')
    end
    return best
end

local function dimensions(options)
    return bounded(options.DimensionX, 3, 1, 16), bounded(options.DimensionY, 2, 1, 16)
end

local function missed_safety(screen)
    for _, name in ipairs({'AquiferHeavy', 'AquiferLight', 'Savagery', 'Spirit'}) do
        if screen.find_param[name] >= 0 and screen.find_missed_param[name] then return name end
    end
end

function Embark:select_site(screen, options, scored)
    local width, height = dimensions(options)
    local left, top
    if scored then
        local best = self:score_sites()
        if not best or best.scan_elev < 100 then return self:stop('no suitable land') end
        left = best.x * 16 + (16 - width) // 2
        top = best.y * 16 + (16 - height) // 2
    else
        left = screen.find_ax * 16 + screen.find_mm_sx
        top = screen.find_ay * 16 + screen.find_mm_sy
        local world = df.global.world.world_data
        if left < 0 or top < 0 or left + width > world.world_width * 16
            or top + height > world.world_height * 16
            or screen.find_mm_ex - screen.find_mm_sx + 1 ~= width
            or screen.find_mm_ey - screen.find_mm_sy + 1 ~= height then
            return self:stop('invalid finder rectangle')
        end
        local missed = missed_safety(screen)
        if missed then return self:stop('unmatched: ' .. missed) end
    end
    self.target = {left = left, top = top, width = width, height = height}
    screen.doing_site_finder = false
    screen.zoomed_in = true
    screen.zoom_cent_x, screen.zoom_cent_y = left, top
    screen.embark_dx, screen.embark_dy = width, height
    say(('site at (%d,%d), %dx%d'):format(left, top, width, height))
end

function Embark:handle_title(screen)
    self:suppress_tutorial()

    -- 53.16 title screen state machine (df-structures: viewscreen_titlest):
    --   mode: MAIN_MENU | CONTINUE_INACTIVE (Start->world list)
    --       | CONTINUE_ACTIVE_WORLD (Continue->world list)
    --       | CONTINUE_ACTIVE (Continue->save list) | ABOUT
    --   menu_line_id: vector<main_choice_type> shown on the main menu
    --   selected: index (0-based) into the current menu/list
    local M = df.title_mode_type
    local mode = screen.mode

    -- reset the retry counter whenever the title screen changes page
    if self.last_title_mode ~= mode then
        self.last_title_mode = mode
        self.title_tries = 0
    end
    if self.title_tries >= 10 then return self:stop('title menu did not advance') end
    self.title_tries = self.title_tries + 1

    -- Detect what the menu OFFERS. NOTE: the savegame_header_* vectors are
    -- EMPTY while on the main menu (they are populated only inside the
    -- lists — verified live), so the menu items themselves are the signal:
    --   "Continue" present -> fort saves exist
    --   "Start" present    -> worlds exist (but no fort saves)
    local function menu_has(choice)
        local found = false
        pcall(function()
            for _, v in ipairs(screen.menu_line_id) do
                if v == choice then found = true end
            end
        end)
        return found
    end

    if mode == M.MAIN_MENU then
        -- (re)compute and CACHE the goal: in the list modes menu_line_id
        -- may be stale/empty, so the decision must not depend on it there
        local has_continue = menu_has(df.main_choice_type.Continue)
        self.want_continue = has_continue
            and (not self.ai or not self.ai.config
                or self.ai.config.embark_continue_fort ~= false)
    end
    local want_continue
    if self.want_continue ~= nil then
        want_continue = self.want_continue
    else
        -- never saw the main menu this run: infer the goal from the list
        -- we are already in (Start-world list = new-fortress flow)
        want_continue = (mode ~= M.CONTINUE_INACTIVE)
    end

    if mode == M.MAIN_MENU then
        local choice
        if want_continue then
            choice = df.main_choice_type.Continue
        elseif menu_has(df.main_choice_type.Start) then
            choice = df.main_choice_type.Start
        else
            choice = df.main_choice_type.NewWorld
        end

        -- find the menu item and highlight it. NOTE: ipairs over a DFHack
        -- vector is 0-BASED (verified live: first iteration yields i=0) —
        -- i IS the 0-based menu index; do not subtract 1 (the old i-1 set
        -- selected=-1, which is why "Continue Playing" was never picked)
        local idx0 = nil
        pcall(function()
            for i, v in ipairs(screen.menu_line_id) do
                if v == choice then idx0 = i end
            end
        end)

        if self.title_tries == 1 then
            if choice == df.main_choice_type.Continue then
                say('existing fort save found — selecting "Continue Playing"')
            elseif choice == df.main_choice_type.Start then
                say('existing world found — selecting "Start Playing"')
            else
                say('no saves found — selecting "Create New World"')
            end
        end

        if dfhack.screen and dfhack.screen.readTile then
            local find = read_buttons()
            local label = 'create new world'
            if choice == df.main_choice_type.Continue then
                label = 'continue'
            elseif choice == df.main_choice_type.Start then
                label = find('start new game in existing world')
                    and 'start new game in existing world' or 'start playing'
            end
            return self:press(label, find(label))
        end
        if idx0 then
            -- v50 title buttons are MOUSE-driven: selected+SELECT alone does
            -- NOTHING (verified live on 53.16), but a gps-injected click at
            -- the button works. Measured layout (calibrated on BOTH
            -- 1280x800/160x66 and 1366x768/170x64):
            --   menu items are top-anchored, first item's button at ~55.3%
            --   of the screen height, spacing EXACTLY 3 grid rows at any
            --   resolution (35.8px @66 rows, 36px @64 rows). There is no
            --   big banner: Continue/Start is simply item 0.
            local dimx, dimy = 160, 66
            pcall(function()
                dimx = df.global.gps.dimx or 160
                dimy = df.global.gps.dimy or 66
            end)
            if dimx < 40 or dimy < 20 then dimx, dimy = 160, 66 end
            local gy = math.floor(0.553 * dimy + 0.5) + 3 * idx0
            click_grid(math.floor(0.494 * dimx + 0.5), gy)
            -- key/state channel kept as backup (harmless if ignored)
            pcall(function() screen.selected = idx0 end)
            send_keys('SELECT')
        end
        if self.title_tries >= 10 and not self.guided_title then
            self.guided_title = true
            say("if the menu did not move, click 'Continue Playing' / 'Start Playing' / 'Create New World' yourself")
        end
        return
    end

    if mode == M.CONTINUE_INACTIVE or mode == M.CONTINUE_ACTIVE_WORLD
        or mode == M.CONTINUE_ACTIVE then
        -- a save/world list page of the title screen
        local ok_mode = (want_continue and mode ~= M.CONTINUE_INACTIVE)
            or (not want_continue and mode == M.CONTINUE_INACTIVE)
        if not ok_mode then
            -- wrong list for our goal: back out to the main menu
            send_keys('LEAVESCREEN')
            return
        end
        if self.title_tries == 1 then
            if mode == M.CONTINUE_INACTIVE then
                say('world list — selecting the first world')
            elseif mode == M.CONTINUE_ACTIVE_WORLD then
                say('world list — selecting the first world')
            else
                say('save list — selecting the first (most recent) save')
            end
        end
        -- key/state channel first…
        pcall(function() screen.selected = 0 end)
        pcall(function() screen.selected_r = 0 end)
        send_keys('SELECT')
        -- …plus a click on the first row. Measured on the world list at
        -- 1366x768: the first entry's text spans 421-443px (~55-57% of the
        -- height); cycle nearby candidates per poll. x=0.494 is the center
        -- column, clear of the right-edge delete buttons.
        local rows = { 0.522, 0.5625, 0.6025 }
        click_frac(0.494, rows[((self.title_tries - 1) % #rows) + 1])
        if self.title_tries >= 10 and not self.guided_title_list then
            self.guided_title_list = true
            say('if nothing happened, click the first entry in the list yourself')
        end
        return
    end

    -- ABOUT / other pages: nothing to do
end

function Embark:handle_new_region(screen)
    local state = df.global.world.worldgen_status.state
    if state == 10 or state == 11 then
        if not self.handled['play world'] then
            local col, row = read_buttons()('play now')
            if not col then return end
            self.export_pending = true
            self:press('play world', col, row)
            if self.stopped then self.export_pending = false end
        end
        return
    end
    if state > 0 or screen.doing_simple_params ~= 1 then return end
    local find = read_buttons()
    if find('okay') then return self:press('dismiss welcome', find('okay')) end
    local col, row = find('create world', true)
    if not col then return end
    local config = self.ai.config
    screen.simple_world_size = bounded(config.world_size, 1, 0, 4)
    screen.simple_history = bounded(config.world_history, 1, 0, 4)
    screen.simple_minerals = bounded(config.world_minerals, 3, 0, 4)
    self:press('create world', col, row)
end

function Embark:handle_game_type(screen)
    self.export_pending = false
    for _, game_type in ipairs(screen.gametypes) do
        if game_type == df.game_type.DWARF_MAIN then
            return self:press('fortress mode', read_buttons()('fortress'))
        end
    end
end

local finder_limits = {
    Savagery = 2, Spirit = 2, Elevation = 2, Temperature = 2, Rain = 2, Drainage = 2,
    FluxStone = 1, AquiferLight = 1, AquiferHeavy = 1, River = 1, Soil = 2, Clay = 1, Sand = 1,
}

function Embark:handle_site(screen)
    self.retry_pending = false
    if screen.find_block_x >= 0 or screen.setting_up_map_timer > 0
        or screen.animating_quick_start_timer > 0 or self.handled['confirm site'] then return end
    local mode = self.ai.config.embark_mode
    local options = self.ai.config.embark_options or {}
    if self.handled['begin search'] and not self.target then
        if screen.find_block_y ~= 0 then return end
        if (screen.find_results <= 0 or missed_safety(screen)) and not self.handled['retry finder'] then
            local col, row = read_buttons()('begin')
            if not col then return end
            local changed = false
            if self.ai.config.embark_allow_wilderness and screen.find_param.Savagery == 0
                and screen.find_missed_param.Savagery then
                screen.find_param.Savagery = 1
                say('no calm match — trying wilderness, not untamed wilds')
                changed = true
            end
            for _, name in ipairs({'Soil', 'Temperature', 'Rain', 'Drainage', 'Elevation'}) do
                if screen.find_param[name] >= 0 then
                    screen.find_param[name] = -1
                    changed = true
                end
            end
            if changed then
                self.retry_pending = true
                return self:press('retry finder', col, row)
            end
        end
        if screen.find_results <= 0 then return self:stop('no finder results') end
        if screen.find_results == 1 then say('partial match — checking safety preferences') end
        return self:select_site(screen, options)
    end
    local find = read_buttons()
    if df.global.game.main_interface.help.open then
        if mode == 'quick' and find('start tutorial') then
            return self:press('quick start', find('start tutorial'))
        end
        if find('skip tutorial') then return self:press('skip tutorial', find('skip tutorial')) end
        return self:press('dismiss embark help', find('okay'))
    end
    if self.handled['quick start'] then return end
    local target = self.target
    if not target then
        if mode == 'scored' then return self:select_site(screen, options, true) end
        if not screen.doing_site_finder then
            return self:press('open finder', find('find embark location', true))
        end
        local col, row = find('begin')
        if not col then return end
        local params = screen.find_param
        params.DimensionX, params.DimensionY = dimensions(options)
        for name, limit in pairs(finder_limits) do
            params[name] = bounded(options[name], -1, -1, limit)
        end
        return self:press('begin search', col, row)
    end
    if not screen.zoomed_in then return self:stop('lost site preview') end
    if not screen.choosing_embark then
        if find('show elevation') then self:press('place site', find('embark', true)) end
        return
    end
    local width, height = dfhack.screen.getWindowSize()
    local col, row = width // 2, height // 2
    local first, last = screen.location.embark_pos_min, screen.location.embark_pos_max
    if first.x ~= target.left or first.y ~= target.top
        or last.x ~= target.left + target.width - 1 or last.y ~= target.top + target.height - 1 then
        self.handled.align = (self.handled.align or 0) + 1
        if self.handled.align > 5 then return self:stop('site preview moved') end
        df.global.gps.mouse_x, df.global.gps.mouse_y = col, row
        return
    end
    self:press('confirm site', col, row)
end

function Embark:handle_setup(screen)
    self:suppress_tutorial()
    self:press('play now', read_buttons()('play now!'))
end

-- Entry point — called from df-ai.lua (polled + on screen change)
-- ============================================================
function Embark:on_viewscreen(manual)
    if dfhack.isMapLoaded() then return end

    local cfg = self.ai and self.ai.config or {}
    if not cfg.random_embark and not manual then return end
    if not self.ai then return end

    if manual then self:reset() end
    if self.stopped then return end
    local s = cur_screen()
    if not s then return end

    if df.viewscreen_titlest:is_instance(s) then
        self:handle_title(s)
    elseif df.viewscreen_new_regionst:is_instance(s) then
        self:handle_new_region(s)
    elseif df.viewscreen_choose_game_typest:is_instance(s) then
        self:handle_game_type(s)
    elseif df.viewscreen_choose_start_sitest:is_instance(s) then
        self:handle_site(s)
    elseif df.viewscreen_setupdwarfgamest:is_instance(s) then
        self:handle_setup(s)
    elseif self.retry_pending then
        local find = read_buttons()
        if find('re-run finder') and find('yes, proceed') then
            self.retry_pending = false
            send_keys('SELECT')
        end
    end
end

function Embark:status()
    return '  auto-embark: ' ..
        (self.stopped and 'waiting' or self.target and 'site selected' or 'armed') ..
        ' (random_embark=' .. tostring(self.ai and self.ai.config and self.ai.config.random_embark) .. ')'
end

return Embark
