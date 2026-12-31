-- Adapta materiales, tipos de objeto y tareas a la API del juego.
--[====[
df-ai/compat
============

Tags: fort automation

Adapta materiales, tipos de objeto y tareas a la API del juego.

Componente interno de df-ai. Se inicia con el bot mediante enable df-ai.
Consulta las versiones instaladas con df-ai version.
]====]
--@module = true
-- compat.lua — API compatibility layer for DF 53.18 / DFHack 53.18-r1
-- Centralizes enum renames and structural changes introduced by the 53.16
-- port and retained in 53.18 so modules keep one canonical source of truth.

local compat = {}

-- ============================================================
-- Enum renames (old df-ai name -> 53.16 value)
-- ============================================================

compat.workshop = {
    Carpenters    = df.workshop_type.Carpenters,
    Farmers       = df.workshop_type.Farmers,
    Masons        = df.workshop_type.Masons,
    Craftsdwarf   = df.workshop_type.Craftsdwarfs,
    Jewelers      = df.workshop_type.Jewelers,
    Forge         = df.workshop_type.MetalsmithsForge,
    MagmaForge    = df.workshop_type.MagmaForge,
    Bowyers       = df.workshop_type.Bowyers,
    Mechanics     = df.workshop_type.Mechanics,
    Siege         = df.workshop_type.Siege,
    Butchers      = df.workshop_type.Butchers,
    Leatherworks  = df.workshop_type.Leatherworks,
    Tanners       = df.workshop_type.Tanners,
    Clothiers     = df.workshop_type.Clothiers,
    Fishery       = df.workshop_type.Fishery,
    Still         = df.workshop_type.Still,
    Loom          = df.workshop_type.Loom,
    Quern         = df.workshop_type.Quern,
    Kennels       = df.workshop_type.Kennels,
    Kitchen       = df.workshop_type.Kitchen,
    Ashery        = df.workshop_type.Ashery,
    Dyers         = df.workshop_type.Dyers,
    Millstone     = df.workshop_type.Millstone,
    Custom        = df.workshop_type.Custom,
    Tool          = df.workshop_type.Tool,
}

-- Furnaces are a separate building type in DF (building_type.Furnace)
compat.furnace = {
    WoodFurnace      = df.furnace_type.WoodFurnace,
    Smelter          = df.furnace_type.Smelter,
    GlassFurnace     = df.furnace_type.GlassFurnace,
    Kiln             = df.furnace_type.Kiln,
    MagmaSmelter     = df.furnace_type.MagmaSmelter,
    MagmaGlassFurnace = df.furnace_type.MagmaGlassFurnace,
    MagmaKiln        = df.furnace_type.MagmaKiln,
    Custom           = df.furnace_type.Custom,
}

compat.job = {
    MakeBin            = df.job_type.ConstructBin,
    MakeMeal           = df.job_type.PrepareMeal,
    MakeMechanisms     = df.job_type.ConstructMechanisms,
    ConstructCage      = df.job_type.MakeCage,
    ConstructChair     = df.job_type.ConstructThrone,
    MakeFloodgate      = df.job_type.ConstructFloodgate,
    MakeHatchCover     = df.job_type.ConstructHatchCover,
    MakeSplint         = df.job_type.ConstructSplint,
    MakeTractionBench  = df.job_type.ConstructTractionBench,
    ProcessCloth       = df.job_type.WeaveCloth,
    ProcessThread      = df.job_type.SpinThread,
    CollectWeapons     = nil, -- removed in v50; military hauling reworked
    CollectArmor       = nil,
}

compat.skill = {
    FORGING          = df.job_skill.METALCRAFT,
    WEAPONSMITH      = df.job_skill.FORGE_WEAPON,
    ARMORSMITH       = df.job_skill.FORGE_ARMOR,
    METALSMITH       = df.job_skill.METALCRAFT,
    STRAND_EXTRACTOR = df.job_skill.EXTRACT_STRAND,
    WEAVER           = df.job_skill.WEAVING,
    CLOTHIER         = df.job_skill.CLOTHESMAKING,
    CHEESE_MAKING    = df.job_skill.CHEESEMAKING,
    CUT_GEM          = df.job_skill.CUTGEM,
    ENCRUST_GEM      = df.job_skill.ENCRUSTGEM,
    MECHANIC         = df.job_skill.MECHANICS,
    EXTRACT_STRAND   = df.job_skill.EXTRACT_STRAND,
}

compat.item = {
    BLOCK   = df.item_type.BLOCKS,
    LEATHER = df.item_type.SKIN_TANNED,
}

