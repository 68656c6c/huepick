# huepick

A colour picker for Wayland, Windows and Android that names the colour and
shows how it looks to each type of colour blindness.

![huepick sampling an area](docs/example.png)

Click for a pixel or drag for an area. The card gives the nearest of ~32,000
colour names, HEX/RGB/HSL/OKLCH, and the colour as protan, deutan, tritan and
greyscale eyes see it. Alt shows the whole screen through each of those. Text
is set in Atkinson Hyperlegible Next, which ships inside huepick; `--font` or a
`font =` line in the theme file picks another.

![the huepick window](docs/window.png)

The window has the colour in full: drag or type to change it, press a row of "how
it looks" to work with the colour that eye sees, copy it in any format, go back
to the last 12. "pick from screen" gets the window out of the way, and "companion"
starts a chip that names whatever the pointer passes. On Linux the
window opens at the bottom of the screen, clear of a bar there (`--at top` or
`--at center` for elsewhere); drag it by any bare spot, and it comes back there
after a pick.

## Install

On Linux it needs a compositor with wlr-layer-shell and, to see the screen,
wlr-screencopy or ext-image-copy-capture (niri, sway, Umbriel, Hyprland);
companion mode needs both of those. GNOME and KDE do not have them. No other
program is run to take the picture.

The companion also needs a hardware cursor in Umbriel, sway and others built on
wlroots, which do not say where a cursor drawn in software is. So leave
`WLR_NO_HARDWARE_CURSORS` unset, and `hardware_cursor` on in Umbriel.

### AppImage

Each release has an `.AppImage`: one file, for any distribution of 2022 or
later. Make it executable and open it for the window; from a terminal or a
keybind it takes the commands below.

### Flatpak

Each release has a `.flatpak` too:

```
flatpak install --user huepick-<version>-x86_64.flatpak
```

Compositors keep the screen from a Flatpak. In sway and Hyprland nothing lets one
through, so there it can edit colours but not pick or copy: take the AppImage.
Umbriel lets it through with this in its config:

```toml
[[security_context_rule]]
match.sandbox_engine = 'org\.flatpak'
match.app_id = 'io\.github\._68656c6c\.huepick'
allow_globals = [
  "zwlr_layer_shell_v1",
  "zwlr_screencopy_manager_v1",
  "ext_image_copy_capture_manager_v1",
  "ext_output_image_capture_source_manager_v1",
  "ext_data_control_manager_v1",
]
```

### Nix

```nix
inputs.huepick = {
  url = "github:68656c6c/huepick";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

Then add `inputs.huepick.packages.${system}.default` to your packages, or try
it with `nix run github:68656c6c/huepick`.

## Use

```
huepick                      # pick, print the hex
huepick --json -a            # print JSON, copy as the card marks it
huepick describe '#3a7bd5'   # describe without picking
huepick window               # the window; run again to close it
huepick companion            # toggle a chip by the pointer that names the colour under it
huepick tray                 # an icon in the bar, for use without keybinds
```

Keys: click or Enter picks, drag samples an area, scroll resizes, Alt changes
the view, Tab cycles what gets copied (hex, RGB, HSL, OKLCH; remembered), Esc
or right click cancels, and ? shows them all. `huepick keys` shows the same
card on its own; drag it anywhere, close it with Esc or its ×.

On Linux `huepick tray` puts an icon in any bar that shows tray icons, such as
noctalia or Waybar. A click opens the window; its menu picks, toggles the
companion and can start the icon at login. The app menu has it too, as "Icon in
the bar" on huepick's entry.

## Windows

Each release has one `.exe`. Double click it for the window and a tray
icon that opens it again. win+alt+c picks and copies without the window,
win+alt+n toggles the companion, and the tray menu can start huepick with
Windows. From a terminal it takes the commands above. The card takes the accent
colour and light or dark mode from Windows; `%APPDATA%\huepick\theme.conf`
overrides them. Check a download against `SHA256SUMS`, or that this repo's CI
built it:

```
gh attestation verify huepick-<version>-x86_64-windows.exe --repo 68656c6c/huepick
```

## Android

![The app picking a pixel, picking an area, and a colour in its history](docs/android.png)

Picks from a picture you open, take, or share to huepick from another app,
and asks for no permission. Touch for a pixel, or drag with "area" on for an
average; an S Pen hovers, taps and drags as the mouse does. Two fingers zoom.
A pick shows its name and code, and "details" opens the desktop's card; a tap on
the card closes it. "copy" copies the pick and keeps it in the history; "view"
shows the picture as each kind of colour vision sees it. The colours follow your
wallpaper from Android 12.
Pictures over 4096 pixels are scaled down, and all are read as sRGB.

Each release has an `.apk`. To build one: `nix develop .#android`, then
`./gradlew assembleDebug` in `android/` (`testDebugUnitTest` and
`connectedDebugAndroidTest` run the tests).

Releases after 0.5.1 are signed with huepick's own key. Coming from 0.5.1 or
before means uninstalling once, which clears the history: those were signed with
the public debug key in `android/debug.keystore`, as builds of your own are. A
fork signs its releases with its own key once it has the secrets
`ANDROID_KEYSTORE` (the keystore in base64), `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`.

## Noctalia

`plugin/` is a noctalia plugin (a fork of oldirtty/color_picker) that uses
huepick and shows the name in its panel. The package installs it to
`share/noctalia-plugins` for use as a `path` plugin source, and
`share/huepick/theme.conf.template` as a user template so the card follows the
shell's colours. A pick from it copies the format its card marks.

## Note

huepick was largely written with AI assistance (vibe coded). It has been tested
by hand on Linux (niri and Umbriel), Windows and Android.
