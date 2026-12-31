-- Marca bienes para comerciar con las caravanas.
--[====[
df-ai/trade
===========

Tags: fort automation

Marca bienes para comerciar con las caravanas.

Componente interno de df-ai. Se inicia con el bot mediante enable df-ai.
Usa df-ai enable trade_confirm para aceptar el trato sin preguntar.
Usa df-ai disable trade_confirm para revisarlo primero.
]====]
--@module = true
-- Trade sessions run on frames since the negotiation UI pauses the clock.
local Trade = {}
Trade.__index = Trade
local compat = dfhack.run_script_with_env(nil,'df-ai/compat',{module=true})

-- Only loose decorative crafts may leave. A bin can contain anything.
local exports = {'FIGURINE','AMULET','EARRING','BRACELET','RING','CROWN','SCEPTER','CRAFTS'}
local imports = {'SEEDS','PLANT','FOOD','MEAT','FISH','CHEESE','WOOD','CLOTH','THREAD','LEATHER'}
local function allowed(item,flag,list)
    if not item or not flag or flag.contained or flag.filtered_off then return false end
    local f = item.flags
    if not f or f.artifact or f.owned or f.container or f.forbid or f.dump or f.rotten
        or f.removed or f.garbage_collect or f.on_fire then return false end
    local it = item:getType()
    for _,name in ipairs(list) do
        if it and it == df.item_type[name] then return true end
    end
    return false
end

local function click(x,y)
    local gps = df.global.gps
    local ox,oy = gps.mouse_x,gps.mouse_y
    gps.mouse_x,gps.mouse_y = x,y
    local ok = pcall(require('gui').simulateInput,dfhack.gui.getCurViewscreen(true),'_MOUSE_L')
    gps.mouse_x,gps.mouse_y = ox,oy
    return ok
end

-- Match a standalone button label, never a partial match like 'Offer as
-- gift', 'Move goods to/from depot', or 'Trade agreement'.
local function trade_button()
    local width,height = dfhack.screen.getWindowSize()
    for y=height-1,0,-1 do
        local line = {}
        for x=0,width-1 do
            local t = dfhack.screen.readTile(x,y)
            local c = t and t.ch or 0
            line[x+1] = c>=32 and c<127 and string.char(c) or ' '
        end
        local i = ('  '..table.concat(line)..'  '):find('  Trade  ',1,true)
        if i then return click(i+1,y) end
    end
    return false
end

function Trade.new(ai)
    return setmetatable({ai=ai,is_trading=false,state='idle',broker_id=-1,marked=false},Trade)
end

function Trade:setup()
    if not self.is_trading then
        self.is_trading,self.state,self.attempt = true,'waiting',0
        self.broker_id = compat.position_holder and compat.position_holder('BROKER') or -1
    end
    return true
end

function Trade:release_broker()
    if self.requested then
        local depot = df.building.find(self.requested)
        if depot then depot.trade_flags.trader_requested = false end
        self.requested = nil
    end
end

function Trade:reset()
    self:release_broker()
    self.is_trading,self.state,self.marked,self.confirmed = false,'idle',false,false
    self.depot,self.offered,self.opened,self.hauled,self.clicked = nil,nil,nil,nil,nil
end

function Trade:finish(reason)
    self.state,self.is_trading = 'done',false
    self:release_broker()
    dfhack.println('[df-ai] trade: '..reason)
    if self.opened then
        require('gui').simulateInput(dfhack.gui.getCurViewscreen(true),'LEAVESCREEN')
        self.opened = nil
    end
end

function Trade:perform()
    if not self.is_trading then return self.state == 'done' end
    local ui = df.global.game.main_interface.trade
    if ui.open or self.marked then return self:watch_trade_screen() end
    if not self.ai.config.trade_confirm or self.state ~= 'waiting' then return end
    for _,b in ipairs(df.global.world.buildings.other.TRADE_DEPOT) do
        if b:getBuildStage() == b:getMaxBuildStage() then
            self.depot = b.id
            if not b.trade_flags.trader_requested then
                b.trade_flags.trader_requested,self.requested = true,b.id
            end
            if not self.hauled then
                local n = 0
                for _,item in ipairs(df.global.world.items.all) do
                    if not item.flags.in_job and not item.flags.in_inventory and not item.flags.in_building
                        and allowed(item,{},exports) and dfhack.items.canTrade(item)
                        and dfhack.items.markForTrade(item,b) then n = n+1 end
                    if n >= 12 then break end
                end
                self.hauled = n>0
            end
            local ready = false
            for _,slot in ipairs(b.contained_items) do
                if slot.use_mode == df.building_item_role_type.TEMP and allowed(slot.item,{},exports) then ready = true break end
            end
            if not ready or dfhack.gui.getCurFocus(true)[1] ~= 'dwarfmode/Default' then return end
            for _,job in ipairs(b.jobs) do
                if job.job_type == df.job_type.TradeAtDepot and dfhack.job.getWorker(job) then
                    local pos = {x=b.centerx,y=b.centery,z=b.z}
                    dfhack.gui.revealInDwarfmodeMap(pos,true,true)
                    self.state,self.frames = 'depot',0
                    return
                end
            end
            return
        end
    end
