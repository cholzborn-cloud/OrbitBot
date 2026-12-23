//! The map of the chat cards (maintainer, 2026-12-18: "mach ne schönere karte"): the server draws
//! it itself as an SVG picture, in the app's light and dark look and sharp on every screen.
//!
//! The data are vector tiles in the OpenMapTiles schema (`tiles.rs`); the user's browser never
//! talks to a tile server. `picture` takes the few tiles a view needs, [`decode`] reads them, [`draw`] writes the SVG: land, water, green,
//! buildings, roads by rank, rails, then the names, each only where it does not touch another.

use crate::tiles;
use serde_json::Value;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt::Write as _;
use std::path::Path;

/// What to draw. Zoom as everywhere in the app: the world is 256 · 2^zoom pixels wide.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub lat: f64,
    pub lon: f64,
    pub zoom: f64,
    pub width: u32,
    pub height: u32,
    pub dark: bool,
    pub english: bool,
    /// Boxes (x, y, width, height) the app puts its pins and cards on: no name is written there.
    pub covered: Vec<[f64; 4]>,
}

/// Reads `covered` from the address: "x,y,w,h;x,y,w,h", at most 80 boxes.
pub fn boxes(text: &str) -> Vec<[f64; 4]> {
    text.split(';')
        .take(80)
        .filter_map(|one| {
            let numbers: Vec<f64> = one.split(',').filter_map(|n| n.parse().ok()).collect();
            <[f64; 4]>::try_from(numbers)
                .ok()
                .filter(|b| b.iter().all(|n| n.is_finite()))
        })
        .collect()
}

impl View {
    /// Inside the limits of the route: zoom 1 to 19, 64 to 2400 pixels a side.
    pub fn is_valid(&self) -> bool {
        self.lat.is_finite()
            && self.lat.abs() <= 85.06
            && self.lon.is_finite()
            && self.lon.abs() <= 180.0
            && (1.0..=19.0).contains(&self.zoom)
            && (64..=2400).contains(&self.width)
            && (64..=2400).contains(&self.height)
    }

    fn tile_zoom(&self) -> u32 {
        (self.zoom.floor() as i64 - 1).clamp(0, i64::from(tiles::MAX_ZOOM)) as u32
    }
}

/// The map could not be drawn: no tile came.
#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable;

/// The map of `view` as an SVG picture (blocking).
pub fn picture(data_dir: &Path, view: &View) -> Result<String, Unavailable> {
    let z = view.tile_zoom();
    let n = 1i64 << z;
    let frame = Frame::new(view);
    let wanted = frame.tiles();
    let base = &tiles::upstream_base();
    let loaded: Vec<Option<(i64, i64, Vec<u8>)>> = std::thread::scope(|scope| {
        let tasks: Vec<_> = wanted
            .iter()
            .map(|&(x, y)| {
                scope.spawn(move || {
                    let (column, row) = (x.rem_euclid(n) as u32, y as u32);
                    tiles::tile(data_dir, base, z, column, row).map(|bytes| (x, y, bytes))
                })
            })
            .collect();
        tasks
            .into_iter()
            .map(|task| task.join().ok().flatten())
            .collect()
    });
    // With a piece missing the picture would be kept for days with a hole in it.
    let all: Option<Vec<_>> = loaded.into_iter().collect();
    let mut layers = Vec::new();
    for (x, y, bytes) in all.ok_or(Unavailable)? {
        layers.extend(
            decode(&bytes)
                .unwrap_or_default()
                .into_iter()
                .map(|l| (x, y, l)),
        );
    }
    Ok(draw(view, &frame, &layers))
}

// ---------------------------------------------------------------- reading a tile (Mapbox Vector Tile 2.1, protobuf)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Point,
    Line,
    Area,
}

#[derive(Debug)]
struct Feature {
    shape: Shape,
    tags: Vec<(usize, usize)>,
    /// Parts in tile units: the points, the lines, or the rings of the areas.
    parts: Vec<Vec<(f64, f64)>>,
}

#[derive(Debug, Default)]
struct Layer {
    name: String,
    features: Vec<Feature>,
    keys: Vec<String>,
    values: Vec<Value>,
    extent: f64,
}

impl Layer {
    fn tag<'a>(&'a self, feature: &Feature, key: &str) -> Option<&'a Value> {
        feature
            .tags
            .iter()
            .find(|(k, _)| self.keys.get(*k).is_some_and(|name| name == key))
            .and_then(|(_, v)| self.values.get(*v))
    }

    fn text<'a>(&'a self, feature: &Feature, key: &str) -> &'a str {
        self.tag(feature, key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    fn number(&self, feature: &Feature, key: &str) -> Option<f64> {
        self.tag(feature, key).and_then(Value::as_f64)
    }
}

/// A protobuf message, field by field.
struct Reader<'a>(&'a [u8]);

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    /// The next field with its number; `None` at the end or when the bytes make no sense.
    fn next(&mut self) -> Option<(u64, Field<'a>)> {
        if self.0.is_empty() {
            return None;
        }
        let key = self.varint()?;
        let field = match key & 7 {
            0 => Field::Number(self.varint()?),
            1 => Field::Bytes(self.take(8)?),
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Field::Bytes(self.take(n)?)
            }
            5 => Field::Bytes(self.take(4)?),
            _ => return None,
        };
        Some((key >> 3, field))
    }
}

