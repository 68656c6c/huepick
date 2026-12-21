# huepick

A colour picker for Wayland, Windows and Android that names the colour and
shows how it looks to each type of colour blindness.

![huepick sampling an area](docs/example.png)

Click for a pixel or drag for an area. The card gives the nearest of ~32,000
colour names, HEX/RGB/HSL/OKLCH, and the colour as protan, deutan, tritan and
greyscale eyes see it. Alt shows the whole screen through each of those. Text
is set in Atkinson Hyperlegible Next, which ships inside huepick; `--font` or a
`font =` line in the theme file picks another.

## Install

```nix
inputs.huepick = {
  url = "github:68656c6c/huepick";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

Then add `inputs.huepick.packages.${system}.default` to your packages, or try
it with `nix run github:68656c6c/huepick`. Needs a compositor with
wlr-layer-shell and, to see the screen, wlr-screencopy or
ext-image-copy-capture (niri, sway, Umbriel, Hyprland); companion mode needs
both of those. No other program is run to take the picture.

## Use

```
huepick                      # pick, print the hex
huepick --json -a            # print JSON, copy as the card marks it
huepick describe '#3a7bd5'   # describe without picking
huepick companion            # toggle a chip by the pointer that names the colour under it
```

Keys: click or Enter picks, drag samples an area, scroll resizes, Alt changes
the view, Tab cycles what gets copied (hex, RGB, HSL, OKLCH; remembered), Esc
or right click cancels, and ? shows them all. `huepick keys` shows the same
card on its own; drag it anywhere, close it with Esc or its ×.

## Windows

Each release has one `.exe`. Double click it for a tray icon: win+alt+c picks
and copies, win+alt+n toggles the companion, and its menu can start it with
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

For now every APK is signed with the public debug key in
`android/debug.keystore`, so check a download with `gh attestation verify` as
for Windows. A release is signed with your own key instead once the repository
has the secrets `ANDROID_KEYSTORE` (the keystore in base64),
`ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`;
moving to it means uninstalling once.

## Noctalia

`plugin/` is a noctalia plugin (a fork of oldirtty/color_picker) that uses
huepick and shows the name in its panel. The package installs it to
`share/noctalia-plugins` for use as a `path` plugin source, and
`share/huepick/theme.conf.template` as a user template so the card follows the
shell's colours. A pick from it copies the format its card marks.

## Note

huepick was largely written with AI assistance (vibe coded). It has been tested
by hand on Linux (niri and Umbriel) and on Windows. The Android app has been
run on an emulator only.