-- Reactions that replaced hardcoded jobs in DF v50
compat.reaction = {
    BrewDrink      = 'BREW_DRINK_FROM_PLANT',
    BrewDrinkGrowth = 'BREW_DRINK_FROM_PLANT_GROWTH',
    MakeMead       = 'MAKE_MEAD',
    MakeSoapTallow = 'MAKE_SOAP_FROM_TALLOW',
    MakeSoapOil    = 'MAKE_SOAP_FROM_OIL',
    TanHide        = 'TAN_A_HIDE',
    Bookbinding    = 'BIND_BOOK',
    MakeClayHive   = 'MAKE_CLAY_HIVE',
    RenderFat      = 'RENDER_FAT',
}

-- Tiletype shapes: Wall->WALL, Void/Abyss removed in 53.16
compat.shape = {
    Wall  = df.tiletype_shape.WALL,
    Floor = df.tiletype_shape.FLOOR,
    -- Void / Abyss no longer exist; treat as EMPTY
    Void  = df.tiletype_shape.EMPTY,
    Abyss = df.tiletype_shape.EMPTY,
}

-- ============================================================
-- Runtime raw-subtype resolution
-- Subtypes are indices into world.raws.itemdefs.* — they are raw-driven,
-- so resolve them by raw id string at runtime (never hardcode numbers).
-- ============================================================

local subtype_cache = {}

-- Find item subtype index by raw id (e.g. item_type WEAPON, id 'ITEM_WEAPON_PICK')
-- Returns -1 when not found (safe default for "no subtype").
function compat.subtype_by_id(item_type, raw_id)
    if raw_id == nil then return -1 end
    local cache_key = tostring(item_type) .. ':' .. raw_id
    if subtype_cache[cache_key] ~= nil then
        return subtype_cache[cache_key]
    end
    local result = -1
    local count = dfhack.items.getSubtypeCount(item_type)
    if count then
        for i = 0, count - 1 do
            local def = dfhack.items.getSubtypeDef(item_type, i)
            if def and def.id == raw_id then
                result = i
                break
            end
        end
    end
    subtype_cache[cache_key] = result
    return result
end

-- Weapon subtypes (df-ai names -> raw ids)
compat.weapon = {
    PICK          = { raw_id = 'ITEM_WEAPON_PICK' },
    BATTLE_AXE    = { raw_id = 'ITEM_WEAPON_AXE_BATTLE' },
    SHORT_SWORD   = { raw_id = 'ITEM_WEAPON_SWORD_SHORT' },
    CROSSBOW      = { raw_id = 'ITEM_WEAPON_CROSSBOW' },
    -- r3.13: the raw is SHORT_SWORD training; the old id resolved to nil,
    -- which queued a MakeWeapon order with subtype -1 and crashed DF in
    -- every order-name lookup (start-of-game SIGSEGV)
    SWORD_TRAINING = { raw_id = 'ITEM_WEAPON_SWORD_SHORT_TRAINING' },
    AXE_TRAINING  = { raw_id = 'ITEM_WEAPON_AXE_TRAINING' },
    SPEAR_TRAINING = { raw_id = 'ITEM_WEAPON_SPEAR_TRAINING' },
}

function compat.weapon_subtype(name)
    local def = compat.weapon[name]
    if not def then return -1 end
    return compat.subtype_by_id(df.item_type.WEAPON, def.raw_id)
end

-- Tool subtypes (stepladder, wheelbarrow, etc. are TOOLS in modern DF)
compat.tool = {
    STEPLADDER  = 'ITEM_TOOL_STEPLADDER',
    WHEELBARROW = 'ITEM_TOOL_WHEELBARROW',
    NEST_BOX    = 'ITEM_TOOL_NEST_BOX',
    HIVE        = 'ITEM_TOOL_HIVE',
    JUG         = 'ITEM_TOOL_JUG',
    PICK        = 'ITEM_TOOL_PICK',
    AXE         = 'ITEM_TOOL_AXE',
    -- C++ stock_item::food_storage — the large pot (brewing container)
    FOOD_STORAGE = 'ITEM_TOOL_LARGE_POT',
}

function compat.tool_subtype(name)
    local raw_id = compat.tool[name]
    if not raw_id then return -1 end
    return compat.subtype_by_id(df.item_type.TOOL, raw_id)
end

