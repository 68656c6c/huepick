#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

use std::{path::PathBuf, process::ExitCode};

use huepick_core::{
    Pixmap, colour,
    colour::{CopyFormat, NameList, Vision},
    load_ppm, panel, render, test_shot,
    theme::{Fonts, Theme},
};

const USAGE: &str = "\
huepick: pick a colour from the screen, with its name and how colour-blind eyes see it

usage:
  huepick [pick] [options]          pick; prints the hex (or JSON with --json)
  huepick describe <colour>         name and vision simulations of a hex, as JSON
  huepick name <colour>             the nearest name only
  huepick window                    the colour in full: change it, copy it in any format,
                                    see it as each type of colour blindness does
  huepick companion                 a chip by the pointer naming the colour under it;
                                    run again to stop it
  huepick keys                      the keys, on their own
  huepick demo <out.png> [--shot <in.ppm>]
                                    render the overlay offline, for previews and CI
";

#[cfg(windows)]
const USAGE_PLATFORM: &str = "\
  huepick tray                      stay in the tray: win+alt+c picks, win+alt+n
                                    toggles the companion; what a double click starts
";
#[cfg(not(windows))]
const USAGE_PLATFORM: &str = "\
  huepick tray                      an icon in the bar that opens the window, with a menu
                                    for a pick and the companion
";

const USAGE_OPTIONS: &str = "
options:
  --json            print the full description on pick
  -a, --autocopy    copy the colour to the clipboard, as the card marks it
  --copy hex|rgb|hsl|oklch   what to copy (default: the last choice; Tab cycles it)
  --list full|bestof   name list (default full: about 32,000 names)
  --vision normal|protan|deutan|tritan|achroma   start in a simulated view
  --severity <0..1> strength of the simulation (default 1)
  --theme <file>    theme file (default: huepick/theme.conf in the config folder)
  --font <family>   body font (default: the theme file's, else Atkinson Hyperlegible Next)
  --radius-scale <n>  corner roundness, as noctalia's shell.corner_radius_scale (default 1)
";

#[cfg(target_os = "linux")]
const USAGE_AT: &str = "\
  --at bottom|top|center   where `huepick window` opens (default bottom); drag it elsewhere
";
#[cfg(not(target_os = "linux"))]
const USAGE_AT: &str = "";

fn usage() -> String {
    format!("{USAGE}{USAGE_PLATFORM}{USAGE_OPTIONS}{USAGE_AT}")
}

pub struct Args {
    pub json: bool,
    pub autocopy: bool,
    pub list: NameList,
    pub vision: Vision,
    pub severity: f32,
    pub theme: Option<PathBuf>,
    pub font: Option<String>,
    pub radius_scale: f32,
    pub copy: CopyFormat,
    pub positional: Vec<String>,
    pub shot: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    pub at: platform::At,
}

impl Args {
    pub fn options(&self) -> render::Options {
        render::Options { list: self.list, severity: self.severity, vision: self.vision, radius_scale: self.radius_scale, copy: self.copy, copy_word: true, keys: false, keys_hover: false }
    }
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        json: false,
        autocopy: false,
        list: NameList::Full,
        vision: Vision::Normal,
        severity: 1.0,
        theme: None,
        font: None,
        radius_scale: 1.0,
        copy: CopyFormat::load(),
        positional: Vec::new(),
        shot: None,
        #[cfg(target_os = "linux")]
        at: platform::At::Bottom,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Err(String::new()),
            "--json" => a.json = true,
            "-a" | "--autocopy" => a.autocopy = true,
            "--list" => {
                a.list = match val()?.as_str() {
                    "full" => NameList::Full,
                    "bestof" => NameList::BestOf,
                    o => return Err(format!("unknown list {o}")),
                }
            }
            "--vision" => {
                let v = val()?;
                a.vision = Vision::parse(&v).ok_or(format!("unknown vision {v}"))?;
            }
            "--severity" => a.severity = severity(&val()?)?,
            "--theme" => a.theme = Some(val()?.into()),
            "--font" => a.font = Some(val()?),
            "--radius-scale" => a.radius_scale = val()?.parse().map_err(|_| "bad radius scale".to_string())?,
            "--shot" => a.shot = Some(val()?.into()),
            #[cfg(target_os = "linux")]
            "--at" => {
                a.at = match val()?.as_str() {
                    "bottom" => platform::At::Bottom,
                    "top" => platform::At::Top,
                    "center" => platform::At::Center,
                    o => return Err(format!("unknown place {o}")),
                }
            }
            "--copy" => {
                let v = val()?;
                a.copy = CopyFormat::parse(&v).ok_or(format!("unknown format {v}"))?;
            }
            _ => a.positional.push(arg),
        }
    }
    Ok(a)
}

