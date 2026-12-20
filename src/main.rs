mod app;
mod colour;
mod companion;
mod oklab;
mod render;
mod theme;

use std::{path::PathBuf, process::ExitCode};

use colour::{NameList, Vision};
use tiny_skia::Pixmap;

const USAGE: &str = "\
huepick: pick a colour from the screen, with its name and how colour-blind eyes see it

usage:
  huepick [options]                 pick; prints the hex (or JSON with --json)
  huepick describe <colour>         name and vision simulations of a hex, as JSON
  huepick name <colour>             the nearest name only
  huepick companion                 a chip by the pointer naming the colour under it;
                                    run again to stop it
  huepick demo <out.png> [--shot <in.ppm>]
                                    render the overlay offline, for previews and CI

options:
  --json            print the full description on pick
  -a, --autocopy    copy the hex to the clipboard with wl-copy
  --list full|bestof   name list (default full: about 32,000 names)
  --vision normal|protan|deutan|tritan|achroma   start in a simulated view
  --severity <0..1> strength of the simulation (default 1)
  --theme <file>    theme file (default $XDG_CONFIG_HOME/huepick/theme.conf)
  --font <family>   body font, by fontconfig name (default: the theme file's font)
  --radius-scale <n>  corner roundness, as noctalia's shell.corner_radius_scale (default 1)
";

pub struct Args {
    pub json: bool,
    pub autocopy: bool,
    pub list: NameList,
    pub vision: Vision,
    pub severity: f32,
    pub theme: Option<PathBuf>,
    pub font: Option<String>,
    pub radius_scale: f32,
    pub positional: Vec<String>,
    pub shot: Option<PathBuf>,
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
        positional: Vec::new(),
        shot: None,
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
            "--severity" => a.severity = val()?.parse().map_err(|_| "bad severity".to_string())?,
            "--theme" => a.theme = Some(val()?.into()),
            "--font" => a.font = Some(val()?),
            "--radius-scale" => a.radius_scale = val()?.parse().map_err(|_| "bad radius scale".to_string())?,
            "--shot" => a.shot = Some(val()?.into()),
            _ => a.positional.push(arg),
        }
    }
    Ok(a)
}

pub fn load_ppm(bytes: &[u8]) -> Option<Pixmap> {
    // P6 <w> <h> <max> then raw RGB; grim writes no comments
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let s = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(std::str::from_utf8(&bytes[s..i]).ok()?.to_string());
    }
    i += 1;
    if fields[0] != "P6" || fields[3] != "255" {
        return None;
    }
    let (w, h): (u32, u32) = (fields[1].parse().ok()?, fields[2].parse().ok()?);
    let rgb = bytes.get(i..i + (w * h * 3) as usize)?;
    let mut pm = Pixmap::new(w, h)?;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
        d[..3].copy_from_slice(s);
        d[3] = 255;
    }
    Some(pm)
}

/// A test card for previews: hue sweep, a red/green row that protan and deutan
/// eyes confuse, and a grey ramp.
fn test_shot(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let data = pm.data_mut();
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let c = if y < h / 2 {
                let lch = [0.7 - 0.3 * (y as f32 / (h / 2) as f32), 0.15, fx * 360.0];
                let (a, b) = (lch[1] * lch[2].to_radians().cos(), lch[1] * lch[2].to_radians().sin());
                oklab_to_rgb([lch[0], a, b])
            } else if y < h * 3 / 4 {
                let band = (x * 8 / w) as usize;
                [[196, 60, 52], [112, 140, 48], [204, 120, 40], [92, 160, 90], [214, 76, 120], [86, 110, 200], [120, 92, 170], [60, 150, 160]][band]
            } else {
                let g = (fx * 255.0) as u8;
                [g, g, g]
            };
            let i = ((y * w + x) * 4) as usize;
            data[i..i + 3].copy_from_slice(&c);
            data[i + 3] = 255;
        }
    }
    pm
}

fn oklab_to_rgb([l, a, b]: [f32; 3]) -> [u8; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    oklab::linear_to_rgb([
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ])
}

fn demo(args: &Args) -> Result<(), String> {
    let out_path = args.positional.get(1).ok_or("demo needs an output path")?;
    let shot = match &args.shot {
        Some(p) => load_ppm(&std::fs::read(p).map_err(|e| e.to_string())?).ok_or("not a P6 PPM")?,
        None => test_shot(1920, 1080),
    };
    let theme = theme::Theme::load(args.theme.clone(), args.font.clone());
    let fonts = theme::Fonts::load(theme.font_family.as_deref());
    let base = render::filter_frame(&shot, args.vision, args.severity);
    let mut out = Pixmap::new(shot.width(), shot.height()).unwrap();
    let (w, h) = (shot.width() as f32, shot.height() as f32);
    let sel = render::Selection {
        cursor: (w * 0.42, h * 0.68),
        anchor: Some((w * 0.30, h * 0.58)),
        hover_size: 1,
    };
    let fr = render::Frame { base: &base, truth: &shot, sel: Some(sel), u: 1.0 };
    let opt = render::Options { list: args.list, severity: args.severity, vision: args.vision, radius_scale: args.radius_scale };
    render::render(&mut out, &fr, &theme, &fonts, &opt);
    out.save_png(out_path).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            if e.is_empty() {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            eprintln!("huepick: {e}\n\n{USAGE}");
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
        Some("companion") => companion::toggle(&args),
        Some("chip") => chip_demo(&args),
        Some(o) => Err(format!("unknown command {o}")),
        None => match app::run(&args) {
            Ok(Some(c)) => {
                if args.autocopy {
                    let _ = std::process::Command::new("wl-copy").arg(colour::hex(c)).status();
                }
                if args.json {
                    println!("{}", colour::describe_json(c, args.list, args.severity));
                } else {
                    println!("{}", colour::hex(c));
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

/// `huepick chip <colour> <out.png>`: the companion chip offline, at 2×, for CI previews.
fn chip_demo(args: &Args) -> Result<(), String> {
    let c = args.positional.get(1).and_then(|c| colour::parse_hex(c)).ok_or("needs a colour like #3a7bd5")?;
    let out_path = args.positional.get(2).ok_or("needs an output path")?;
    let theme = theme::Theme::load(args.theme.clone(), args.font.clone());
    let fonts = theme::Fonts::load(theme.font_family.as_deref());
    let opt = render::Options { list: args.list, severity: args.severity, vision: args.vision, radius_scale: args.radius_scale };
    let mut out = Pixmap::new((render::CHIP.0 * 2.0) as u32, (render::CHIP.1 * 2.0) as u32).unwrap();
    render::chip(&mut out, c, &theme, &fonts, &opt, 2.0);
    out.save_png(out_path).map_err(|e| e.to_string())
}