-- Armor-piece subtypes span several item types in modern DF
compat.armor = {
    HELM       = { item_type = df.item_type.HELM,   raw_id = 'ITEM_HELM_HELM' },
    MAIL_SHIRT = { item_type = df.item_type.ARMOR,  raw_id = 'ITEM_ARMOR_MAIL_SHIRT' },
    BREASTPLATE = { item_type = df.item_type.ARMOR, raw_id = 'ITEM_ARMOR_BREASTPLATE' },
    GREAVES    = { item_type = df.item_type.PANTS,  raw_id = 'ITEM_PANTS_GREAVES' },
    GAUNTLETS  = { item_type = df.item_type.GLOVES, raw_id = 'ITEM_GLOVES_GAUNTLETS' },
    HIGH_BOOT  = { item_type = df.item_type.SHOES,  raw_id = 'ITEM_SHOES_BOOTS' },
    SHIELD     = { item_type = df.item_type.SHIELD, raw_id = 'ITEM_SHIELD_SHIELD' },
}

function compat.armor_subtype(name)
    local def = compat.armor[name]
    if not def then return -1, -1 end
    return def.item_type, compat.subtype_by_id(def.item_type, def.raw_id)
end

-- Ammo subtype
function compat.ammo_subtype(name)
    if name == 'BOLT' then
        return compat.subtype_by_id(df.item_type.AMMO, 'ITEM_AMMO_BOLTS')
    end
    return -1
end

-- ============================================================
-- Furniture categories: df-ai's furniture model maps each category to a
-- concrete (item_type, job_type) pair in 53.16 (mostly subtype-less).
-- ============================================================

local IT = df.item_type
local JT = df.job_type

compat.furniture = {
    BED            = { item_type = IT.BED,           job = JT.ConstructBed,          subtype = -1 },
    CHAIR          = { item_type = IT.CHAIR,         job = JT.ConstructThrone,       subtype = -1 },
    TABLE          = { item_type = IT.TABLE,         job = JT.ConstructTable,        subtype = -1 },
    DOOR           = { item_type = IT.DOOR,          job = JT.ConstructDoor,         subtype = -1 },
    CHEST          = { item_type = IT.BOX,           job = JT.ConstructChest,        subtype = -1 },
    BOX            = { item_type = IT.BOX,           job = JT.ConstructChest,        subtype = -1 },
    BAG            = { item_type = IT.BAG,           job = JT.ConstructBag,          subtype = -1 },
    BIN            = { item_type = IT.BIN,           job = JT.ConstructBin,          subtype = -1 },
    CABINET        = { item_type = IT.CABINET,       job = JT.ConstructCabinet,      subtype = -1 },
    WEAPON_RACK    = { item_type = IT.WEAPONRACK,    job = JT.ConstructWeaponRack,   subtype = -1 },
    ARMOR_STAND    = { item_type = IT.ARMORSTAND,    job = JT.ConstructArmorStand,   subtype = -1 },
    STATUE         = { item_type = IT.STATUE,        job = JT.ConstructStatue,       subtype = -1 },
    COFFIN         = { item_type = IT.COFFIN,        job = JT.ConstructCoffin,       subtype = -1 },
    SLAB           = { item_type = IT.SLAB,          job = JT.ConstructSlab,         subtype = -1 },
    QUERN          = { item_type = IT.QUERN,         job = JT.ConstructQuern,        subtype = -1 },
    MILLSTONE      = { item_type = IT.MILLSTONE,     job = JT.ConstructMillstone,    subtype = -1 },
    CAGE           = { item_type = IT.CAGE,          job = JT.MakeCage,              subtype = -1 },
    BARREL         = { item_type = IT.BARREL,        job = JT.MakeBarrel,            subtype = -1 },
    BUCKET         = { item_type = IT.BUCKET,        job = JT.MakeBucket,            subtype = -1 },
    FLASK          = { item_type = IT.FLASK,         job = JT.MakeFlask,             subtype = -1 },
    GOBLET         = { item_type = IT.GOBLET,        job = JT.MakeGoblet,            subtype = -1 },
    CHAIN          = { item_type = IT.CHAIN,         job = JT.MakeChain,             subtype = -1 },
    ROPE           = { item_type = IT.CHAIN,         job = JT.MakeChain,             subtype = -1 },
    BACKPACK       = { item_type = IT.BACKPACK,      job = JT.MakeBackpack,          subtype = -1 },
    QUIVER        = { item_type = IT.QUIVER,        job = JT.MakeQuiver,            subtype = -1 },
    SPLINT         = { item_type = IT.SPLINT,        job = JT.ConstructSplint,       subtype = -1 },
    TRACTION_BENCH = { item_type = IT.TRACTION_BENCH, job = JT.ConstructTractionBench, subtype = -1 },
    FLOODGATE      = { item_type = IT.FLOODGATE,     job = JT.ConstructFloodgate,    subtype = -1 },
    HATCH_COVER    = { item_type = IT.HATCH_COVER,   job = JT.ConstructHatchCover,   subtype = -1 },
    PIPE_SECTION   = { item_type = IT.PIPE_SECTION,  job = JT.MakePipeSection,      subtype = -1 },
    ANVIL          = { item_type = IT.ANVIL,         job = JT.ForgeAnvil,            subtype = -1 },
    -- Tool-based furniture
    STEPLADDER     = { item_type = IT.TOOL,          job = JT.MakeTool, subtype = 'STEPLADDER' },
    WHEELBARROW    = { item_type = IT.TOOL,          job = JT.MakeTool, subtype = 'WHEELBARROW' },
    NEST_BOX       = { item_type = IT.TOOL,          job = JT.MakeTool, subtype = 'NEST_BOX' },
    HIVE           = { item_type = IT.TOOL,          job = JT.MakeTool, subtype = 'HIVE' },
    SCREW          = { item_type = IT.TRAPCOMP, job = JT.MakeTrapComponent, subtype = 'ITEM_TRAPCOMP_ENORMOUSCORKSCREW' },
    JUG            = { item_type = IT.TOOL,          job = JT.MakeTool, subtype = 'JUG' },
}

