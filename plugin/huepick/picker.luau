--!nonstrict

local COLORSPACE = noctalia.getConfig("main-colorspace")
local color_utils = require("./color.luau")
local picker = {}

local function buildHyprpickerArgs()
  local args = { "hyprpicker", "-a" }

  -- it does not know oklch; what it prints as hex is copied over in the right format
  if COLORSPACE == "rgb" or COLORSPACE == "hsl" then
    table.insert(args, "-f")
    table.insert(args, COLORSPACE)
  end

  -- Off a TTY, hyprpicker prints through printf and swallows "% 9%" from its default hsl
  -- template ("240 5% 9%" -> "240 5%"). A template without "%" keeps the output intact.
  if COLORSPACE == "hsl" then
    table.insert(args, "-o")
    table.insert(args, "'{0} {1} {2}'")
  end

  if noctalia.getConfig("hyprpicker-cursor") then
    table.insert(args, "--cursor")
  end

  if noctalia.getConfig("hyprpicker-disable-preview") then
    table.insert(args, "--disable-preview")
  end

  if noctalia.getConfig("lowercase-hex") then
    table.insert(args, "--lowercase-hex")
  end

  if noctalia.getConfig("hyprpicker-no-zoom") then
    table.insert(args, "--no-zoom")
    return args
  end

  local scale = noctalia.getConfig("hyprpicker-scale")
  if scale ~= nil then
    table.insert(args, "--scale=" .. tostring(scale))
  end

  local radius = noctalia.getConfig("hyprpicker-radius")
  if radius ~= nil then
    table.insert(args, "--radius=" .. tostring(radius))
  end

  return args
end

-- The colour in the main colorspace, as it is copied after a pick.
local function textFor(hex: string): string
  if COLORSPACE == "rgb" then
    return color_utils.formatRgb(hex, 1)
  elseif COLORSPACE == "hsl" then
    return color_utils.formatHsl(hex, 1)
  elseif COLORSPACE == "oklch" then
    return color_utils.formatOklch(hex, 1)
  elseif noctalia.getConfig("lowercase-hex") then
    return hex:lower()
  end
  return hex
end

function picker.severity(): string
  local s = tonumber(noctalia.getConfig("vision-severity")) or 100
  return string.format("%.2f", math.min(math.max(s, 10), 100) / 100)
end

-- Name and colour-blind simulations of one hex, from `huepick describe`.
-- Cached, since the panel asks again on every render.
local described = {}
function picker.describe(hex: string, onResult)
  hex = hex:upper()
  if not hex:match("^#%x%x%x%x%x%x$") then
    onResult(nil)
    return
  end
  local key = hex .. (noctalia.getConfig("name-list") or "full") .. picker.severity()
  if described[key] ~= nil then
    onResult(described[key])
    return
  end
  if not noctalia.commandExists("huepick") then
    onResult(nil)
    return
  end
  local cmd = "huepick describe '" .. hex .. "' --list " .. (noctalia.getConfig("name-list") or "full") .. " --severity " .. picker.severity()
  noctalia.runAsync(cmd, function(result)
    if result.exitCode ~= 0 then
      onResult(nil)
      return
    end
    local info = noctalia.json.decode(result.stdout or "")
    if type(info) == "table" then
      described[key] = info
      onResult(info)
    else
      onResult(nil)
    end
  end, 5000)
end

