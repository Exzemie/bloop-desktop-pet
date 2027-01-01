//! The pictures made by rust/bake. They stay on disk; only the one being shown is unpacked.
use crate::canvas::{Colors, Rgb};
use serde_json::Value;
use std::{collections::HashMap, fs::File, io::{Error, ErrorKind, Read, Result, Seek, SeekFrom}, path::Path};

pub struct Picture { offset: u64, len: usize, pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
struct Pose { looped: bool, frames: Vec<usize> }

pub struct Frames {
    file: File,
    data: u64,
    pub key: Value,
    pub extras: Value,
    /// What a state says when it starts: text, and after how many ms.
    pub quips: HashMap<String, (String, u64)>,
    pub lines: Vec<String>,
    /// Tables from renderer.js: fed, levels, agents.
    pub words: Value,
    /// This look's little voice, as a WAV file at full volume.
    pub chirp: Vec<u8>,
    pub colors: Colors,
    pub w: i32,
    pub h: i32,
    /// The pet itself inside the picture: x, y, width, height. The rest is room for props and jumps.
    pub pet: [i32; 4],
    tick: u64,
    states: HashMap<String, Vec<Pose>>,
    pictures: Vec<Picture>,
}

fn bad(what: &str) -> Error { Error::new(ErrorKind::InvalidData, what) }

impl Frames {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut len = [0u8; 4];
        file.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as u64;
        if len + 4 > size { return Err(bad("header")); }
        let mut head = vec![0u8; len as usize];
        file.read_exact(&mut head)?;
        let mut head: Value = serde_json::from_slice(&head)?;
        let int = |v: &Value| v.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| bad("number"));
        let (w, h) = (int(&head["w"])?, int(&head["h"])?);
        let mut pictures = vec![];
        for p in head["pictures"].as_array().ok_or_else(|| bad("pictures"))? {
            let pic = Picture {
                offset: p[0].as_u64().ok_or_else(|| bad("offset"))?, len: p[1].as_u64().ok_or_else(|| bad("length"))? as usize,
                x: int(&p[2])?, y: int(&p[3])?, w: int(&p[4])?, h: int(&p[5])?,
            };
            let fits = pic.x >= 0 && pic.y >= 0 && pic.w >= 0 && pic.h >= 0 && pic.x + pic.w <= w && pic.y + pic.h <= h;
            if !fits || 4 + len + pic.offset + pic.len as u64 > size { return Err(bad("picture")); }
            pictures.push(pic);
        }
        let mut states = HashMap::new();
        for (name, variants) in head["states"].as_object().ok_or_else(|| bad("states"))? {
            let mut poses = vec![];
            for v in variants.as_array().into_iter().flatten() {
                let frames: Vec<usize> = v["frames"].as_array().into_iter().flatten().filter_map(|f| f.as_u64()).map(|f| f as usize).collect();
                if frames.is_empty() || frames.iter().any(|f| *f >= pictures.len()) { return Err(bad("frames")); }
                poses.push(Pose { looped: v["loop"] == true, frames });
            }
            if poses.is_empty() { return Err(bad("pose")); }
            states.insert(name.clone(), poses);
        }
        if !states.contains_key("idle") { return Err(bad("no idle pose")); }
        let b = &head["box"];
        let pet = [int(&b[0])?, int(&b[1])?, int(&b[2])?, int(&b[3])?];
        let tick = head["tick"].as_u64().filter(|t| *t > 0).ok_or_else(|| bad("tick"))?;
        let rgb = |n: &str| -> Rgb { [0, 1, 2].map(|i| head["colors"][n][i].as_u64().unwrap_or(if n == "bg" { 0 } else { 255 }) as u8) };
        let colors = Colors { bg: rgb("bg"), fg: rgb("fg"), dim: rgb("dim"), line: rgb("line"), accent: rgb("accent") };
        let quips = head["words"]["quips"].as_object().into_iter().flatten()
            .filter_map(|(k, q)| Some((k.clone(), (q[0].as_str()?.to_string(), q[1].as_u64()?)))).collect();
        let lines = head["words"]["lines"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(String::from)).collect();
        let chirp = crate::hands::unb64(head["words"]["chirp"].as_str().unwrap_or(""));
        head["words"]["chirp"] = Value::Null;
        Ok(Frames { quips, lines, words: head["words"].take(), chirp, colors, file, data: 4 + len, key: head["key"].take(), extras: head["extras"].take(), w, h, pet, tick, states, pictures })
    }

    /// Which picture to show `ms` into a state. `variant` is where the eyes look, or how far a dragged pet is stretched.
    pub fn at(&self, state: &str, variant: usize, ms: u64) -> usize {
        let poses = self.states.get(state).unwrap_or_else(|| &self.states["idle"]);
        let pose = poses.get(variant).unwrap_or(&poses[0]);
        let i = (ms / self.tick) as usize;
        pose.frames[if pose.looped { i % pose.frames.len() } else { i.min(pose.frames.len() - 1) }]
    }

    /// The picture and its pixels (premultiplied BGRA).
    pub fn load(&mut self, id: usize) -> Result<(&Picture, Vec<u8>)> {
        let p = &self.pictures[id];
        let mut packed = vec![0u8; p.len];
        self.file.seek(SeekFrom::Start(self.data + p.offset))?;
        self.file.read_exact(&mut packed)?;
        let size = (p.w * p.h * 4) as usize;
        let px = miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, size).map_err(|_| bad("pixels"))?;
        if px.len() != size { return Err(bad("pixel count")); }
        Ok((p, px))
    }
}