-- Resolve a furniture category to a queue-order triple
-- (job_type, item_type, item_subtype) for the manager.
function compat.furniture_order(name)
    local def = compat.furniture[name]
    if not def then return nil end
    local subtype = def.subtype
    if def.item_type == IT.TRAPCOMP and IT.TRAPCOMP then
        subtype = compat.subtype_by_id(IT.TRAPCOMP, subtype)
    elseif type(subtype) == 'string' then
        subtype = compat.tool_subtype(subtype)
    end
    return def.job, def.item_type, subtype
end

-- ============================================================
-- Modern manager orders (workquota_handlerst in 53.16)
-- ============================================================

-- ============================================================
-- r3.13 ORDER VALIDATION — why df-ai crashed at the start of a game
--
-- DF and DFHack's own UI render every manager order through
-- interface_button_building_new_jobst::text(), which resolves the item
-- by TYPE + SUBTYPE. Passing subtype -1 for a type that *has* subtypes
-- indexes the raw table with -1 ("table[-1]"), reads a garbage pointer
-- and takes the whole game down with SIGSEGV inside
-- viewscreen_dwarfmodest::logic — every frame, forever, because the bad
-- order stays in world.manager_orders. This was the crash at the start
-- of a game (`ConstructMechanisms` orders carried the obsolete
-- item_type TRAPCOMP → nil → NONE with subtype -1, plus any raw id that
-- failed to resolve). The AI must never queue an order it cannot name.
-- ============================================================

local order_warned = {}

local function order_warn(key, msg)
    if order_warned[key] then return false end
    order_warned[key] = true
    dfhack.printerr('[df-ai] manager order skipped: ' .. msg)
    return true
end

-- Does this item type carry subtypes at all? (BED does not, WEAPON does)
function compat.item_type_has_subtypes(item_type)
    if item_type == nil or item_type < 0 then return false end
    local ok, n = pcall(dfhack.items.getSubtypeCount, item_type)
    return (ok and n and n > 0) or false
end

-- Is the (item_type, subtype) pair nameable? -1 is only legal when the
-- type has no subtypes; otherwise it must be a real index.
function compat.subtype_ok(item_type, subtype)
    subtype = subtype or -1
    if subtype == -1 then
        return not compat.item_type_has_subtypes(item_type)
    end
    if subtype < 0 then return false end
    local ok, n = pcall(dfhack.items.getSubtypeCount, item_type)
    return ok and n and subtype < n
end

