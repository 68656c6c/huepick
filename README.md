# huepick

A colour picker for Wayland, Windows and Android that names the colour and
shows how it looks to each type of colour blindness.

![huepick sampling an area](docs/example.png)

Click for a pixel or drag for an area. The card gives the nearest of ~32,000
colour names, HEX/RGB/HSL/OKLCH, and the colour as protan, deutan, tritan and
greyscale eyes see it. Tab shows the whole screen through each of those. Text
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

Keys: click or Enter picks, drag samples an area, scroll resizes, Tab changes
the view, Alt cycles what gets copied (hex, RGB, HSL, OKLCH; remembered), Esc
or right click cancels, and ? shows them all. `huepick keys` shows the same
card on its own; drag it anywhere, close it with Esc or its ×.

## Windows

Each release has one `.exe`. Double click it for a tray icon: Win+Alt+C picks
and copies, Win+Alt+N toggles the companion, and its menu can start it with
Windows. From a terminal it takes the commands above. The card takes the accent
colour and light or dark mode from Windows; `%APPDATA%\huepick\theme.conf`
overrides them. Check a download against `SHA256SUMS`, or that this repo's CI
built it:

```
gh attestation verify huepick-<version>-x86_64-windows.exe --repo 68656c6c/huepick
```

## Android

![The app picking a pixel, picking an area, and a colour in its history](docs/android.png)

A phone may not look at another app's screen, so the app picks from a picture:
one you choose, one you take, or one you share to huepick from another app.
Touch the picture for a pixel; slide to aim and lift to pick. With "Area" on, a
drag marks an area and picks its average. An S Pen works as the mouse does on
the desktop: hover to aim, tap for a pixel, drag for an area. Two fingers zoom
and move the picture. "Copy" copies the pick in the format the chip beside it
shows and keeps it under "History", where each colour has every format to copy
and how the four kinds of colour vision see it. "View" shows the whole picture
as each of those sees it.

The names, the codes and the card come from the same code as on the desktop.
The app asks for no permission: Android's own picker and camera app do that
work. A picture longer than 4096 pixels is brought down to that, and a pick is a
pixel of the smaller picture; wide-colour and HDR photos are read as sRGB.

Each release has an `.apk`. To build one yourself, `nix develop .#android`,
then in `android/`:

```
./gradlew assembleDebug        # app/build/outputs/apk/debug/app-debug.apk
./gradlew testDebugUnitTest    # tests that need no device
./gradlew connectedDebugAndroidTest   # tests on a running emulator or a phone
```

For now every APK, a release's too, is signed with the debug key in
`android/debug.keystore`. That key is public, so the signature only lets one
build install over another; to know that this repo's CI built a download, use
`gh attestation verify` as for Windows. Android only installs an update over an
app signed with the same key, so moving to a key of the owner's will mean
uninstalling once. To make that key:

```
keytool -genkeypair -keystore huepick.jks -alias huepick -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 huepick.jks
```

The second line's output goes in the repository secret `ANDROID_KEYSTORE`, and
the passwords and alias in `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_PASSWORD`
and `ANDROID_KEY_ALIAS`; releases are signed with it from then on. Keep the
file: without it no update can be made.

## Noctalia

`plugin/` is a noctalia plugin (a fork of oldirtty/color_picker) that uses
huepick and shows the name in its panel. The package installs it to
`share/noctalia-plugins` for use as a `path` plugin source, and
`share/huepick/theme.conf.template` as a user template so the card follows the
shell's colours.

## Note

huepick was largely written with AI assistance (vibe coded). It has been tested
by hand on Linux (niri and Umbriel) and on Windows. The Android app has been
run on an emulator only.
