--!nonstrict
-- Bar [[widget]] entry:
-- Left Click: opens the panel,
-- Right Click: picks a color directly
-- and copies the hex to clipboard (no panel).

local glyph = noctalia.getConfig("glyph")
local tr_color_picker = noctalia.tr("color_picker")

local function render()
  barWidget.setGlyph(glyph)
  barWidget.setTooltip(tr_color_picker)
end

-- Tells this widget from the ones on other bars and monitors.
local me = tostring(barWidget.outputName()) .. "-" .. tostring(math.random()) .. "-" .. tostring(os.clock())

function onClick()
  noctalia.state.set("panelOpener", me)
  noctalia.togglePanel("68656c6c/huepick:panel")
end

-- the panel was closed for a pick from the screen, which is over
noctalia.state.watch("panelReturn", function()
  if noctalia.state.get("panelOpener") == me then
    noctalia.togglePanel("68656c6c/huepick:panel")
  end
end)

function onRightClick()
  noctalia.runAsync("noctalia msg plugin 68656c6c/huepick:service all pick", function(result)
    if result.exitCode ~= 0 then
      noctalia.notifyError(tr_color_picker, noctalia.tr("could_not_parse"))
    end
  end)
end

render()