fn decode(bytes: &[u8]) -> Option<Vec<Layer>> {
    let mut out = Vec::new();
    let mut tile = Reader(bytes);
    while let Some((number, field)) = tile.next() {
        if let (3, Field::Bytes(layer)) = (number, field) {
            out.push(decode_layer(layer)?);
        }
    }
    Some(out)
}

fn decode_layer(bytes: &[u8]) -> Option<Layer> {
    let mut layer = Layer {
        extent: 4096.0,
        ..Layer::default()
    };
    let mut reader = Reader(bytes);
    while let Some((number, field)) = reader.next() {
        match (number, field) {
            (1, Field::Bytes(name)) => layer.name = String::from_utf8_lossy(name).into_owned(),
            (2, Field::Bytes(feature)) => layer.features.extend(decode_feature(feature)),
            (3, Field::Bytes(key)) => layer.keys.push(String::from_utf8_lossy(key).into_owned()),
            (4, Field::Bytes(value)) => layer.values.push(decode_value(value)),
            (5, Field::Number(extent)) => layer.extent = extent.max(1) as f64,
            _ => {}
        }
    }
    Some(layer)
}

fn decode_value(bytes: &[u8]) -> Value {
    match Reader(bytes).next() {
        Some((1, Field::Bytes(text))) => Value::from(String::from_utf8_lossy(text).into_owned()),
        Some((2, Field::Bytes(b))) => b.try_into().map_or(Value::Null, |b| {
            Value::from(f64::from(f32::from_le_bytes(b)))
        }),
        Some((3, Field::Bytes(b))) => b
            .try_into()
            .map_or(Value::Null, |b| Value::from(f64::from_le_bytes(b))),
        Some((4, Field::Number(n))) => Value::from(n as i64),
        Some((5, Field::Number(n))) => Value::from(n),
        Some((6, Field::Number(n))) => Value::from(unzig(n)),
        Some((7, Field::Number(n))) => Value::from(n != 0),
        _ => Value::Null,
    }
}

fn unzig(n: u64) -> i64 {
    (n >> 1) as i64 ^ -((n & 1) as i64)
}

fn decode_feature(bytes: &[u8]) -> Option<Feature> {
    let (mut shape, mut tags, mut geometry) = (None, Vec::new(), &[][..]);
    let mut reader = Reader(bytes);
    while let Some((number, field)) = reader.next() {
        match (number, field) {
            (2, Field::Bytes(packed)) => {
                let mut packed = Reader(packed);
                while let (Some(k), Some(v)) = (packed.varint(), packed.varint()) {
                    tags.push((k as usize, v as usize));
                }
            }
            (3, Field::Number(kind)) => {
                shape = match kind {
                    1 => Some(Shape::Point),
                    2 => Some(Shape::Line),
                    3 => Some(Shape::Area),
                    _ => None,
                }
            }
            (4, Field::Bytes(packed)) => geometry = packed,
            _ => {}
        }
    }
    let shape = shape?;
    let mut parts: Vec<Vec<(f64, f64)>> = Vec::new();
    let (mut x, mut y) = (0i64, 0i64);
    let mut commands = Reader(geometry);
    while let Some(command) = commands.varint() {
        let (id, count) = (command & 7, command >> 3);
        for _ in 0..count {
            if id == 7 {
                continue; // an area is closed when it is drawn
            }
            x = x.wrapping_add(unzig(commands.varint()?));
            y = y.wrapping_add(unzig(commands.varint()?));
            if id == 1 || parts.is_empty() {
                parts.push(Vec::new());
            }
            if let Some(part) = parts.last_mut() {
                part.push((x as f64, y as f64));
            }
        }
    }
    Some(Feature { shape, tags, parts })
}

// ---------------------------------------------------------------- from tiles to pixels

/// The world pixel of a point.
fn world(lat: f64, lon: f64, zoom: f64) -> (f64, f64) {
    let n = 256.0 * zoom.exp2();
    let s = (lat.to_radians()).sin();
    (
        (lon + 180.0) / 360.0 * n,
        (0.5 - ((1.0 + s) / (1.0 - s)).ln() / (4.0 * PI)) * n,
    )
}

struct Frame {
    /// The world pixel at the top left of the picture.
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    /// Pixels per tile.
    tile: f64,
    rows: i64,
}

type Line = Vec<(f64, f64)>;

impl Frame {
    fn new(view: &View) -> Self {
        let (x, y) = world(view.lat, view.lon, view.zoom);
        let (width, height) = (f64::from(view.width), f64::from(view.height));
        Self {
            left: x - width / 2.0,
            top: y - height / 2.0,
            width,
            height,
            tile: 256.0 * (view.zoom - f64::from(view.tile_zoom())).exp2(),
            rows: 1i64 << view.tile_zoom(),
        }
    }

