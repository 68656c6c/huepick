# huepick

A screen colour picker for Wayland that tells you what the colour is called and
how it looks to each type of colour blindness. Made for picking colours when you
can't trust your own eyes to tell them apart.

- Freezes the screen, then follows the pointer with a sample square. Drag to
  sample a rectangle instead: you get its average and its three most common
  colours.
- A noctalia-style card hugs the sample: the nearest of about 32,000 colour names
  ([meodai/color-names](https://github.com/meodai/color-names)), a plain
  description ("dark blue"), HEX, RGB, HSL and OKLCH, a zoomed loupe, and the
  colour as protan, deutan and tritan eyes and greyscale see it, each named.
- Tab cycles the whole frozen screen through those simulations, so you can see
  what others see, or which colours collapse together for you.
- Colours come from noctalia's theme through a user template; without one it
  uses a neutral dark palette. Corner roundness and the font follow the shell
  when the plugin starts it; the bracket corners and figure tag on the sample
  are the one nod to 68656c6c.com.

Names are matched in OKLab, which tracks how different colours look better
than RGB distance. `build.rs` compiles the name lists into static tables with
an OKLab grid, so a lookup checks a few cells instead of every name.
Simulations use Machado, Oliveira and Fernandes (2009) in linear RGB.

## Use

```
huepick                      # pick; prints the hex, exit 1 when cancelled
huepick --json -a            # print everything as JSON, copy the hex
huepick describe '#3a7bd5'   # describe a colour without picking
huepick name '#3a7bd5'
```

In the overlay: click to pick a pixel, drag for an area, scroll to grow the
sample square, Tab to change the simulated view, Enter to pick, Esc or right
click to leave.

Needs `grim` and a compositor with wlr-layer-shell, wlr-screencopy and
wp-viewporter (niri, sway, Umbriel, Hyprland).

## Noctalia plugin

`plugin/` is a noctalia plugin source with `68656c6c/huepick`, a fork of
[oldirtty/color_picker](https://github.com/noctalia-dev/noctalia-plugins) 2.0.0.
It uses huepick as the picker, names the colour in its notification, and shows
the name and the colour-blind rows in its panel. Set "My colour vision" in its
settings to highlight your own row.

The package installs it to `share/noctalia-plugins`, which noctalia can use as
a `path` plugin source.

## Theme template

```toml
[theme.templates.user.huepick]
input_path = "/path/to/theme.conf.template"
output_path = "$XDG_CONFIG_HOME/huepick/theme.conf"
```

with a template like

```
background = #{{colors.surface.default.hex_stripped}}
surface = #{{colors.surface_container.default.hex_stripped}}
on_surface = #{{colors.on_surface.default.hex_stripped}}
on_surface_variant = #{{colors.on_surface_variant.default.hex_stripped}}
primary = #{{colors.primary.default.hex_stripped}}
on_primary = #{{colors.on_primary.default.hex_stripped}}
outline = #{{colors.outline_variant.default.hex_stripped}}

```

`share/huepick/theme.conf.template` in the package is that template.

## Build

```
nix build
nix build .#checks.x86_64-linux.preview   # renders the overlay to PNGs
```