end

function Trade:mark_goods(goods,flags)
    local n,value = 0,0
    for i,item in ipairs(goods) do
        local flag = flags[i]
        if not flag.selected and allowed(item,flag,exports) then
            flag.selected,n = true,n+1
            value = value+dfhack.items.getValue(item)
        end
    end
    return n,value
end

-- Offer a small premium on one affordable stack. Never inherit a player's
-- selection. Retry a rejected bid only by adding one more eligible craft.
function Trade:offer(ui)
    local buy,cost,sell = nil,math.huge,{}
    for side=0,1 do
        for i,item in ipairs(ui.good[side]) do
            local flag = ui.goodflag[side][i]
            if flag.selected then return false end
            if allowed(item,flag,side == 0 and imports or exports) then
                local v = dfhack.items.getValue(item,ui.mer)
                if v>0 then
                    if side == 0 and v<cost then buy,cost = item,v
                    elseif side == 1 then table.insert(sell,{item=item,value=v}) end
                end
            end
        end
    end
    if not buy then return false end
    table.sort(sell,function(a,b) return a.value<b.value end)
    local selected,total = {[buy.id]=true},0
    for _,entry in ipairs(sell) do
        if total >= cost*1.4 then break end
        selected[entry.item.id] = true
        total = total+entry.value
    end
    if total < cost*1.4 then return false end
    self.offered,self.buy,self.merchant = selected,buy.id,ui.mer
    return true
end

function Trade:submit(ui)
    local found,extra = {},nil
    for side=0,1 do
        for i,item in ipairs(ui.good[side]) do
            local flag = ui.goodflag[side][i]
            if self.offered[item.id] then
                if (side==0) ~= (item.id==self.buy) or not allowed(item,flag,side==0 and imports or exports) then return false end
                found[item.id] = flag
            elseif flag.selected then return false
            elseif side==1 and not extra and allowed(item,flag,exports) then extra = item.id end
        end
    end
    for id in pairs(self.offered) do if not found[id] then return false end end
    if self.attempt>0 then
        if not extra then return false end
        self.offered[extra] = true
        for i,item in ipairs(ui.good[1]) do if item.id==extra then found[extra]=ui.goodflag[1][i] end end
    end
    for _,flag in pairs(found) do flag.selected = true end
    self.marked,self.talk,self.frames = true,ui.talkline,0
    if not self:confirm_trade() then return false end
    self.attempt,self.state,self.confirmed = self.attempt+1,'response',true
    return true
end

function Trade:confirm_trade() return trade_button() end

function Trade:watch_trade_screen()
    if not self.is_trading then return end
    local ui = df.global.game.main_interface.trade
    self.frames = (self.frames or 0)+1
    if not ui.open then
        self.marked,self.confirmed = false,false
        if self.state=='response' then return self:finish('session closed') end
        if self.state~='depot' then return end
        if self.frames>12 then return self:finish('depot unavailable') end
        if not self.ai.config.trade_confirm then return self:reset() end
        local b = df.building.find(self.depot)
        if not b then return self:finish('depot gone') end
        if not self.clicked and dfhack.gui.getCurFocus(true)[1]=='dwarfmode/Default' then
            local vp = require('gui.dwarfmode').Viewport.get()
            local pos = {x=b.centerx,y=b.centery,z=b.z}
            if vp:isVisible(pos) then
                local tile = vp:tileToScreen(pos)
                self.clicked = click(tile.x,tile.y)
            end
        elseif self.clicked and not self.opened and dfhack.gui.getSelectedBuilding(true)==b then
            self.opened = trade_button()
        end
        return
    end
    if not ui.good or not ui.goodflag or #ui.good[1]~=#ui.goodflag[1] then return end
    if not self.ai.config.trade_confirm then
        if not self.marked and #ui.good[1]>0 then
            self:mark_goods(ui.good[1],ui.goodflag[1])
            self.marked = true
        end
        return
    end
    if ui.choosing_merchant or not ui.mer or not ui.fortress_trader or ui.stillunloading~=0 then return end
    if self.depot and (not ui.bld or ui.bld.id~=self.depot) then return end
    if #ui.good[0]~=#ui.goodflag[0] then return end
    if ui.counter_offer then return self:finish('declined counteroffer') end
    if self.state == 'response' then
        if self.merchant ~= ui.mer then return self:finish('merchant changed') end
        local present = false
        for _,item in ipairs(ui.good[0]) do if item.id == self.buy then present = true end end
        if not present then return self:finish('exchange completed') end
        if self.frames>12 then return self:finish('no response') end
        if ui.talkline == self.talk or self.frames<2 then return end
        if self.attempt>=3 then return self:finish('offer rejected') end
    elseif not self:offer(ui) then return self:finish('no safe exchange') end
    if not self:submit(ui) then self:finish('cannot safely submit offer') end
end

function Trade:status()
    return '  Trading: '..self.state..'  Broker: '..tostring(self.broker_id)
end

return Trade