    /// Every tile the picture touches; columns may lie beyond the date line.
    fn tiles(&self) -> Vec<(i64, i64)> {
        let at = |v: f64| (v / self.tile).floor() as i64;
        let (x0, x1) = (at(self.left), at(self.left + self.width));
        let (y0, y1) = (
            at(self.top).max(0),
            at(self.top + self.height).min(self.rows - 1),
        );
        (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
            .collect()
    }

    /// The parts of a feature in pixels; `None` when all of it lies outside the picture.
    /// Points closer than half a pixel to the last one are dropped.
    fn place(&self, tile: (i64, i64), extent: f64, feature: &Feature) -> Option<Vec<Line>> {
        let scale = self.tile / extent;
        let (dx, dy) = (
            tile.0 as f64 * self.tile - self.left,
            tile.1 as f64 * self.tile - self.top,
        );
        let mut out = Vec::with_capacity(feature.parts.len());
        for part in &feature.parts {
            let mut line: Line = Vec::with_capacity(part.len());
            let last = part.len().saturating_sub(1);
            let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
            for (i, &(x, y)) in part.iter().enumerate() {
                let p = (x * scale + dx, y * scale + dy);
                (x0, x1) = (x0.min(p.0), x1.max(p.0));
                (y0, y1) = (y0.min(p.1), y1.max(p.1));
                let near = line
                    .last()
                    .is_some_and(|q| (p.0 - q.0).abs() < 0.5 && (p.1 - q.1).abs() < 0.5);
                if !near || i == last {
                    line.push(p);
                }
            }
            const EDGE: f64 = 20.0;
            if x1 >= -EDGE && x0 <= self.width + EDGE && y1 >= -EDGE && y0 <= self.height + EDGE {
                out.push(line);
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

// ---------------------------------------------------------------- the look

struct Look {
    land: &'static str,
    built: &'static str,
    green: &'static str,
    wood: &'static str,
    sand: &'static str,
    plaza: &'static str,
    water: &'static str,
    water_name: &'static str,
    green_name: &'static str,
    building: &'static str,
    building_edge: &'static str,
    road: &'static str,
    road_edge: &'static str,
    main: &'static str,
    main_edge: &'static str,
    fast: &'static str,
    fast_edge: &'static str,
    path: &'static str,
    rail: &'static str,
    border: &'static str,
    name: &'static str,
    street: &'static str,
    poi: &'static str,
    transit: &'static str,
    halo: &'static str,
}

const LIGHT: Look = Look {
    land: "#f6f4ef",
    built: "#f1eee8",
    green: "#d3ebc4",
    wood: "#c3e2b4",
    sand: "#f5ebcb",
    plaza: "#fbfaf7",
    water: "#a5d6f3",
    water_name: "#3f86b4",
    green_name: "#4f8a3f",
    building: "#e7e2d9",
    building_edge: "#dbd5ca",
    road: "#ffffff",
    road_edge: "#ddd8cd",
    main: "#ffffff",
    main_edge: "#d2ccbf",
    fast: "#ffdf8e",
    fast_edge: "#eec25f",
    path: "#ffffff",
    rail: "#cbc6bc",
    border: "#b9b3c4",
    name: "#3d3f45",
    street: "#75787f",
    poi: "#7b6a58",
    transit: "#3f6fd1",
    halo: "#ffffff",
};

const DARK: Look = Look {
    land: "#1c1e23",
    built: "#1f2127",
    green: "#1f3328",
    wood: "#1c3026",
    sand: "#2d2a22",
    plaza: "#24272e",
    water: "#17344a",
    water_name: "#6fa9cf",
    green_name: "#78b183",
    building: "#282b32",
    building_edge: "#31353d",
    road: "#3a3e47",
    road_edge: "#16181c",
    main: "#474c57",
    main_edge: "#15171b",
    fast: "#6b5a35",
    fast_edge: "#15171b",
    path: "#31353d",
    rail: "#42464f",
    border: "#565a66",
    name: "#e3e5ea",
    street: "#a3a8b2",
    poi: "#c0a98e",
    transit: "#86a9f5",
    halo: "#16181c",
};

/// Roads from the lowest to the highest rank: class and width at tile zoom 14.
const ROADS: &[(&str, f64)] = &[
    ("service", 2.0),
    ("minor", 4.4),
    ("tertiary", 5.6),
    ("secondary", 6.6),
    ("primary", 7.6),
    ("trunk", 8.2),
    ("motorway", 8.6),
];

fn rank(class: &str) -> Option<usize> {
    let class = match class {
        "residential" | "unclassified" | "living_street" | "busway" => "minor",
        "track" => "service",
        other => other.strip_suffix("_construction").unwrap_or(other),
    };
    ROADS.iter().position(|(name, _)| *name == class)
}

// ---------------------------------------------------------------- drawing

/// Adds a line or a closed ring to a path, with relative steps of a tenth of a pixel.
fn trace(path: &mut String, line: &[(f64, f64)], close: bool) {
    let tenth = |v: f64| (v * 10.0).round() as i64;
    let number = |path: &mut String, v: i64, first: bool| {
        if !first && v >= 0 {
            path.push(' ');
        }
        if v % 10 == 0 {
            let _ = write!(path, "{}", v / 10);
        } else {
            let _ = write!(
                path,
                "{}{}.{}",
                if v < 0 { "-" } else { "" },
                v.abs() / 10,
                v.abs() % 10
            );
        }
    };
    let mut points = line.iter().map(|p| (tenth(p.0), tenth(p.1)));
    let Some(mut at) = points.next().filter(|_| line.len() > 1) else {
        return;
    };
    path.push('M');
    number(path, at.0, true);
    number(path, at.1, false);
    path.push('l');
    let mut first = true;
    for p in points {
        number(path, p.0 - at.0, first);
        number(path, p.1 - at.1, false);
        first = false;
        at = p;
    }
    if close {
        path.push('z');
    }
}

fn trace_all(path: &mut String, lines: &[Line], close: bool) {
    for line in lines {
        trace(path, line, close);
    }
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => c.into(),
        })
        .collect()
}

/// Boxes that are taken by a name.
struct Taken(Vec<[f64; 4]>);

impl Taken {
    fn free(&self, boxes: &[[f64; 4]]) -> bool {
        boxes.iter().all(|b| {
            self.0
                .iter()
                .all(|t| b[2] <= t[0] || b[0] >= t[2] || b[3] <= t[1] || b[1] >= t[3])
        })
    }
}

fn text_width(text: &str, size: f64) -> f64 {
    text.chars()
        .map(|c| match c {
            'i' | 'l' | 'I' | 'j' | 't' | 'f' | 'r' | ' ' | '.' | '-' => 0.34,
            'm' | 'w' | 'M' | 'W' => 0.86,
            c if c.is_uppercase() => 0.68,
            _ => 0.55,
        })
        .sum::<f64>()
        * size
}

struct Name {
    text: String,
    x: f64,
    y: f64,
    size: f64,
    /// Lower goes first.
    order: f64,
    style: &'static str,
    dot: bool,
}

/// The stretch of a line around its middle that is `long` pixels, left to right.
fn middle_of(line: &[(f64, f64)], long: f64) -> Option<Line> {
    let step = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1);
    let total: f64 = line.windows(2).map(|w| step(w[0], w[1])).sum();
    if total < long {
        return None;
    }
    let (from, to) = ((total - long) / 2.0, (total + long) / 2.0);
    let mut out: Line = Vec::new();
    let mut done = 0.0;
    for w in line.windows(2) {
        let d = step(w[0], w[1]);
        if d > 0.0 && done + d >= from && done <= to {
            let at = |t: f64| {
                (
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                )
            };
            if out.is_empty() {
                out.push(at(((from - done) / d).clamp(0.0, 1.0)));
            }
            out.push(at(((to - done) / d).clamp(0.0, 1.0)));
        }
        done += d;
    }
    let (a, b) = (*out.first()?, *out.last()?);
    // Nearly straight only: letters around a corner are hard to read.
    if step(a, b) < long * 0.96 {
        return None;
    }
    if b.0 < a.0 || ((b.0 - a.0).abs() < 0.5 && b.1 > a.1) {
        out.reverse();
    }
    Some(out)
}

/// The part of a line that lies inside the picture (its longest run of inner points).
fn inside(line: &[(f64, f64)], width: f64, height: f64) -> Vec<Line> {
    let mut out: Vec<Line> = vec![Vec::new()];
    for w in line.windows(2) {
        // Long steps are cut, so a street that only crosses the picture still counts.
        let n = ((w[1].0 - w[0].0).hypot(w[1].1 - w[0].1) / 12.0)
            .ceil()
            .clamp(1.0, 400.0);
        for i in 0..=(n as usize) {
            let t = i as f64 / n;
            let p = (
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            );
            let is_in = p.0 > 6.0 && p.0 < width - 6.0 && p.1 > 10.0 && p.1 < height - 10.0;
            let run = out.last_mut().expect("never empty");
            if is_in {
                if run.last() != Some(&p) {
                    run.push(p);
                }
            } else if !run.is_empty() {
                out.push(Vec::new());
            }
        }
    }
    out.retain(|run| run.len() > 1);
    out
}

fn draw(view: &View, frame: &Frame, layers: &[(i64, i64, Layer)]) -> String {
    let look = if view.dark { &DARK } else { &LIGHT };
    // The zoom the OpenMapTiles styles count in (512 px tiles).
    let zoom = view.zoom - 1.0;
    let grow = 1.55f64.powf(zoom - 14.0);
    let (width, height) = (frame.width, frame.height);

    // ---- collect every kind of shape into one path each
    let mut areas: HashMap<&str, String> = HashMap::new();
    let mut tunnels = vec![String::new(); ROADS.len()];
    let mut roads = vec![String::new(); ROADS.len()];
    let mut links = vec![String::new(); ROADS.len()];
    let (mut paths, mut rails, mut streams, mut borders) =
        (String::new(), String::new(), String::new(), String::new());
    let mut names: Vec<(Name, Shape)> = Vec::new();
    let mut streets: Vec<(usize, String, Line)> = Vec::new();
    let mut lakes: Vec<[f64; 4]> = Vec::new();
    for (x, y, layer) in layers {
        for feature in &layer.features {
            let Some(parts) = frame.place((*x, *y), layer.extent, feature) else {
                continue;
            };
            let class = layer.text(feature, "class");
            let is_area = feature.shape == Shape::Area;
            let mut area = |kind: &'static str| {
                trace_all(areas.entry(kind).or_default(), &parts, true);
            };
            match layer.name.as_str() {
                "landcover" if is_area => match class {
                    "wood" => area("wood"),
                    "grass" | "farmland" | "wetland" => area("green"),
                    "sand" => area("sand"),
                    _ => {}
                },
                "landuse" if is_area => match class {
                    "cemetery" | "pitch" | "playground" | "stadium" | "zoo" | "garden" => {
                        area("green");
                    }
                    "residential" | "commercial" | "industrial" | "retail" | "school"
                    | "university" | "hospital"
                        if zoom < 15.0 =>
                    {
                        area("built");
                    }
                    _ => {}
                },
                "park" if is_area && zoom >= 9.0 => area("green"),
                "water" if is_area => {
                    area("water");
                    for ring in &parts {
                        lakes.push(around(ring));
                    }
                }
                "building" if is_area && zoom >= 13.0 => area("building"),
                "aeroway" if is_area => area("plaza"),
                "waterway" if feature.shape == Shape::Line => {
                    trace_all(&mut streams, &parts, false);
                }
                "transportation" if is_area => area("plaza"),
                "transportation" => {
                    let tunnel = layer.text(feature, "brunnel") == "tunnel";
                    if let Some(rank) = rank(class) {
                        let ramp = layer.number(feature, "ramp").is_some_and(|r| r != 0.0);
                        let lines = if tunnel {
                            &mut tunnels[rank]
                        } else if ramp {
                            &mut links[rank]
                        } else {
                            &mut roads[rank]
                        };
                        trace_all(lines, &parts, false);
                    } else if class == "rail" && !tunnel && zoom >= 10.0 {
                        trace_all(&mut rails, &parts, false);
                    } else if matches!(class, "path" | "pedestrian") && !tunnel && zoom >= 14.0 {
                        trace_all(&mut paths, &parts, false);
                    }
                }
                "boundary" if zoom < 11.0 => {
                    let level = layer.number(feature, "admin_level").unwrap_or(9.0);
                    let at_sea = layer.number(feature, "maritime").is_some_and(|m| m != 0.0);
                    if level <= 4.0 && !at_sea {
                        trace_all(&mut borders, &parts, false);
                    }
                }
                "transportation_name" if zoom >= 12.5 => {
                    let name = name_of(layer, feature, view.english);
                    let rank =
                        rank(class).or_else(|| matches!(class, "path" | "pedestrian").then_some(0));
                    if let (Some(rank), false) = (rank, name.is_empty()) {
                        streets.extend(parts.into_iter().map(|line| (rank, name.clone(), line)));
                    }
                }
                "water_name" | "place" | "poi" | "park" => {
                    let point = match feature.shape {
                        Shape::Point => parts[0][0],
                        // A river's name stands at the middle of its line.
                        Shape::Line => parts[0][parts[0].len() / 2],
                        Shape::Area => continue,
                    };
                    let found = label(layer, feature, class, zoom, view.english, point);
                    names.extend(found.map(|name| (name, feature.shape)));
                }
                _ => {}
            }
        }
    }

    // ---- shapes, from the ground up
    let mut svg = String::with_capacity(256 * 1024);
    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}"><rect width="100%" height="100%" fill="{2}"/>"#,
        view.width, view.height, look.land
    );
    let mut fill = |svg: &mut String, kind: &str, color: &str, extra: &str| {
        if let Some(d) = areas.remove(kind) {
            let _ = write!(svg, r#"<path fill="{color}" {extra} d="{d}"/>"#);
        }
    };
    fill(&mut svg, "built", look.built, "");
    fill(&mut svg, "sand", look.sand, "");
    fill(&mut svg, "green", look.green, "");
    fill(&mut svg, "wood", look.wood, "");
    // Rings and their holes run in opposite directions (Mapbox Vector Tile 2.1), so the normal
    // fill keeps the holes open and the edges two tiles share stay filled.
    fill(&mut svg, "water", look.water, "");
    fill(&mut svg, "plaza", look.plaza, "");
    let lines = |svg: &mut String, d: &str, color: &str, wide: f64, extra: &str| {
        if !d.is_empty() {
            let _ = write!(
                svg,
                r#"<path fill="none" stroke="{color}" stroke-width="{wide:.2}" stroke-linejoin="round" {extra} d="{d}"/>"#
            );
        }
    };
    const ROUND: &str = r#"stroke-linecap="round""#;
    lines(
        &mut svg,
        &streams,
        look.water,
        (1.6 * grow).clamp(0.8, 6.0),
        ROUND,
    );
    lines(
        &mut svg,
        &paths,
        look.path,
        (1.3 * grow).clamp(0.8, 3.0),
        ROUND,
    );
    let edge = format!(r#"stroke="{}" stroke-width=".6""#, look.building_edge);
    fill(&mut svg, "building", look.building, &edge);
    let color = |rank: usize| match ROADS[rank].0 {
        "motorway" | "trunk" => (look.fast, look.fast_edge),
        "primary" | "secondary" => (look.main, look.main_edge),
        _ => (look.road, look.road_edge),
    };
    let wide = |rank: usize| (ROADS[rank].1 * grow).max(0.7);
    for (rank, d) in tunnels.iter().enumerate() {
        let (_, edge) = color(rank);
        let dashes = r#"stroke-dasharray="4 4" opacity=".55""#;
        lines(&mut svg, d, edge, (wide(rank) * 0.5).max(0.7), dashes);
    }
    lines(
        &mut svg,
        &rails,
        look.rail,
        (1.4 * grow).clamp(0.8, 2.4),
        "",
    );
    if zoom >= 14.0 {
        lines(
            &mut svg,
            &rails,
            look.rail,
            5.0,
            r#"stroke-dasharray=".8 7""#,
        );
    }
    // All edges first, then all fills: crossings stay open.
    for (d, rank) in links.iter().zip(0..).chain(roads.iter().zip(0..)) {
        if wide(rank) > 1.6 {
            lines(&mut svg, d, color(rank).1, wide(rank) + 1.5, ROUND);
        }
    }
    for rank in 0..ROADS.len() {
        lines(
            &mut svg,
            &links[rank],
            color(rank).0,
            wide(rank) * 0.8,
            ROUND,
        );
        lines(&mut svg, &roads[rank], color(rank).0, wide(rank), ROUND);
    }
    lines(
        &mut svg,
        &borders,
        look.border,
        1.2,
        r#"stroke-dasharray="5 3""#,
    );

    // ---- names
    let _ = write!(
        svg,
        r#"<style>text{{font-family:-apple-system,"SF Pro Text",Inter,system-ui,"Segoe UI",Roboto,sans-serif;text-anchor:middle;paint-order:stroke;stroke:{};stroke-width:3px;stroke-linejoin:round}}.n{{fill:{};font-weight:600}}.q{{fill:{};font-weight:600;letter-spacing:.06em}}.s{{fill:{};font-weight:500}}.w{{fill:{};font-style:italic;font-weight:500;stroke-width:0}}.g{{fill:{};font-weight:600}}.p{{fill:{};font-weight:500}}.t{{fill:{};font-weight:600}}</style>"#,
        look.halo,
        look.name,
        look.street,
        look.street,
        look.water_name,
        look.green_name,
        look.poi,
        look.transit
    );
    let mut taken = Taken(
        view.covered
            .iter()
            .map(|b| [b[0] - 3.0, b[1] - 3.0, b[0] + b[2] + 3.0, b[1] + b[3] + 3.0])
            .collect(),
    );
    // A fountain is a water with a name, too: only one large enough to see gets it.
    let mut names: Vec<Name> = names
        .into_iter()
        .filter(|(name, shape)| {
            name.style != "w"
                || *shape == Shape::Line
                || lakes.iter().any(|l| {
                    l[2] - l[0] > 70.0
                        && (l[0]..=l[2]).contains(&name.x)
                        && (l[1]..=l[3]).contains(&name.y)
                })
        })
        .map(|(name, _)| name)
        .collect();
    names.sort_by(|a, b| a.order.total_cmp(&b.order));
    let mut shown: Vec<(String, f64, f64)> = Vec::new();
    let mut poi = 0;
    let most_poi = (width * height / 38_000.0) as usize;
    // Towns and quarters before the streets, the points of interest after them.
    let (early, late): (Vec<_>, Vec<_>) = names.into_iter().partition(|n| !n.dot);
    let mut put = |svg: &mut String, taken: &mut Taken, name: &Name| {
        let half = text_width(&name.text, name.size) / 2.0 + 3.0;
        let y = if name.dot {
            name.y + name.size + 5.0
        } else {
            name.y
        };
        let space = [
            name.x - half,
            if name.dot {
                name.y - 5.0
            } else {
                y - name.size - 2.0
            },
            name.x + half,
            y + name.size * 0.4,
        ];
        let whole =
            space[0] > 2.0 && space[2] < width - 2.0 && space[1] > 2.0 && space[3] < height - 2.0;
        // "Odeonsplatz" beside "U-Bahnhof Odeonsplatz" says the same once more.
        let twice = shown.iter().any(|(text, x, y)| {
            let far = (x - name.x).hypot(y - name.y);
            (*text == name.text && far < 320.0)
                || (far < 130.0
                    && (text.ends_with(&name.text) || name.text.ends_with(text.as_str())))
        });
        if !whole || twice || !taken.free(&[space]) {
            return false;
        }
        taken.0.push(space);
        shown.push((name.text.clone(), name.x, name.y));
        if name.dot {
            let _ = write!(
                svg,
                r#"<circle cx="{:.1}" cy="{:.1}" r="3" fill="{}" stroke="{}" stroke-width="1.5"/>"#,
                name.x,
                name.y,
                if name.style == "t" {
                    look.transit
                } else {
                    look.poi
                },
                look.halo
            );
        }
        let _ = write!(
            svg,
            r#"<text class="{}" x="{:.1}" y="{y:.1}" font-size="{}">{}</text>"#,
            name.style,
            name.x,
            name.size,
            escape(&name.text)
        );
        true
    };
    for name in &early {
        put(&mut svg, &mut taken, name);
    }
    streets.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| long(&b.2).total_cmp(&long(&a.2)))
    });
    let mut named: Vec<(String, f64, f64)> = Vec::new();
    for (rank, text, line) in &streets {
        let size = if *rank >= 4 { 11.5 } else { 10.5 };
        let length = text_width(text, size) + 10.0;
        for run in inside(line, width, height) {
            let Some(part) = middle_of(&run, length) else {
                continue;
            };
            let mid = halfway(&part);
            let twice = named
                .iter()
                .any(|(t, x, y)| t == text && (x - mid.0).hypot(y - mid.1) < 260.0);
            if twice {
                continue;
            }
            // Small boxes along the letters, so a slanted name does not block a whole square.
            let boxes: Vec<[f64; 4]> = part
                .windows(2)
                .flat_map(|w| {
                    let n = ((w[1].0 - w[0].0).hypot(w[1].1 - w[0].1) / 7.0)
                        .ceil()
                        .max(1.0);
                    (0..=(n as usize)).map(move |i| {
                        let t = i as f64 / n;
                        let (x, y) = (
                            w[0].0 + (w[1].0 - w[0].0) * t,
                            w[0].1 + (w[1].1 - w[0].1) * t,
                        );
                        [x - 6.0, y - 6.5, x + 6.0, y + 6.5]
                    })
                })
                .collect();
            if !taken.free(&boxes) {
                continue;
            }
            taken.0.extend(boxes);
            // One smooth bow from end to end: on the street's own corners the letters would jostle.
            let (a, b) = (part[0], part[part.len() - 1]);
            let bow = (
                2.0 * mid.0 - (a.0 + b.0) / 2.0,
                2.0 * mid.1 - (a.1 + b.1) / 2.0,
            );
            let d = format!(
                "M{:.1} {:.1}Q{:.1} {:.1} {:.1} {:.1}",
                a.0, a.1, bow.0, bow.1, b.0, b.1
            );
            let id = named.len();
            let _ = write!(
                svg,
                r##"<path id="s{id}" fill="none" d="{d}"/><text class="s" font-size="{size}" dy="3.8"><textPath href="#s{id}" startOffset="50%">{}</textPath></text>"##,
                escape(text)
            );
            named.push((text.clone(), mid.0, mid.1));
        }
    }
    for name in &late {
        if poi < most_poi && put(&mut svg, &mut taken, name) {
            poi += 1;
        }
    }
    svg.push_str("</svg>");
    svg
}

