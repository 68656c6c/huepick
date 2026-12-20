// Turns the colour name lists into static tables with an OKLab grid index, so a
// lookup at runtime only visits a few cells instead of every name.

use std::{env, fmt::Write as _, fs, path::Path};

#[allow(dead_code)]
mod oklab {
    include!("src/oklab.rs");
}
use oklab::*;

fn table(name: &str, csv: &str, out: &mut String) {
    let mut rows: Vec<(String, [u8; 3])> = csv
        .lines()
        .skip(1)
        .filter_map(|l| {
            let (n, h) = l.rsplit_once(',')?;
            Some((n.trim().to_string(), parse_hex(h)?))
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows.dedup_by(|a, b| a.0 == b.0);

    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); GRID * GRID * GRID];
    let mut labs = Vec::with_capacity(rows.len());
    for (i, (_, rgb)) in rows.iter().enumerate() {
        let lab = rgb_to_oklab(*rgb);
        let [x, y, z] = grid_cell(lab);
        cells[(x * GRID + y) * GRID + z].push(i as u32);
        labs.push(lab);
    }

    let up = name.to_uppercase();
    writeln!(out, "pub static {up}_NAMES: &[&str] = &[").unwrap();
    for (n, _) in &rows {
        writeln!(out, "{n:?},").unwrap();
    }
    writeln!(out, "];\npub static {up}_RGB: &[[u8; 3]] = &[").unwrap();
    for (_, c) in &rows {
        writeln!(out, "[{},{},{}],", c[0], c[1], c[2]).unwrap();
    }
    writeln!(out, "];\npub static {up}_LAB: &[[f32; 3]] = &[").unwrap();
    for l in &labs {
        writeln!(out, "[{:?},{:?},{:?}],", l[0], l[1], l[2]).unwrap();
    }
    let mut start = Vec::with_capacity(cells.len() + 1);
    let mut items = Vec::new();
    for c in &cells {
        start.push(items.len() as u32);
        items.extend_from_slice(c);
    }
    start.push(items.len() as u32);
    writeln!(out, "];\npub static {up}_CELL_START: &[u32] = &{start:?};").unwrap();
    writeln!(out, "pub static {up}_CELL_ITEMS: &[u32] = &{items:?};").unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=data");
    println!("cargo:rerun-if-changed=src/oklab.rs");
    let mut out = String::new();
    table("full", &fs::read_to_string("data/colornames.csv").unwrap(), &mut out);
    table("bestof", &fs::read_to_string("data/colornames.bestof.csv").unwrap(), &mut out);
    let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("names.rs");
    fs::write(dest, out).unwrap();
}
