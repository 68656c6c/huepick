# huepick for Noctalia

![huepick sampling an area](thumbnail.webp)

Pick a colour from the screen and see its name, and how each type of colour
blindness sees it. A bar widget and a panel for Noctalia v5, around the
[huepick](https://github.com/68656c6c/huepick) program. The panel has a colour
picker with alpha, editable HEX, RGB, HSL and OKLCH fields, and the last 12
colours.

It is a fork of oldirtty/color_picker, and still
picks with that plugin's tools if you choose one in the settings.

| Field      | Value |
| ---------- | ----- |
| ID         | `68656c6c/huepick` |
| Plugin API | `43` |
| Entries    | Service: `service`; bar widget: `widget`; panel: `panel` |

## Requirements

`huepick`. It also gives the names and the colour-vision rows, so without it the
panel has neither, whatever picks the colour.

| `picker_tool` | Notes |
| ------------- | ----- |
| `huepick` | The default. Pixels and areas, with the name and the colour-vision views while you pick. |
| `hyprpicker` | [hyprpicker](https://github.com/hyprwm/hyprpicker), with its zoom lens and live preview. |
| `grim_slurp` | [grim](https://github.com/emersion/grim) and [slurp](https://github.com/emersion/slurp). One pixel, no lens and no preview. |

If the chosen tool is not installed, a notification says so.

## Use

A pick is copied in your main format. huepick's card marks that format, and Tab
changes it for that pick; what the card marks is what is copied.

Bar widget:

| Action      | Behaviour |
| ----------- | -------- |
| Left click  | Toggle the panel. |
| Right click | Pick a colour directly: it is copied, added to the history and a notification is shown, without opening the panel. |

Panel:

| Control | Behaviour |
| ------- | -------- |
| Colour area, hue and alpha sliders | Fine-tune the selected colour and its opacity. |
| Preview swatch | Shows the current colour. A checkerboard shows through when the opacity is below 100%. |
| Main format row | Editable fields for the format set in `main-colorspace`: `HEX`, `R` `G` `B`, `H` `S` `L` or `OKLCH`, each with `A`. Press Enter to apply a field. |
| "Pick from screen" | Closes the panel, lets you pick a colour from the screen, then reopens the panel where it was. |
| Copy button | Copies the current colour in the main format, including alpha when it is below 100%. |
| Recent colours | Click a swatch to restore its colour and opacity. |
| How it looks | Press one to put that colour in the fields, and again to go back. Its button copies the hex. |
| Formats | The colour as HEX, RGB, HSL and OKLCH, each with an editable text field and its own copy button. |

The colour you started from is added to the history when you begin editing it in the panel.

Accepted text in the fields:

| Format | Text |
| ---------- | ------ |
| HEX | `#RRGGBB` or `#RRGGBBAA` (the `#` is optional) |
| RGB | `r, g, b` or `r, g, b, a` |
| HSL | `h, s%, l%` or `h, s%, l%, a` (the `%` signs are optional) |
| OKLCH | `l c h` or `l c h / a`; a colour the screen cannot show is cut to one it can |

Alpha can be given as `0`–`1` or as a percentage.

## Settings

| setting                      | type     | default        | description |
| ---------------------------- | -------- | -------------- | ----------- |
| `picker_tool`                | `select` | `"huepick"` | Tool used to pick colours from the screen: `huepick`, `hyprpicker` or `grim_slurp`. |
| `name-list`                  | `select` | `"full"`       | Names to match against: `full` (about 32,000) or `bestof` (5,000). |
| `my-vision`                  | `select` | `"none"`       | Highlights your type of colour vision: `protan`, `deutan`, `tritan` or `achroma`. |
| `vision-severity`            | `int`    | `100`          | How strong the colour-vision simulation is, in percent. |
| `main-colorspace`            | `select` | `"hex"`        | Main format (`hex`, `rgb`, `hsl` or `oklch`): copied after a pick, shown first in the panel, and shown by hyprpicker's live preview, which has no `oklch` and shows hex. |
| `circular-swatch`            | `bool`   | `true`         | Use circular swatches for recent colours. Disable to follow the shell's corner roundness. |
| `lowercase-hex`              | `bool`   | `false`        | Lowercase hex code in the text copied after a screen pick. |
| `notify-on-copy`             | `bool`   | `true`         | Send a notification when a colour is copied, either from a screen pick or from the panel's copy buttons. |
| `hyprpicker-no-zoom`         | `bool`   | `false`        | Turns off the magnifying zoom lens while picking. (Visible only if `picker_tool` = hyprpicker) |
| `hyprpicker-scale`           | `int`    | `10`           | Zoom lens magnification, from `1` to `10`. (Visible only if `picker_tool` = hyprpicker) |
| `hyprpicker-radius`          | `int`    | `100`          | Zoom lens circle radius in pixels, from `1` to `1000`. (Visible only if `picker_tool` = hyprpicker) |
| `hyprpicker-disable-preview` | `bool`   | `false`        | Turns off the live colour preview while picking. (Visible only if `picker_tool` = hyprpicker) |
| `hyprpicker-cursor`          | `bool`   | `false`        | Includes the cursor in the frozen screen preview. (Visible only if `picker_tool` = hyprpicker) |
| `glyph`                      | `glyph`  | `"palette"`    | Glyph of the bar widget. |

## IPC

```bash
# Toggle the panel
noctalia msg panel-toggle 68656c6c/huepick:panel

# Sample a colour without opening the panel
noctalia msg plugin 68656c6c/huepick:service all pick
```

## Notes

* **Timeout:** The plugin asks Noctalia to end a huepick pick after 5 minutes, and one with the other tools after 60 seconds.
* **Why does grim + slurp freeze the screen first?** Like hyprpicker, the plugin captures the screen with grim before slurp opens, then reads the pixel you click from that frozen image. The colour is the one that was on screen when the pick started, layer-shell surfaces such as the bar included, and there is no delay after the click.
* **HSL with hyprpicker:** hyprpicker reports HSL as whole numbers, so with `main-colorspace = "hsl"` the picked colour can be off by a couple of units per RGB channel. HEX and RGB are exact. Also, when it is not attached to a terminal, hyprpicker prints through `printf`, which swallows the `%` signs of its default HSL template. The plugin therefore asks for plain `H S L` values, and hyprpicker's live preview shows them without `%` signs.
* **Credits:** The `grim + slurp` fallback workflow concept draws heavy inspiration from [wl-color-picker](https://github.com/jgmdev/wl-color-picker), adapted seamlessly into a native Noctalia `runAsync` shell pipe to circumvent external package dependencies.
