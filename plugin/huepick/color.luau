--!nonstrict

local color = {}

function color.hexToRgb(hex)
  local r = tonumber(hex:sub(2, 3), 16)
  local g = tonumber(hex:sub(4, 5), 16)
  local b = tonumber(hex:sub(6, 7), 16)
  return r, g, b
end

function color.rgbToHsl(r, g, b)
  r, g, b = r / 255, g / 255, b / 255
  local max, min = math.max(r, g, b), math.min(r, g, b)
  local h, s, l = 0, 0, (max + min) / 2

  if max ~= min then
    local d = max - min
    s = (l > 0.5) and (d / (2 - max - min)) or (d / (max + min))
    if max == r then
      h = (g - b) / d + ((g < b) and 6 or 0)
    elseif max == g then
      h = (b - r) / d + 2
    else
      h = (r - g) / d + 4
    end
    h = h / 6
  end

  return math.floor(h * 360 + 0.5), math.floor(s * 100 + 0.5), math.floor(l * 100 + 0.5)
end

function color.hslToHex(h, s, l)
  local sf, lf = s / 100, l / 100

  local function hueToRgb(p, q, t)
    if t < 0 then
      t = t + 1
    end
    if t > 1 then
      t = t - 1
    end
    if t < 1 / 6 then
      return p + (q - p) * 6 * t
    end
    if t < 1 / 2 then
      return q
    end
    if t < 2 / 3 then
      return p + (q - p) * (2 / 3 - t) * 6
    end
    return p
  end

  local r, g, b
  if sf == 0 then
    r, g, b = lf, lf, lf
  else
    local q = (lf < 0.5) and (lf * (1 + sf)) or (lf + sf - lf * sf)
    local p = 2 * lf - q
    local hn = h / 360
    r = hueToRgb(p, q, hn + 1 / 3)
    g = hueToRgb(p, q, hn)
    b = hueToRgb(p, q, hn - 1 / 3)
  end

  return string.format("#%02X%02X%02X", math.floor(r * 255 + 0.5), math.floor(g * 255 + 0.5), math.floor(b * 255 + 0.5))
end

function color.formatHex(hex: string, alpha: number): string
  if alpha < 1 then
    local alphaVal = math.floor(alpha * 255 + 0.5)
    if hex:match("%l") then
      return hex .. string.format("%02x", alphaVal)
    else
      return hex .. string.format("%02X", alphaVal)
    end
  end
  return hex
end

function color.formatRgb(hex, alpha)
  local r, g, b = color.hexToRgb(hex)
  if alpha < 1 then
    return string.format("rgba(%d, %d, %d, %.2f)", r, g, b, alpha)
  end
  return string.format("rgb(%d, %d, %d)", r, g, b)
end

function color.formatHsl(hex, alpha)
  local r, g, b = color.hexToRgb(hex)
  local h, s, l = color.rgbToHsl(r, g, b)
  if alpha < 1 then
    return string.format("hsla(%d, %d%%, %d%%, %.2f)", h, s, l, alpha)
  end
  return string.format("hsl(%d, %d%%, %d%%)", h, s, l)
end

-- OKLab as huepick itself has it (core/src/oklab.rs), so both write the same codes.
function color.hexToOklch(hex)
  local function lin(c)
    c = c / 255
    return c <= 0.04045 and c / 12.92 or ((c + 0.055) / 1.055) ^ 2.4
  end
  local r, g, b = color.hexToRgb(hex)
  r, g, b = lin(r), lin(g), lin(b)
  local l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b) ^ (1 / 3)
  local m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b) ^ (1 / 3)
  local s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b) ^ (1 / 3)
  local A = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s
  local B = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s
  local chroma = math.sqrt(A * A + B * B)
  -- a grey has no hue, only what is left over from rounding
  local hue = chroma < 0.0005 and 0 or math.deg(math.atan2(B, A)) % 360
  return 0.21045426 * l + 0.7936178 * m - 0.004072047 * s, chroma, hue
end