/// The box around a line.
fn around(line: &[(f64, f64)]) -> [f64; 4] {
    line.iter().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[x0, y0, x1, y1], p| [x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1)],
    )
}

/// The point halfway along a line.
fn halfway(line: &[(f64, f64)]) -> (f64, f64) {
    let mut left = long(line) / 2.0;
    for w in line.windows(2) {
        let d = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        if d >= left && d > 0.0 {
            let t = left / d;
            return (
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            );
        }
        left -= d;
    }
    line.last().copied().unwrap_or_default()
}

fn long(line: &[(f64, f64)]) -> f64 {
    line.windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum()
}

/// The name in the app's language, else in Latin letters, else as written there.
fn name_of(layer: &Layer, feature: &Feature, english: bool) -> String {
    let own = if english { "name:en" } else { "name:de" };
    let text = [own, "name:latin", "name"]
        .iter()
        .map(|key| layer.text(feature, key).trim())
        .find(|text| !text.is_empty())
        .unwrap_or_default();
    // "Stadtpark (D-1-62-000-469)": a register number is no name.
    let text = match text.split_once(" (") {
        Some((name, rest)) if rest.chars().any(|c| c.is_ascii_digit()) => name,
        _ => text,
    };
    text.chars().take(60).collect()
}

/// The name of a place, a water or a point of interest, when this zoom shows it.
fn label(
    layer: &Layer,
    feature: &Feature,
    class: &str,
    zoom: f64,
    english: bool,
    (x, y): (f64, f64),
) -> Option<Name> {
    let text = name_of(layer, feature, english);
    if text.is_empty() {
        return None;
    }
    let order = layer.number(feature, "rank").unwrap_or(50.0);
    let name = |text: String, size: f64, base: f64, style: &'static str, dot: bool| {
        Some(Name {
            text,
            x,
            y,
            size,
            order: base + order,
            style,
            dot,
        })
    };
    match layer.name.as_str() {
        "place" => match class {
            "continent" => None,
            "country" => (zoom < 7.0).then(|| name(text, 13.0, 0.0, "n", false))?,
            "state" | "province" => (4.5..8.0)
                .contains(&zoom)
                .then(|| name(text.to_uppercase(), 10.5, 100.0, "q", false))?,
            "city" => (zoom < 13.5).then(|| name(text, 15.0, 50.0, "n", false))?,
            "town" => (zoom < 14.5).then(|| name(text, 13.0, 150.0, "n", false))?,
            "village" => (zoom > 9.0).then(|| name(text, 12.0, 200.0, "n", false))?,
            "suburb" | "borough" | "quarter" | "neighbourhood" | "hamlet" => {
                (zoom > 11.5).then(|| name(text.to_uppercase(), 10.0, 300.0, "q", false))?
            }
            _ => None,
        },
        "water_name" => name(text, 11.5, 400.0, "w", false),
        "park" => (zoom > 11.0).then(|| name(text, 11.0, 420.0, "g", false))?,
        "poi" if zoom >= 14.0 => {
            let kind = layer.text(feature, "subclass");
            let station = class == "railway" && matches!(kind, "station" | "subway" | "halt");
            if station {
                return name(text, 10.5, 0.0, "t", true);
            }
            if matches!(class, "park" | "garden") {
                return name(text, 11.0, 420.0, "g", false);
            }
            // What people know a city by first; "attraction" also holds the smallest curiosity.
            let base = match class {
                "town_hall" | "castle" | "stadium" | "zoo" => 500.0,
                "museum" | "theatre" | "art_gallery" => 520.0,
                "place_of_worship" => 540.0,
                "attraction" | "monument" if order <= 20.0 => 640.0,
                _ => return None,
            };
            (order <= 60.0).then(|| name(text, 10.5, base, "p", true))?
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(width: u32, height: u32) -> View {
        View {
            lat: 48.1372,
            lon: 11.5756,
            zoom: 15.0,
            width,
            height,
            dark: false,
            english: false,
            covered: Vec::new(),
        }
    }

    /// `field` with `data` as its bytes; every number here is below 128.
    fn bytes(field: u8, data: &[u8]) -> Vec<u8> {
        let mut out = vec![field << 3 | 2, data.len() as u8];
        out.extend(data);
        out
    }

    /// A layer with one line from (0, 2) to (4, 2) of 4: `class=primary`, `name=Tal`.
    fn street() -> Vec<u8> {
        let feature = [
            bytes(2, &[0, 0, 1, 1]),
            vec![3 << 3, 2],
            bytes(4, &[9, 0, 4, 10, 8, 0]),
        ]
        .concat();
        let layer = [
            bytes(1, b"transportation_name"),
            bytes(2, &feature),
            bytes(3, b"class"),
            bytes(3, b"name"),
            bytes(4, &bytes(1, b"primary")),
            bytes(4, &bytes(1, b"Tal")),
            vec![5 << 3, 4],
        ]
        .concat();
        bytes(3, &layer)
    }

    #[test]
    fn a_vector_tile_is_read() {
        let layers = decode(&street()).expect("a tile");
        assert_eq!(layers.len(), 1);
        let layer = &layers[0];
        assert_eq!(
            (layer.name.as_str(), layer.extent),
            ("transportation_name", 4.0)
        );
        let line = &layer.features[0];
        assert_eq!(line.shape, Shape::Line);
        assert_eq!(line.parts, [vec![(0.0, 2.0), (4.0, 2.0)]]);
        assert_eq!(layer.text(line, "class"), "primary");
        assert_eq!(layer.text(line, "name"), "Tal");
        assert!(decode(&[]).is_some_and(|l| l.is_empty()));
        // Cut off or nonsense: no panic, whatever comes.
        for n in 0..street().len() {
            let _ = decode(&street()[..n]);
        }
        for seed in 0..=255u8 {
            let junk: Vec<u8> = (0..200u8)
                .map(|i| i.wrapping_mul(seed).wrapping_add(seed))
                .collect();
            let _ = decode(&junk);
        }
    }

    #[test]
    fn names_stand_clear_of_pins_and_of_each_other() {
        // Higher than a tile: a middle line of one is always in the picture.
        let mut at = view(600, 600);
        let frame = Frame::new(&at);
        let layers = || -> Vec<_> {
            frame
                .tiles()
                .into_iter()
                .flat_map(|(x, y)| {
                    decode(&street())
                        .unwrap()
                        .into_iter()
                        .map(move |l| (x, y, l))
                })
                .collect()
        };
        let free = draw(&at, &frame, &layers());
        assert!(free.starts_with("<svg ") && free.ends_with("</svg>"));
        assert!(free.contains(">Tal</textPath>"), "{free}");
        // Everything is covered by cards: the map keeps quiet.
        at.covered = boxes("0,0,600,600;x;1,2,3");
        assert_eq!(at.covered, [[0.0, 0.0, 600.0, 600.0]]);
        assert!(!draw(&at, &frame, &layers()).contains("Tal"));
    }

    #[test]
    fn a_name_cannot_break_out_of_the_picture() {
        assert_eq!(
            escape("<a href=\"x\">&\n"),
            "&lt;a href=&quot;x&quot;&gt;&amp;"
        );
    }

    #[test]
    fn a_view_stays_inside_the_limits_and_needs_few_tiles() {
        assert!(view(560, 360).is_valid());
        assert!(!view(5000, 360).is_valid());
        for (lat, lon, zoom) in [
            (91.0, 0.0, 5.0),
            (0.0, 181.0, 5.0),
            (0.0, 0.0, 20.0),
            (f64::NAN, 0.0, 5.0),
        ] {
            let at = View {
                lat,
                lon,
                zoom,
                ..view(560, 360)
            };
            assert!(!at.is_valid(), "{lat} {lon} {zoom}");
        }
        // The largest picture at every zoom, also over the date line and at the poles.
        for tenth in 10..=190 {
            for (lat, lon) in [(48.0, 11.0), (85.0, 180.0), (-85.0, -180.0)] {
                let at = View {
                    lat,
                    lon,
                    zoom: f64::from(tenth) / 10.0,
                    ..view(2400, 2400)
                };
                let tiles = Frame::new(&at).tiles().len();
                assert!(tiles <= 49, "{lat} {lon} {}: {tiles}", at.zoom);
            }
        }
    }

    #[test]
    fn a_name_runs_left_to_right_on_the_straight_middle_of_its_street() {
        let part = middle_of(&[(200.0, 50.0), (100.0, 50.0), (0.0, 50.0)], 60.0).expect("room");
        assert_eq!(
            (part[0], part[part.len() - 1]),
            ((70.0, 50.0), (130.0, 50.0))
        );
        assert_eq!(middle_of(&[(0.0, 0.0), (40.0, 0.0)], 60.0), None);
        // Around a corner the letters would jostle.
        assert_eq!(
            middle_of(&[(0.0, 50.0), (50.0, 50.0), (50.0, 0.0)], 80.0),
            None
        );
    }

    /// Live: writes maps to `$MAP_OUT` (`cargo test -p orbitbot-server live_maps -- --ignored`).
    #[test]
    #[ignore = "needs the internet"]
    fn live_maps_are_drawn() {
        let out = std::env::var("MAP_OUT").expect("MAP_OUT names a folder");
        let data = Path::new(&out).join("data");
        for (name, lat, lon, zoom) in [
            ("muenchen", 48.1382, 11.5795, 15.3),
            ("muenchen-nah", 48.1372, 11.5756, 17.0),
            ("muenchen-weit", 48.1382, 11.5795, 12.5),
            ("hamburg", 53.5459, 9.9680, 14.5),
            ("europa", 47.0, 9.0, 5.5),
            ("lissabon", 38.7118, -9.1303, 15.5),
        ] {
            for dark in [false, true] {
                let view = View {
                    lat,
                    lon,
                    zoom,
                    width: 620,
                    height: 400,
                    dark,
                    english: false,
                    covered: Vec::new(),
                };
                let start = std::time::Instant::now();
                let svg = picture(&data, &view).expect("a map");
                println!(
                    "{name} {dark}: {} KB in {:?}",
                    svg.len() / 1024,
                    start.elapsed()
                );
                let theme = if dark { "dark" } else { "light" };
                std::fs::write(Path::new(&out).join(format!("{name}-{theme}.svg")), svg).unwrap();
            }
        }
    }
}