-- Is a raw reaction present in the loaded world? (custom-order name lookup
-- crashes on unknown names just like the item subtypes above)
function compat.reaction_exists(name)
    if not name or name == '' then return false end
    local lists = {}
    pcall(function() lists[#lists + 1] = df.global.world.raws.reactions.reactions end)
    pcall(function() lists[#lists + 1] = df.global.world.raws.reactions end)
    for _, list in ipairs(lists) do
        for _, r in ipairs(list) do
            local id = nil
            pcall(function() id = r.code end)
            if not id then pcall(function() id = r.id end) end
            if id == name then return true end
        end
    end
    return false
end

-- The item type a job type is *defined* to produce (df.job_type.attrs.item)
function compat.job_item_type(job_type)
    local ok, attrs = pcall(function() return df.job_type.attrs[job_type] end)
    if ok and attrs then return attrs.item end
    return nil
end

-- Item types where a subtype is MANDATORY. These are the families
-- df-ai builds orders for (weapons, ammo, tools, armor pieces); -1 in any
-- of them makes the game index the raw table with -1. Other types (BED,
-- FOOD, CLOTH, ...) accept -1 as "no particular subtype".
local EQUIP_TYPES = {}
for _, name in ipairs{ 'WEAPON', 'AMMO', 'TOOL', 'ARMOR', 'HELM', 'GLOVES',
    'SHOES', 'PANTS', 'SHIELD', 'TRAPCOMP' } do
    local v = df.item_type[name]
    if v ~= nil then EQUIP_TYPES[v] = name end
end

-- Validate an order before it reaches the game. Returns true, or
-- false + reason. Keeps a one-time console message per problem.
function compat.order_is_valid(opts)
    local job_type = opts.job_type
    if not job_type then return false, 'missing job_type' end

    local reaction = opts.reaction_name
    if reaction then
        if job_type ~= df.job_type.CustomReaction then
            return false, 'reaction_name on a non-CustomReaction order'
        end
        if not compat.reaction_exists(reaction) then
            return false, 'unknown reaction ' .. tostring(reaction)
        end
    elseif job_type == df.job_type.CustomReaction then
        return false, 'CustomReaction order without a reaction_name'
    end

    local item_type = opts.item_type
    if item_type == nil then item_type = df.item_type.NONE end
    local subtype = opts.item_subtype
    if subtype == nil then subtype = -1 end

    local equip_name = EQUIP_TYPES[item_type]
    if equip_name then
        if subtype < 0 then
            return false, string.format('%s order with no item subtype', equip_name)
        end
        if not compat.subtype_ok(item_type, subtype) then
            return false, string.format('%s subtype %s is out of range',
                equip_name, tostring(subtype))
        end
    elseif subtype ~= -1 and not compat.subtype_ok(item_type, subtype) then
        return false, string.format('item type %s cannot carry subtype %s',
            tostring(item_type), tostring(subtype))
    end

    -- a job that produces equipment must carry that equipment's item type:
    -- DF names the order from the JOB's item type, so NONE + subtype -1 is
    -- the same out-of-range lookup one level up
    local expected = compat.job_item_type(job_type)
    if expected ~= nil and EQUIP_TYPES[expected] and item_type ~= expected then
        return false, string.format('job %s expects item_type %s, got %s',
            tostring(job_type), EQUIP_TYPES[expected], tostring(item_type))
    end

    return true
end

function compat.get_orders_vector()
    local handler = df.global.world.manager_orders
    if handler then return handler.all end
    return nil
end

function compat.get_next_order_id()
    local handler = df.global.world.manager_orders
    if handler then return handler.manager_order_next_id end
    return 0
end

-- Create a standard manager order. For reaction-based products pass
-- `reaction_name` (brew/soap/tan/book/...) — job_type must then be
-- CustomReaction.
-- Returns the created order (not yet inserted) or nil.
function compat.create_order(opts)
    -- r3.13: never insert an order the game/DFHack cannot name
    local ok_order, why = compat.order_is_valid(opts)
    if not ok_order then
        order_warn(tostring(opts.job_type) .. '/' .. tostring(opts.item_type)
            .. '/' .. tostring(opts.item_subtype) .. '/' .. tostring(opts.reaction_name), why)
        return nil
    end
    local order = df.manager_order:new()
    order.job_type = opts.job_type
    order.item_type = opts.item_type or df.item_type.NONE
    order.item_subtype = opts.item_subtype or -1
    order.mat_type = opts.mat_type or -1
    order.mat_index = opts.mat_index or -1
    if opts.reaction_name then
        order.reaction_name = opts.reaction_name
    end
    -- r3.8: memorial slabs carry the ghost's histfig id (C++
    -- manager_order_template.hist_figure_id)
    if opts.hist_figure_id and opts.hist_figure_id >= 0 then
        pcall(function() order.hist_figure_id = opts.hist_figure_id end)
    end
    order.amount_left = opts.amount or 1
    order.amount_total = opts.amount or 1
    -- df.manager_order:new() leaves frequency=-1. Unlike a UI-created
    -- order, that order never schedules work even when marked active.
    order.frequency = df.workquota_frequency_type.OneTime
    order.id = compat.get_next_order_id()
    local handler = df.global.world.manager_orders
    if handler then
        handler.manager_order_next_id = handler.manager_order_next_id + 1
        handler.all:insert('#', order)
    end
    -- Let DF activate the finite batch; active=true without a scheduled
    -- frequency left earlier Lua orders permanently inert.
    if order.status then
        order.status.validated = true
        order.status.active = false
    end
    return order
end

-- r3.13: drop manager orders the game cannot name. A save written by an
-- older build still contains them, and DF renders every order's name on
-- every frame (interface_button_building_new_jobst::text), so a poisoned
-- save crashes on every load even after the creation bug is fixed. Runs
-- once per fort load, before stocks queues anything new.
function compat.sanitize_manager_orders()
    local result = { removed = 0, kept = 0, repaired = 0 }
    local handler = df.global.world and df.global.world.manager_orders
    local orders = handler and handler.all
    if not orders then return result end
    for i = #orders - 1, 0, -1 do
        local o = orders[i]
        local job_type, item_type, subtype, reaction = nil, nil, nil, nil
        pcall(function()
            job_type = o.job_type
            item_type = o.item_type
            subtype = o.item_subtype
            reaction = o.reaction_name
        end)
        local ok = compat.order_is_valid({
            job_type = job_type,
            item_type = item_type,
            item_subtype = subtype,
            reaction_name = (reaction and reaction ~= '') and reaction or nil,
        })
        if ok then
            -- Migrate only the invalid sentinel produced by older builds;
            -- never alter a user's valid daily/weekly/repeating schedule.
            if o.frequency == -1 then
                o.frequency = df.workquota_frequency_type.OneTime
                o.status.active = false
                result.repaired = result.repaired + 1
            end
            result.kept = result.kept + 1
        else
            pcall(function() orders:erase(i) end)
            result.removed = result.removed + 1
        end
    end
    if result.repaired > 0 then
        dfhack.println('[df-ai] repaired scheduling of ' .. result.repaired
            .. ' manager order(s) left by an older build')
    end
    if result.removed > 0 then
        dfhack.println('[df-ai] removed ' .. result.removed
            .. ' unnameable manager order(s) left by an older build')
    end
    return result
end

-- ============================================================
-- Fortress entity helpers (replaces ui.civ_id / ui.assignments)
-- ============================================================

-- Returns the fortress historical_entity (site government), or nil.
function compat.fort_entity()
    local main = df.global.plotinfo and df.global.plotinfo.main
    if main and main.fortress_entity then
        return main.fortress_entity
    end
    return nil
end

function compat.fort_entity_id()
    local e = compat.fort_entity()
    return e and e.id or -1
end

-- Fortress position assignments (broker, bookkeeper, ...)
-- 53.16 REMOVED historical_entity.assignments; the assignments now live
-- in assignments_by_type (a vector of per-position-type vectors). Reading
-- a field that does not exist THROWS in the DFHack wrapper, so both
-- layouts are probed with pcall and flattened into a plain Lua array.
function compat.assignments()
    local e = compat.fort_entity()
    if not e then return {} end
    local out = {}

    -- 0.47 layout: flat vector
    local ok_flat, flat = pcall(function() return e.assignments end)
    if ok_flat and flat then
        for _, a in ipairs(flat) do out[#out + 1] = a end
        return out
    end

    -- 53.16 layout: vector of per-type vectors
    local ok_bt, by_type = pcall(function() return e.assignments_by_type end)
    if ok_bt and by_type then
        for _, vec in ipairs(by_type) do
            local ok_v = pcall(function()
                for _, a in ipairs(vec) do out[#out + 1] = a end
            end)
            if not ok_v then
                -- not a nested vector — maybe an assignment directly
                pcall(function()
                    if vec.histfig then out[#out + 1] = vec end
                end)
            end
        end
    end
    return out
end

-- Find the holder unit id of a fortress position by code ('BROKER', ...)
-- Returns -1 when the position is vacant or not found.
function compat.position_holder(code)
    local e = compat.fort_entity()
    if not e then return -1 end
    local ok_pos, positions = pcall(function() return e.positions and e.positions.own end)
    if not ok_pos or not positions then return -1 end
    for _, pos in ipairs(positions) do
        if pos.code == code then
            for _, assign in ipairs(compat.assignments()) do
                if assign.position_id == pos.id and assign.histfig >= 0 then
                    -- histfig -> historical figure; resolve to unit
                    local histfig = df.historical_figure.find(assign.histfig)
                    if histfig then
                        local unit_id = histfig.unit_id
                        if unit_id and unit_id >= 0 then
                            return unit_id
                        end
                    end
                end
            end
        end
    end
    return -1
end

-- ============================================================
-- Map tile predicates for cavern searches
-- ============================================================

local function tile_at(x, y, z)
    local ok, block = pcall(function() return dfhack.maps.getTileBlock(x, y, z) end)
    if not ok or not block then return nil end
    local tt, des, block_flags
    ok, tt = pcall(function() return block.tiletype[x % 16][y % 16] end)
    if not ok then return nil end
    ok, des = pcall(function() return block.designation[x % 16][y % 16] end)
    if not ok then return nil end
    ok, block_flags = pcall(function() return block.flags end)
    return tt, des, block_flags
end

local function tile_attrs(x, y, z)
    local tt = tile_at(x, y, z)
    if tt == nil then return nil, nil end
    local ok, attrs = pcall(function() return df.tiletype.attrs[tt] end)
    if not ok or not attrs then return nil, nil end
    local shape, mat
    local ok_s, s = pcall(function() return attrs.shape end)
    if ok_s then shape = s end
    local ok_m, m = pcall(function() return attrs.material end)
    if ok_m then mat = m end
    return shape, mat
end

function compat.tile_shape(x, y, z)
    local shape = tile_attrs(x, y, z)
    return shape
end

-- DFHack 53.16 does not expose df.tiletype_shape.attrs. Classify the
-- common DF shape groups explicitly (mirrors the table in rooms.lua).
local WALL_SHAPES, FLOOR_SHAPES
local function ensure_shape_groups()
    if WALL_SHAPES then return end
    WALL_SHAPES, FLOOR_SHAPES = {}, {}
    for _, name in ipairs({ 'WALL', 'FORTIFICATION', 'TREE', 'TWIG', 'BRANCH', 'TRUNK_BRANCH', 'ROOT' }) do
        local v = df.tiletype_shape and df.tiletype_shape[name]
        if v ~= nil then WALL_SHAPES[v] = true end
    end
    for _, name in ipairs({ 'FLOOR', 'BOULDER', 'PEBBLES', 'RAMP', 'RAMP_TOP' }) do
        local v = df.tiletype_shape and df.tiletype_shape[name]
        if v ~= nil then FLOOR_SHAPES[v] = true end
    end
end

local function basic_shape_of(shape)
    if shape == nil then return nil end
    ensure_shape_groups()
    if WALL_SHAPES[shape] then return 'Wall' end
    if FLOOR_SHAPES[shape] then return 'Floor' end
    return nil
end

function compat.tile_basic_shape(x, y, z)
    return basic_shape_of(tile_attrs(x, y, z))
end

function compat.tile_material(x, y, z)
    local _, mat = tile_attrs(x, y, z)
    return mat
end

function compat.tile_designation(x, y, z)
    local _, des = tile_at(x, y, z)
    return des
end

local function material_in(mat, names)
    if mat == nil then return false end
    local mats = df.tiletype_material
    if not mats then return false end
    for _, name in ipairs(names) do
        if mat == mats[name] then return true end
    end
    return false
end

function compat.tile_in_rock(x, y, z, allow_ice)
    local rock_mats = { 'STONE', 'MINERAL', 'SOIL', 'ROOT' }
    if allow_ice then rock_mats[#rock_mats + 1] = 'FROZEN_LIQUID' end
    for dx = -1, 1 do
        for dy = -1, 1 do
            local sx, sy = x + dx, y + dy
            local shape, mat = tile_attrs(sx, sy, z)
            if shape == nil then return false end
            if basic_shape_of(shape) ~= 'Wall' then return false end
            if not material_in(mat, rock_mats) then return false end
        end
    end
    return true
end

function compat.tile_cavern_floor(x, y, z)
    local des = compat.tile_designation(x, y, z)
    if not des or not des.d or not des.d.hidden then return false end
    local flow = des.flow_size
    if flow == nil then
        local ok_flow, v = pcall(function() return des.d.flow_size end)
        flow = ok_flow and v or 0
    end
    if flow ~= 0 then return false end
    local shape, mat = tile_attrs(x, y, z)
    if basic_shape_of(shape) ~= 'Floor' then return false end
    return material_in(mat,
        { 'STONE', 'MINERAL', 'SOIL', 'ROOT', 'GRASS_LIGHT', 'GRASS_DARK', 'PLANT' })
end

function compat.tile_undiscovered_cavern(x, y, z)
    local des = compat.tile_designation(x, y, z)
    if not des or not des.d or not des.d.feature_global then return false end
    local feature_id
    local ok, block = pcall(function() return dfhack.maps.getTileBlock(x, y, z) end)
    if ok and block then
        local ok_gf, gf = pcall(function() return block.global_feature end)
        if ok_gf then feature_id = gf end
    end
    if feature_id == nil or feature_id < 0 then return false end
    local ok_regions, regions = pcall(function() return df.global.world.underground_regions end)
    if not ok_regions or not regions then return false end
    for _, region in ipairs(regions) do
        if region and region.id == feature_id then
            local ok_init, init = pcall(function() return region.feature_init end)
            if not ok_init or not init then return false end
            local ok_disc, disc = pcall(function()
                return init.flags.is_set(init.flags, df.feature_init_flags.Discovered)
            end)
            if ok_disc then return not disc end
            local ok_flag, flag = pcall(function() return init.flags.Discovered end)
            if ok_flag then return not flag end
            return false
        end
    end
    return false
end

function compat.spiral_search(center, radius_x, radius_y, predicate)
    local seen = {}
    for ring = 0, math.max(radius_x, radius_y) do
        for dx = -ring, ring do
            for dy = -ring, ring do
                if math.max(math.abs(dx), math.abs(dy)) == ring then
                    local x, y = center.x + dx, center.y + dy
                    local key = x .. ',' .. y
                    if not seen[key] then
                        seen[key] = true
                        if math.abs(dx) <= radius_x and math.abs(dy) <= radius_y then
                            local found = predicate({ x = x, y = y, z = center.z })
                            if found then return { x = x, y = y, z = center.z } end
                        end
                    end
                end
            end
        end
    end
    return nil
end

-- ============================================================
-- Misc helpers
-- ============================================================

-- Civzone (activity zone) construction for 53.16
function compat.new_civzone()
    return df.building_civzonest:new()
end

-- Is this item already claimed by a job? (replaces general_ref IS_JOB scan)
function compat.item_in_job(item)
    if not item or not item.specific_refs then return false end
    for _, ref in ipairs(item.specific_refs) do
        if ref.type == df.specific_ref_type.JOB then
            return true
        end
    end
    return false
end

-- ============================================================
-- Bitfield field access (DF 53.16)
-- ============================================================
-- In DF 53.16 EVERY bitfield struct (unit_flags1/2/3, job_flags,
-- announcement_flags, ...) exposes its bits as FLAT fields:
--   unit.flags1.inactive, job.flags.suspend
-- There is NO `.bits` sub-struct: reading `.bits` THROWS
-- "Cannot read field unit_flags1.bits: not found." Inside a pcall the
-- throw is silent, so the old `.bits` accesses simply never did
-- anything (threat tagging, ghost detection, pause detection, job
-- unsuspend...). The helper returns the struct itself when it has the
-- requested flat field, otherwise `.bits` (old 0.47 layout / test
-- mocks), otherwise nil.
function compat.bitfield(flags, field)
    if not flags then return nil end
    local ok, v = pcall(function() return flags[field] end)
    if ok and v ~= nil then return flags end
    local okb, bits = pcall(function() return flags.bits end)
    if okb and bits ~= nil then
        local ok2, v2 = pcall(function() return bits[field] end)
        if ok2 and v2 ~= nil then return bits end
    end
    -- neither layout knows the field: still return flags if it looks
    -- like a bitfield (mock structs often have the field set to false,
    -- which is ~= nil above, so this is only the "absent" fallback)
    return flags
end

-- ============================================================
-- Linked-list iteration (DF 53.16)
-- ============================================================
-- df.global.world.jobs.list is a job_list_link USERDATA, not a Lua
-- table: { item = job, prev = link, next = link }. DFHack scripts
-- iterate it with utils.listpairs() (next_df_list). A plain
-- `ipairs(world.jobs.list)` yields ZERO items (and `#` throws), which
-- silently disabled every job scan in the port: update_jobs never
-- un-suspended anything, check_idle never matched a single job, and
-- dig_job_positions never saw an active Digging job.
--
-- for_each_in_list() walks the real linked list and still accepts the
-- plain-table / df-vector mocks used by the unit tests (0-based when
-- [0] exists, else 1-based).
function compat.for_each_in_list(list, fn)
    if not list then return end
    local ok_next, nxt = pcall(function() return list.next end)
    if ok_next and nxt ~= nil then
        local node = nxt
        while node do
            local ok_item, item = pcall(function() return node.item end)
            if ok_item and item then fn(item) end
            local ok_n, n = pcall(function() return node.next end)
            node = ok_n and n or nil
        end
        return
    end
    if type(list) == 'table' then
        local i = 0
        if list[0] == nil then i = 1 end
        while true do
            local v = list[i]
            if v == nil then break end
            fn(v)
            i = i + 1
        end
    end
end

-- Iterate world.jobs.list (or a jobs container) with for_each_in_list.
function compat.each_job(world, fn)
    local jobs = world and world.jobs
    if not jobs then return end
    compat.for_each_in_list(jobs.list, fn)
end

-- Count jobs in world.jobs.list (0 for an empty/missing list).
function compat.count_jobs(world)
    local n = 0
    compat.each_job(world, function() n = n + 1 end)
    return n
end

return compat
