# The huepick window

**Why:** the noctalia panel (pick, see and edit a colour, copy it in any
format) is only there for people who run noctalia. Windows and other Linux
desktops get the same thing as a window of huepick's own.

**Goals:** the three parts together on both systems: the screen picker, the
window, the companion. The window looks and behaves as the noctalia panel
does. A Linux download that needs no Nix.

**Not now:** GNOME and KDE, a tray icon on Linux, any change to Android or the
noctalia plugin.

## Approaches

1. **Draw it with huepick's own renderer (chosen).** One window, written once
   in `core`, shown by each platform's own code. Same look as the card, no new
   dependency; text fields have to be written.
2. A ready-made toolkit (egui, iced, GTK). Less to write, but a larger program
   that looks like something else.
3. Native controls on each system. Two windows to keep alike.

## Parts

- `core/src/panel/`: the window without a display.
  - `code.rs`: a colour with its opacity, written and read in each format.
  - `field.rs`: a line of text being edited.
  - `recent.rs`: the selected colour and the last 12, in the state directory.
  - `mod.rs`: what is where, and what a press, key or paste does. It answers
    with what the platform must do: copy, paste, pick, companion, close, move.
  - `draw.rs`: the picture of it.
- `src/linux/window.rs`: a layer-shell surface with those pixels, input and
  clipboard; an xdg toplevel where the compositor has no layer shell.
- `src/windows/window.rs`: a layered window, the same way.
- `huepick window` opens it. Opening it twice brings one window.

## Rules taken from the panel

- A press on a "how it looks" row puts that colour in the fields, another takes
  it out; the row's button copies without that.
- The fields show the colour with its opacity. Enter takes what was typed;
  what cannot be read is put back.
- The first change after opening puts the colour it opened with in the recent
  colours; a pick always goes there.
- "pick from screen" closes the window and opens it again, picked or not. It
  comes back where it was. (One only made invisible would not do: Hyprland blurs
  what is behind it, and the pick would be of that.) The pick copies what its card marks.

- On Linux it opens at an edge of the screen, as the noctalia panel does by its
  bar: the bottom, or what `--at` says. A plain window was tried first; a
  compositor puts one in the middle, each time. It is dragged by relative
  pointer motion, because compositors differ in where they say the pointer is
  on a surface that moves under it.

## The Linux download

A Flatpak was wanted. sway, Hyprland and Umbriel (tried 2026-12-22) keep layer
shell, screen capture and clipboard control from one, and Flatpak hides the
ordinary Wayland socket even from an app that asks for it. Only Umbriel has a
rule to let one through. So there are two: an AppImage that works everywhere,
and the Flatpak for where such a rule can be written.

In a Flatpak each start has its own process numbers, so a huepick that runs is
known by the lock on its pid file, and is stopped by taking that file away.