function picker.runPicker(onResult)
  local tr_color_picker = noctalia.tr("color_picker")
  local tr = function(k, subst)
    if subst then
      return noctalia.tr(k, subst)
    end
    return noctalia.tr(k)
  end

  local selected_picker = noctalia.getConfig("picker_tool") or "huepick"

  if selected_picker == "huepick" then
    if not noctalia.commandExists("huepick") then
      noctalia.notifyError(tr_color_picker, tr("tool_missing", { tool = "huepick" }))
      onResult(nil, nil)
      return
    end

    local argv = "huepick --json --copy " .. (COLORSPACE or "hex") .. " --list " .. (noctalia.getConfig("name-list") or "full") .. " --severity " .. picker.severity()
    local radius = tonumber(noctalia.getSetting("shell.corner_radius_scale"))
    if radius ~= nil then
      argv = argv .. string.format(" --radius-scale %.2f", radius)
    end
    local font = noctalia.getSetting("shell.font_family")
    if type(font) == "string" and font ~= "" then
      argv = argv .. " --font '" .. font:gsub("'", "'\\''") .. "'"
    end
    noctalia.runAsync(argv, function(result)
      -- exit 1 is a cancelled pick
      if result.exitCode ~= 0 then
        if result.exitCode ~= 1 then
          noctalia.log("[HUEPICK] " .. argv .. " failed: " .. tostring(result.stderr))
        end
        onResult(nil, nil)
        return
      end
      local hex = (result.stdout or ""):match("#%x%x%x%x%x%x")
      if hex == nil then
        noctalia.notifyError(tr_color_picker, tr("could_not_parse"))
        onResult(nil, nil)
        return
      end
      hex = hex:upper()
      -- The card marks what is copied, and Tab changes it: what it marked is
      -- what goes on the clipboard. An older huepick does not say.
      local copyText = textFor(hex)
      local info = noctalia.json.decode(result.stdout or "")
      local marked = type(info) == "table" and info.copy
      if type(marked) == "table" and type(marked.value) == "string" then
        copyText = marked.value
        if marked.format == "hex" and noctalia.getConfig("lowercase-hex") then
          copyText = copyText:lower()
        end
      end
      noctalia.copyToClipboard(copyText, "text/plain;charset=utf-8")
      onResult(hex, copyText)
    end, 300000)
  elseif selected_picker == "hyprpicker" then
    if not noctalia.commandExists("hyprpicker") then
      noctalia.notifyError(tr_color_picker, tr("tool_missing", { tool = "hyprpicker" }))
      onResult(nil, nil)
      return
    end

    local argv = table.concat(buildHyprpickerArgs(), " ")
    noctalia.log("[COLOR PICKER] hyprpicker args = " .. argv)

    noctalia.runAsync(argv, function(result)
      if result.exitCode ~= 0 then
        onResult(nil, nil)
        return
      end

      local color = color_utils.parsePickerOutput(result.stdout or "")
      if color == nil then
        noctalia.notifyError(tr_color_picker, tr("could_not_parse"))
        noctalia.log("[COLOR PICKER] hyprpicker stdout = " .. (result.stdout or ""))
        onResult(nil, nil)
        return
      end

      local copyText = textFor(color)

      noctalia.copyToClipboard(copyText, "text/plain;charset=utf-8")
      onResult(color, copyText)
    end, 60000)
  elseif selected_picker == "grim_slurp" then
    local missing = {}
    if not noctalia.commandExists("grim") then
      table.insert(missing, "grim")
    end
    if not noctalia.commandExists("slurp") then
      table.insert(missing, "slurp")
    end

    if #missing > 0 then
      local toolStr = table.concat(missing, " and ")
      noctalia.notifyError(tr_color_picker, tr("tool_missing", { tool = toolStr }))
      onResult(nil, nil)
      return
    end

    -- Freeze screen with grim before slurp opens to prevent overlay artifacts.
    -- Click coordinates are mapped to the outputs' logical layout to extract 3 RGB bytes via od.
    -- Exit codes: 1 = slurp cancelled, 2 = grim failed.
    local minx, miny, maxx, maxy = math.huge, math.huge, -math.huge, -math.huge
    for _, o in ipairs(noctalia.outputs()) do
      minx, miny = math.min(minx, o.x), math.min(miny, o.y)
      maxx, maxy = math.max(maxx, o.x + o.width), math.max(maxy, o.y + o.height)
    end
    if minx == math.huge then
      noctalia.notifyError(tr_color_picker, tr("could_not_parse"))
      noctalia.log("[COLOR PICKER] grim+slurp: no outputs reported")
      onResult(nil, nil)
      return
    end

    local cmd = string.format("MINX=%d MINY=%d LW=%d LH=%d\n", minx, miny, maxx - minx, maxy - miny)
      .. [[
f=$(mktemp "${XDG_RUNTIME_DIR:-/tmp}/color-picker.XXXXXX") || exit 2
trap 'rm -f "$f"' EXIT INT TERM
grim -t ppm "$f" || exit 2
pos=$(slurp -b 00000000 -c 00000000 -p) || exit 1
x=${pos%%,*}; pos=${pos#*,}; y=${pos%% *}
size=$(head -n 2 "$f" | tail -n 1); w=${size% *}; h=${size#* }
hlen=$(head -n 3 "$f" | wc -c)
px=$(( (2 * (x - MINX) + 1) * w / (2 * LW) ))
py=$(( (2 * (y - MINY) + 1) * h / (2 * LH) ))
tail -c +$(( hlen + (py * w + px) * 3 + 1 )) "$f" | head -c 3 | od -An -tu1
]]

    noctalia.runAsync(cmd, function(result)
      if result.exitCode ~= 0 and result.exitCode ~= 2 then
        onResult(nil, nil)
        return
      end

      local r, g, b = (result.stdout or ""):match("(%d+)%s+(%d+)%s+(%d+)")
      if r then
        local hex = string.format(
          "#%02X%02X%02X",
          tonumber(r) :: number,
          tonumber(g) :: number,
          tonumber(b) :: number
        )

        local copyText = textFor(hex)

        noctalia.copyToClipboard(copyText, "text/plain;charset=utf-8")
        onResult(hex, copyText)
      else
        noctalia.notifyError(tr_color_picker, tr("could_not_parse"))
        noctalia.log(
          "[COLOR PICKER] grim+slurp failed, code="
            .. tostring(result.exitCode)
            .. " stdout="
            .. tostring(result.stdout)
            .. " stderr="
            .. tostring(result.stderr)
        )
        onResult(nil, nil)
      end
    end, 60000)
  end
end

return picker