-- A colour no screen can show is cut to the nearest value of each channel.
function color.oklchToHex(L, chroma, hue)
  local A, B = chroma * math.cos(math.rad(hue)), chroma * math.sin(math.rad(hue))
  local l = (L + 0.3963377774 * A + 0.2158037573 * B) ^ 3
  local m = (L - 0.1055613458 * A - 0.0638541728 * B) ^ 3
  local s = (L - 0.0894841775 * A - 1.2914855480 * B) ^ 3
  local function byte(c)
    c = math.min(math.max(c, 0), 1)
    c = c <= 0.0031308 and c * 12.92 or 1.055 * c ^ (1 / 2.4) - 0.055
    return math.floor(c * 255 + 0.5)
  end
  return string.format(
    "#%02X%02X%02X",
    byte(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    byte(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    byte(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)
  )
end

-- The three numbers as they are written: a hue that rounds to a full turn is 0.
function color.oklchParts(hex)
  local l, c, h = color.hexToOklch(hex)
  h = math.floor(h * 10 + 0.5) / 10
  return string.format("%.3f", l), string.format("%.3f", c), string.format("%.1f", h >= 360 and 0 or h)
end

function color.formatOklch(hex, alpha)
  local l, c, h = color.oklchParts(hex)
  if alpha < 1 then
    return string.format("oklch(%s %s %s / %.2f)", l, c, h, alpha)
  end
  return string.format("oklch(%s %s %s)", l, c, h)
end

function color.parsePickerOutput(output)
  output = output:gsub("%s+$", "")

  -- Tries Hex first
  local hex = output:match("#%x%x%x%x%x%x")
  if hex then
    noctalia.log("[COLOR PICKER] hex = " .. hex)
    return hex:upper()
  end

  -- Tries HSL: "H S% L%" or "H S L" (H no %, S/L optional %)
  local h, s, l = output:match("^(%d+)%s+(%d+)%%?%s+(%d+)%%?$")
  if h then
    noctalia.log("[COLOR PICKER] hsl = " .. h .. ", " .. s .. ", " .. l)
    h, s, l = tonumber(h), tonumber(s), tonumber(l)
    if h <= 360 and s <= 100 and l <= 100 then
      return color.hslToHex(h, s, l)
    end
  end

  -- Tries RGB
  local r, g, b = output:match("^(%d+)%s+(%d+)%s+(%d+)$")
  if r then
    noctalia.log("[COLOR PICKER] rgb = " .. r .. ", " .. g .. ", " .. b)
    r, g, b = tonumber(r), tonumber(g), tonumber(b)
    if r <= 255 and g <= 255 and b <= 255 then
      return string.format("#%02X%02X%02X", r, g, b)
    end
  end

  return nil
end

function color.parseHexText(text: string)
  local clean = text:match("^#?(%x+)$")
  if clean == nil then
    return nil, nil
  end

  if #clean == 6 then
    return "#" .. clean:upper(), nil
  elseif #clean == 8 then
    local hex = "#" .. clean:sub(1, 6):upper()
    local a = tonumber(clean:sub(7, 8), 16)
    return hex, a / 255
  end
  return nil, nil
end

function color.parseRgbText(text: string)
  local r, g, b, a_str = text:match("^%s*(%d+)%s*,%s*(%d+)%s*,%s*(%d+)%s*[,]?%s*([%d%.]*)")
  if r == nil then
    return nil, nil
  end
  r, g, b = tonumber(r), tonumber(g), tonumber(b)
  if r > 255 or g > 255 or b > 255 then
    return nil, nil
  end

  local hex = string.format("#%02X%02X%02X", r, g, b)
  local alpha = nil
  if a_str and a_str ~= "" then
    alpha = tonumber(a_str)
    if alpha and alpha > 1 then
      alpha = alpha / 100
    end
  end
  return hex, alpha
end

function color.parseHslText(text: string)
  local h, s, l, a_str = text:match("^%s*(%d+)%s*,%s*(%d+)%%?%s*,%s*(%d+)%%?%s*[,]?%s*([%d%.]*)")
  if h == nil then
    return nil, nil
  end
  h, s, l = tonumber(h), tonumber(s), tonumber(l)

  local hex = color.hslToHex(h, s, l)

  local alpha = nil
  if a_str and a_str ~= "" then
    alpha = tonumber(a_str)
    if alpha and alpha > 1 then
      alpha = alpha / 100
    end
  end
  return hex, alpha
end

function color.parseOklchText(text: string)
  local l, c, h, a_str = text:match("^%s*([%d%.]+)[%s,]+([%d%.]+)[%s,]+([%d%.]+)%s*[,/]?%s*([%d%.]*)")
  l, c, h = tonumber(l), tonumber(c), tonumber(h)
  if l == nil or c == nil or h == nil or l > 1 or c > 0.5 or h > 360 then
    return nil, nil
  end

  local alpha = nil
  if a_str and a_str ~= "" then
    alpha = tonumber(a_str)
    if alpha and alpha > 1 then
      alpha = alpha / 100
    end
  end
  return color.oklchToHex(l, c, h), alpha
end

return color