/// The strength of a simulation; "nan" and "inf" parse as numbers too.
fn severity(v: &str) -> Result<f32, String> {
    v.parse().ok().filter(|s| (0.0..=1.0).contains(s)).ok_or(format!("severity {v} is not a number from 0 to 1"))
}

#[cfg(test)]
mod tests {
    use super::severity;

    #[test]
    fn a_severity_is_a_number_from_0_to_1() {
        assert_eq!(severity("0.5"), Ok(0.5));
        assert_eq!(severity("1"), Ok(1.0));
        for bad in ["nan", "inf", "-0.1", "1.5", "half"] {
            assert!(severity(bad).is_err(), "{bad}");
        }
    }
}

/// The options this was started with, without the command itself, for a
/// huepick that it starts.
fn forwarded(command: &str) -> Vec<String> {
    let mut all: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = all.iter().position(|a| a == command) {
        all.remove(i);
    }
    all
}

/// Why another huepick failed, from what it wrote to stderr.
fn last_line(stderr: &str) -> &str {
    let line = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("failed without a message");
    line.trim_start_matches("huepick: ")
}

fn theme_and_fonts(args: &Args) -> (Theme, Fonts) {
    let theme = Theme::load_over(platform::base_theme(), args.theme.clone(), args.font.clone());
    let fonts = Fonts::load(theme.font_family.as_deref(), platform::find_font);
    (theme, fonts)
}

fn demo(args: &Args) -> Result<(), String> {
    let out_path = args.positional.get(1).ok_or("demo needs an output path")?;
    let shot = match &args.shot {
        Some(p) => load_ppm(&std::fs::read(p).map_err(|e| e.to_string())?).ok_or("not a P6 PPM")?,
        None => test_shot(1920, 1080),
    };
    let (theme, fonts) = theme_and_fonts(args);
    let base = render::filter_frame(&shot, args.vision, args.severity);
    let mut out = Pixmap::new(shot.width(), shot.height()).unwrap();
    let (w, h) = (shot.width() as f32, shot.height() as f32);
    let sel = render::Selection {
        cursor: (w * 0.42, h * 0.68),
        anchor: Some((w * 0.30, h * 0.58)),
        hover_size: 1,
    };
    let dimmed = render::dim_frame(&base, &theme);
    let fr = render::Frame { base: &base, dimmed: &dimmed, truth: &shot, sel: Some(sel), u: 1.0 };
    render::render(&mut out, &fr, &theme, &fonts, &args.options());
    out.save_png(out_path).map_err(|e| e.to_string())
}

