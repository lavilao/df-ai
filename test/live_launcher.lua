-- Run in DFHack with a fort loaded and gui/launcher closed. Only selects
-- entries in the help panel. No search result is executed.
local helpdb = require('helpdb')
local launcher = dfhack.script_environment('gui/launcher')
assert(not launcher.view, 'Close gui/launcher before running this check')
local names = {'df-ai'}
for _,name in ipairs{'blueprint','camera','compat','config','embark','persist',
        'plan','population','priorities','rooms','stocks','trade','uihelp'} do
    table.insert(names, 'df-ai/' .. name)
end
local ok,err = pcall(function()
    for _,name in ipairs(names) do
        dfhack.run_command('gui/launcher', name)
        local help = launcher.view.subviews.help
        local label = help.subviews.help_label
        assert(help.cur_entry == name and label:getTextHeight() > 1, name)
        local text = label.text_to_wrap:gsub('%s+', ' ')
        assert(text:find('enable df-ai', 1, true), name)
        if name == 'df-ai' or name == 'df-ai/camera' then
            assert(text:find('df-ai disable camera', 1, true), name)
        end
        print(name, label:getTextHeight(), helpdb.get_entry_short_help(name))
    end
end)
if launcher.view then launcher.view:dismiss() end
if not ok then error(err) end