/// Puts a picture into the window's pixels, mirrored around the pet when it faces left. `hit` is a barely-there pixel that
/// fills the pet's box, so clicks land on it and not on what is behind the gaps between its dots.
pub fn compose(out: &mut [u32], w: i32, pet: [i32; 4], p: &Picture, px: &[u8], left: bool, hit: u32) {
    out.fill(0);
    let axis = 2 * pet[0] + pet[2] - 1;
    for y in 0..p.h {
        let row = ((p.y + y) * w) as usize;
        for x in 0..p.w {
            let at = if left { axis - (p.x + x) } else { p.x + x };
            if at < 0 || at >= w { continue; }
            let i = ((y * p.w + x) * 4) as usize;
            out[row + at as usize] = u32::from_le_bytes([px[i], px[i + 1], px[i + 2], px[i + 3]]);
        }
    }
    for y in pet[1]..pet[1] + pet[3] {
        for v in &mut out[(y * w + pet[0]) as usize..(y * w + pet[0] + pet[2]) as usize] {
            if *v >> 24 < hit { *v = (*v & 0xff_ffff) | hit << 24; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(name: &str, pictures: Value) -> std::path::PathBuf {
        let px: Vec<u8> = vec![1, 2, 3, 255, 4, 5, 6, 255];
        let z = miniz_oxide::deflate::compress_to_vec(&px, 6);
        let pics = if pictures.is_null() { json!([[0, z.len(), 1, 0, 2, 1]]) } else { pictures };
        let head = json!({"key": {"v": 1}, "w": 6, "h": 2, "tick": 50, "extras": [], "box": [1, 0, 4, 2], "pictures": pics,
            "states": {"idle": [{"loop": true, "frames": [0, 0]}], "bow": [{"loop": false, "frames": [0]}]}}).to_string();
        let mut f = (head.len() as u32).to_le_bytes().to_vec();
        f.extend(head.as_bytes());
        f.extend(z);
        let path = std::env::temp_dir().join(format!("bloop-frames-{name}-{}.bin", std::process::id()));
        std::fs::write(&path, f).unwrap();
        path
    }

    #[test]
    fn plays_and_mirrors() {
        let path = sample("ok", Value::Null);
        let mut f = Frames::open(&path).unwrap();
        assert_eq!(f.at("bow", 5, 9_999_999), 0); // a one-shot pose holds its last picture; unknown variants fall back
        assert_eq!(f.at("no such state", 0, 0), 0);
        let pet = f.pet;
        let (p, px) = f.load(0).unwrap();
        let mut out = vec![0u32; 12];
        compose(&mut out, 6, pet, p, &px, false, 1);
        assert_eq!(out[..6], [0, 0xff030201, 0xff060504, 1 << 24, 1 << 24, 0]);
        compose(&mut out, 6, pet, p, &px, true, 1);
        assert_eq!(out[..6], [0, 1 << 24, 1 << 24, 0xff060504, 0xff030201, 0]);
        drop(f);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn refuses_a_damaged_file() {
        for (name, pics) in [("outside", json!([[0, 5, 5, 0, 2, 1]])), ("past-end", json!([[0, 99999, 1, 0, 2, 1]])), ("none", json!([]))] {
            let path = sample(name, pics);
            assert!(Frames::open(&path).is_err(), "{name}");
            std::fs::remove_file(path).unwrap();
        }
    }
}