/// `huepick chip <colour> <out.png>`: the companion chip offline, at 2×, for CI previews.
fn chip_demo(args: &Args) -> Result<(), String> {
    let c = args.positional.get(1).and_then(|c| colour::parse_hex(c)).ok_or("needs a colour like #3a7bd5")?;
    let out_path = args.positional.get(2).ok_or("needs an output path")?;
    let (theme, fonts) = theme_and_fonts(args);
    let mut out = Pixmap::new((render::CHIP.0 * 2.0) as u32, (render::CHIP.1 * 2.0) as u32).unwrap();
    render::chip(&mut out, c, &theme, &fonts, &args.options(), 2.0);
    out.save_png(out_path).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    #[cfg(windows)]
    let console = platform::attach_console();
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            if e.is_empty() {
                print!("{}", usage());
                return ExitCode::SUCCESS;
            }
            eprintln!("huepick: {e}\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    let colour_arg = || {
        args.positional
            .get(1)
            .and_then(|c| colour::parse_hex(c))
            .ok_or("needs a colour like #3a7bd5")
    };
    let res: Result<(), String> = match args.positional.first().map(String::as_str) {
        Some("describe") => colour_arg().map(|c| println!("{}", colour::describe_json(c, args.list, args.severity))).map_err(Into::into),
        Some("name") => colour_arg().map(|c| println!("{}", colour::nearest(c, args.list).name)).map_err(Into::into),
        Some("demo") => demo(&args),
        Some("companion") => platform::companion(&args),
        Some("chip") => chip_demo(&args),
        Some("window") => platform::window(&args),
        #[cfg(target_os = "linux")]
        Some("clip") => platform::clip(args.positional.get(1).is_some_and(|a| a == "read")),
        Some("keys") => platform::keys(&args),
        Some("panel") => panel_demo(&args),
        Some("keycard") => keycard_demo(&args),
        Some("tray") => platform::tray(&args),
        // started from Explorer, with nothing to print to
        #[cfg(windows)]
        None if !console => platform::tray(&args),
        Some(o) if o != "pick" => Err(format!("unknown command {o}")),
        _ => match platform::pick(&args) {
            Ok(Some((c, format))) => {
                panel::recent::picked(c);
                let copied = if args.autocopy { platform::copy(&format.value(c)) } else { Ok(()) };
                if args.json {
                    println!("{}", colour::picked_json(c, args.list, args.severity, format));
                } else {
                    println!("{}", colour::hex(c));
                }
                if let Err(e) = copied {
                    // 3: picked, but not copied
                    eprintln!("huepick: {e}");
                    return ExitCode::from(3);
                }
                Ok(())
            }
            Ok(None) => return ExitCode::from(1),
            Err(e) => Err(e),
        },
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("huepick: {e}");
            ExitCode::from(2)
        }
    }
}

/// `huepick panel <colour> <out.png>`: the window offline, at 2×, for CI previews.
fn panel_demo(args: &Args) -> Result<(), String> {
    let c = args.positional.get(1).and_then(|c| colour::parse_hex(c)).ok_or("needs a colour like #3a7bd5")?;
    let out_path = args.positional.get(2).ok_or("needs an output path")?;
    let (theme, fonts) = theme_and_fonts(args);
    let mut recent = panel::recent::Recent { selected: Some(panel::code::Shade::solid(c)), colours: Vec::new() };
    for v in colour::Vision::ALL {
        recent.push(panel::code::Shade { rgb: colour::simulate(c, v, args.severity), alpha: if v == Vision::Tritan { 0.5 } else { 1.0 } });
    }
    let mut p = panel::Panel::new(theme, fonts, args.options(), recent);
    p.set_companion(Some(false));
    let mut out = Pixmap::new((panel::SIZE.0 * 2.0) as u32, (panel::SIZE.1 * 2.0) as u32).unwrap();
    p.draw(&mut out, 2.0);
    out.save_png(out_path).map_err(|e| e.to_string())
}

/// `huepick keycard <out.png>`: the key reference offline, at 2×, for CI previews.
fn keycard_demo(args: &Args) -> Result<(), String> {
    let out_path = args.positional.get(1).ok_or("needs an output path")?;
    let (theme, fonts) = theme_and_fonts(args);
    let (w, h) = render::keys_size(Some(platform::KEYS));
    let mut out = Pixmap::new((w * 2.0).ceil() as u32, (h * 2.0).ceil() as u32).unwrap();
    render::keys(&mut out, 0.0, 0.0, Some(platform::KEYS), false, &theme, &fonts, &args.options(), 2.0);
    out.save_png(out_path).map_err(|e| e.to_string())
}
