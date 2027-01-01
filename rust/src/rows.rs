//! Turns what headless.js says is on the page (messages, settings) into things to draw and things to click. Sizes are from style.css.
use crate::{canvas::Rgb, ink::{Ink, Rect, Run, Style, Text, C, PLAIN}};
use serde_json::Value;

pub enum Item {
    Speech { r: Rect, user: bool },
    Plate { r: Rect, round: f32, fill: Option<C>, line: Option<C>, dashed: bool },
    /// `pick`: can be selected and copied.
    Text { x: f32, y: f32, t: Text, c: C, pick: bool },
    Dot { x: f32, y: f32, r: f32, c: C },
    Swatch { r: Rect, c: Rgb },
    Line { a: (f32, f32), b: (f32, f32), c: C, wide: f32 },
    /// The dot that blinks while an answer is on its way.
    Waiting { x: f32, y: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Click,
    Pick(Vec<(String, String)>, String),
    /// A text field: what it is (text, password, number, area), its value, and the list of suggestions it has.
    Field { kind: String, value: String, list: String },
    Range { min: f64, max: f64, step: f64 },
    Color(String),
}
pub struct Hit { pub r: Rect, pub id: u64, pub act: Act }

#[derive(Default)]
pub struct Drawn { pub items: Vec<Item>, pub hits: Vec<Hit>, pub h: f32 }

fn kids(n: &Value) -> &[Value] { n["k"].as_array().map_or(&[], |k| k) }
fn has(n: &Value, class: &str) -> bool { n["c"].as_str().is_some_and(|c| c.split(' ').any(|x| x == class)) }
fn tag(n: &Value) -> &str { n["t"].as_str().unwrap_or("") }
fn string(v: &Value) -> String { match v { Value::String(s) => s.clone(), Value::Null => String::new(), v => v.to_string() } }
pub fn text_of(n: &Value) -> String { n.as_str().map_or_else(|| kids(n).iter().map(text_of).collect(), String::from) }
fn rgb(s: &str) -> Rgb { let n = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0); [(n >> 16) as u8, (n >> 8) as u8, n as u8] }

const SMALL: Style = Style { size: 10.0, spacing: 1.2, ..PLAIN };
const NOTE: Style = Style { size: 10.5, ..PLAIN };
const LABEL: Style = Style { size: 12.0, tall: 1.35, ..PLAIN };
const CONTROL: Style = Style { size: 11.0, tall: 1.3, one_line: true, ..PLAIN };
const BUTTON: Style = Style { size: 10.0, tall: 1.3, spacing: 1.2, one_line: true, ..PLAIN };

struct Page<'a> { ink: &'a Ink, out: Drawn }

impl Page<'_> {
    fn text(&mut self, runs: &[(&str, Run)], s: Style, w: f32, x: f32, y: f32, c: C, pick: bool) -> (f32, f32) {
        let Ok(t) = self.ink.text(runs, s, w) else { return (0.0, 0.0) };
        let size = (t.w, t.h);
        self.out.items.push(Item::Text { x, y, t, c, pick });
        size
    }
    fn plate(&mut self, r: Rect, round: f32, fill: Option<C>, line: Option<C>) { self.out.items.push(Item::Plate { r, round, fill, line, dashed: false }); }
    fn hit(&mut self, r: Rect, n: &Value, act: Act) { self.out.hits.push(Hit { r, id: n["i"].as_u64().unwrap_or(0), act }); }

    /// A rounded button. Answers with its size; `x` is its left edge, or its right one with `from_right`.
    fn button(&mut self, n: &Value, x: f32, y: f32, from_right: bool) -> (f32, f32) {
        let label = text_of(n).to_uppercase();
        let Ok(t) = self.ink.text(&[(&label, Run::Plain)], BUTTON, 1000.0) else { return (0.0, 0.0) };
        let (w, h) = (t.w + 24.0, t.h + 13.0);
        let x = if from_right { x - w } else { x };
        let on = has(n, "on");
        self.plate(Rect::new(x, y, w, h), 99.0, on.then_some(C::Fg), Some(if on { C::Fg } else { C::Line }));
        self.out.items.push(Item::Text { x: x + 12.0, y: y + 6.5, t, c: if on { C::Bg } else { C::Fg }, pick: false });
        if n["disabled"] != true { self.hit(Rect::new(x, y, w, h), n, Act::Click); }
        (w, h)
    }

    /// Paragraphs and code blocks, the text of a message. Answers with the widest part and the height.
    fn blocks(&mut self, n: &Value, x: f32, y: f32, max: f32, wide: Option<f32>, s: Style, c: C) -> (f32, f32) {
        let (mut w, mut h) = (0f32, 0f32);
        let all = kids(n);
        let own = [Value::Array(all.to_vec())]; // text straight in the message: one paragraph
        let parts: Vec<&Value> = if all.iter().any(|k| has(k, "md-p") || has(k, "md-pre")) { all.iter().collect() } else { own.iter().collect() };
        for (i, b) in parts.into_iter().enumerate() {
            if i > 0 { h += 8.0; }
            if has(b, "md-pre") {
                let (head, code) = (&kids(b)[0], text_of(&kids(b)[1]));
                let top = y + h;
                let slot = self.out.items.len();
                let tiny = Style { size: 9.0, tall: 1.3, spacing: 1.26, one_line: true, ..PLAIN };
                let (lw, _) = self.text(&[(&text_of(&kids(head)[0]).to_uppercase(), Run::Plain)], tiny, max, x + 11.0, top + 7.5, C::Dim, false);
                let (tw, th) = self.text(&[(&code, Run::Plain)], Style { size: 12.0, tall: 1.45, ..PLAIN }, max - 22.0, x + 11.0, top + 36.0, C::Fg, true);
                let copy = &kids(head)[1];
                let label = text_of(copy).to_uppercase();
                let cw = self.ink.text(&[(&label, Run::Plain)], tiny, max).map_or(0.0, |t| t.w);
                let bw = wide.unwrap_or((tw + 22.0).max(lw + cw + 50.0).max(150.0)).min(max);
                self.text(&[(&label, Run::Plain)], tiny, max, x + bw - cw - 12.0, top + 7.5, C::Dim, false);
                self.hit(Rect::new(x + bw - cw - 18.0, top + 1.0, cw + 16.0, 25.0), copy, Act::Click);
                let bh = th + 46.0;
                self.out.items.insert(slot, Item::Plate { r: Rect::new(x, top, bw, bh), round: 9.0, fill: Some(C::Grid), line: Some(C::Line), dashed: false });
                self.out.items.push(Item::Line { a: (x, top + 27.0), b: (x + bw, top + 27.0), c: C::Line, wide: 1.0 });
                w = w.max(bw);
                h += bh;
            } else {
                let runs: Vec<(String, Run)> = b.as_array().map_or(kids(b), |k| k).iter().map(|k| (text_of(k), match tag(k) { "b" => Run::Bold, "code" => Run::Code, _ => Run::Plain })).collect();
                let runs: Vec<(&str, Run)> = runs.iter().map(|r| (r.0.as_str(), r.1)).collect();
                let (tw, th) = self.text(&runs, s, max, x, y + h, c, true);
                w = w.max(tw);
                h += th;
            }
        }
        (w, h)
    }

    fn message(&mut self, n: &Value, width: f32) {
        if has(n, "pet") || has(n, "user") {
            let user = has(n, "user");
            let max = (width * 0.9).floor() - 26.0;
            // once to see how wide it gets, then again where it goes
            let w = Page { ink: self.ink, out: Drawn::default() }.blocks(n, 0.0, 0.0, max, None, PLAIN, C::Fg).0;
            let empty = has(n, "typing") && text_of(n).is_empty();
            let w = if empty { 10.0 } else { w };
            let x = if user { width - w - 26.0 } else { 0.0 };
            self.out.items.push(Item::Speech { r: Rect::new(0.0, 0.0, 0.0, 0.0), user });
            let h = self.blocks(n, x + 13.0, 10.0, max, Some(w), PLAIN, if user { C::Bg } else { C::Fg }).1;
            self.out.h = h + 20.0;
            self.out.items[0] = Item::Speech { r: Rect::new(x, 0.0, w + 26.0, self.out.h), user };
            if empty { self.out.items.push(Item::Waiting { x: x + 17.0, y: 10.0 + h / 2.0 }); }
        } else if has(n, "ask") {
            let mut y = 9.0;
            for k in kids(n) {
                if has(k, "ask-row") {
                    let buttons = |p: &mut Page, mut x: f32| { for b in kids(k) { x += if tag(b) == "button" { p.button(b, x, y, false).0 + 8.0 } else { p.text(&[(&text_of(b).to_uppercase(), Run::Plain)], SMALL, width, x, y, C::Dim, false).0 }; } x };
                    let w = buttons(&mut Page { ink: self.ink, out: Drawn::default() }, 0.0) - 8.0;
                    buttons(self, (width - w) / 2.0);
                    y += 30.0;
                } else if has(k, "ask-detail") { y += self.text(&[(&text_of(k), Run::Plain)], Style { size: 12.0, ..PLAIN }, width - 26.0, 13.0, y + 6.0, C::Fg, true).1 + 12.0; }
                else { y += self.text(&[(&text_of(k).to_uppercase(), Run::Plain)], Style { center: true, ..SMALL }, width - 26.0, 13.0, y, C::Dim, true).1; }
            }
            self.out.h = y + 9.0;
            self.out.items.insert(0, Item::Plate { r: Rect::new(0.0, 0.0, width, self.out.h), round: 10.0, fill: Some(C::Bg), line: Some(C::Line), dashed: true });
        } else if has(n, "think") {
            let text = text_of(n);
            // folded: its first lines only
            let text = if has(n, "open") { text } else { let s: String = text.chars().take(150).collect(); if s.len() < text.len() { s + "\u{2026}" } else { s } };
            let h = self.text(&[("THINKING  ", Run::Label), (&text, Run::Plain)], Style { size: 12.0, tall: 1.45, italic: true, ..PLAIN }, width - 26.0, 13.0, 9.0, C::Dim, true).1;
            self.out.h = h + 18.0;
            self.out.items.insert(0, Item::Plate { r: Rect::new(0.0, 0.0, width, self.out.h), round: 10.0, fill: None, line: Some(C::Line), dashed: true });
            self.hit(Rect::new(0.0, 0.0, width, self.out.h), n, Act::Click);
        } else {
            self.out.h = self.text(&[(&text_of(n).to_uppercase(), Run::Plain)], Style { center: true, ..SMALL }, width - 24.0, 12.0, 9.0, C::Dim, true).1 + 18.0;
        }
    }

    /// The width a control wants; None: it shares the rest with the label.
    fn control_width(&self, n: &Value) -> Option<f32> {
        let kind = n["type"].as_str().unwrap_or("");
        match tag(n) {
            _ if has(n, "set-wide") || kind == "password" || has(n, "mem-text") => None,
            "button" if has(n, "switch") => Some(34.0),
            "button" => Some(self.ink.text(&[(&text_of(n).to_uppercase(), Run::Plain)], BUTTON, 1000.0).map_or(40.0, |t| t.w) + 24.0),
            "span" => Some(46.0),
            "input" if kind == "range" => Some(118.0),
            "input" if kind == "color" => Some(36.0),
            _ => Some(112.0),
        }
    }

    fn control(&mut self, n: &Value, x: f32, mid: f32, w: f32) {
        let value = string(&n["v"]);
        let kind = n["type"].as_str().unwrap_or("");
        match tag(n) {
            "button" if has(n, "switch") => {
                let (r, on) = (Rect::new(x, mid - 9.0, 34.0, 18.0), has(n, "on"));
                self.plate(r, 9.0, None, Some(if on { C::Fg } else { C::Line }));
                self.out.items.push(Item::Dot { x: x + if on { 25.0 } else { 9.0 }, y: mid, r: 6.0, c: if on { C::Accent } else { C::Dim } });
                self.hit(r, n, Act::Click);
            }
            "button" => { self.button(n, x, mid - 13.0, false); }
            "span" => { let t = text_of(n); let tw = self.ink.text(&[(&t, Run::Plain)], CONTROL, w).map_or(0.0, |t| t.w); self.text(&[(&t, Run::Plain)], CONTROL, w, x + w - tw, mid - 7.0, C::Dim, false); }
            "input" if kind == "range" => {
                let num = |k: &str| string(&n[k]).parse::<f64>().unwrap_or(0.0);
                let (min, max, v) = (num("min"), num("max"), value.parse::<f64>().unwrap_or(0.0));
                let part = if max > min { ((v - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 };
                self.out.items.push(Item::Line { a: (x, mid), b: (x + w, mid), c: C::Line, wide: 2.0 });
                self.out.items.push(Item::Dot { x: x + 6.5 + part * (w - 13.0), y: mid, r: 6.5, c: C::Fg });
                self.hit(Rect::new(x, mid - 11.0, w, 22.0), n, Act::Range { min, max, step: num("step").max(0.0001) });
            }
            "input" if kind == "color" => {
                self.plate(Rect::new(x, mid - 11.0, w, 22.0), 11.0, None, Some(C::Line));
                self.out.items.push(Item::Swatch { r: Rect::new(x + 3.0, mid - 8.0, w - 6.0, 16.0), c: rgb(&value) });
                self.hit(Rect::new(x, mid - 11.0, w, 22.0), n, Act::Color(value));
            }
            "select" => {
                let list: Vec<(String, String)> = n["o"].as_array().into_iter().flatten().map(|o| (string(&o[0]), string(&o[1]))).collect();
                let shown = list.iter().find(|o| o.0 == value).map_or(value.clone(), |o| o.1.clone());
                self.plate(Rect::new(x, mid - 12.0, w, 24.0), 12.0, None, Some(C::Line));
                self.text(&[(&shown, Run::Plain)], CONTROL, w - 36.0, x + 14.0, mid - 7.0, C::Fg, false);
                self.arrow(x + w - 15.0, mid);
                self.hit(Rect::new(x, mid - 12.0, w, 24.0), n, Act::Pick(list, value));
            }
            _ => {
                let list = string(&n["list"]);
                self.plate(Rect::new(x, mid - 12.0, w, 24.0), 12.0, None, Some(C::Line));
                let hint = value.is_empty();
                let shown = if hint { string(&n["placeholder"]) } else if kind == "password" { "\u{2022}".repeat(value.chars().count()) } else { value.clone() };
                self.text(&[(&shown, Run::Plain)], CONTROL, w - if list.is_empty() { 22.0 } else { 38.0 }, x + 11.0, mid - 7.0, if hint { C::Dim } else { C::Fg }, false);
                if !list.is_empty() { self.arrow(x + w - 15.0, mid); }
                self.hit(Rect::new(x, mid - 12.0, w, 24.0), n, Act::Field { kind: kind.into(), value, list });
            }
        }
    }
    fn arrow(&mut self, x: f32, mid: f32) {
        for (a, b) in [((x - 4.0, mid - 2.0), (x, mid + 2.0)), ((x, mid + 2.0), (x + 4.0, mid - 2.0))] { self.out.items.push(Item::Line { a, b, c: C::Fg, wide: 1.4 }); }
    }

    fn setting(&mut self, n: &Value, width: f32, first: bool) {
        if tag(n) == "datalist" { return; }
        if has(n, "set-sec") {
            let top = if first { 0.0 } else { self.out.items.push(Item::Line { a: (0.0, 18.5), b: (width, 18.5), c: C::Line, wide: 1.0 }); 31.0 };
            self.out.h = top + self.text(&[(&text_of(n).to_uppercase(), Run::Plain)], Style { spacing: 1.6, ..SMALL }, width, 0.0, top, C::Dim, false).1 + 6.0;
        } else if has(n, "chat-hit") {
            let h = self.text(&[(&text_of(n), Run::Plain)], NOTE, width - 10.0, 10.0, 6.0, C::Dim, true).1;
            self.out.items.push(Item::Line { a: (1.0, 6.0), b: (1.0, 6.0 + h), c: C::Line, wide: 2.0 });
            self.out.h = h + 12.0;
        } else if has(n, "set-note") {
            self.out.h = self.text(&[(&text_of(n), Run::Plain)], NOTE, width, 0.0, 2.0, if has(n, "warn") { C::Accent } else { C::Dim }, true).1 + 8.0;
        } else if tag(n) == "textarea" {
            let value = string(&n["v"]);
            let hint = value.is_empty();
            let h = self.text(&[(&if hint { string(&n["placeholder"]) } else { value.clone() }, Run::Plain)], Style { size: 11.0, tall: 1.45, ..PLAIN }, width - 22.0, 11.0, 12.0, if hint { C::Dim } else { C::Fg }, false).1;
            let r = Rect::new(0.0, 4.0, width, (h + 16.0).max(60.0));
            self.plate(r, 12.0, None, Some(C::Line));
            self.hit(r, n, Act::Field { kind: "area".into(), value, list: String::new() });
            self.out.h = r.h + 12.0;
        } else if has(n, "set-row") {
            let all: Vec<&Value> = kids(n).iter().filter(|k| !k.is_string()).collect();
            let fixed: f32 = all.iter().filter(|k| tag(k) != "label").filter_map(|k| self.control_width(k)).sum::<f32>() + 10.0 * (all.len().max(1) - 1) as f32;
            let sharing = all.iter().filter(|k| tag(k) == "label" || self.control_width(k).is_none()).count().max(1);
            let share = (width - fixed) / sharing as f32;
            // the texts first: they set the height
            let tall = |p: &Page, k: &Value| p.ink.text(&[(&text_of(k), Run::Plain)], LABEL, share).map_or(0.0, |t| t.h);
            let h = all.iter().filter(|k| tag(k) == "label" || has(k, "mem-text")).map(|k| tall(self, k)).fold(26f32, f32::max);
            let (mut x, mid) = (0.0, 4.0 + h / 2.0);
            for k in all {
                let w = if tag(k) == "label" { share } else { self.control_width(k).unwrap_or(share) };
                if tag(k) == "label" || has(k, "mem-text") { let t = tall(self, k); self.text(&[(&text_of(k), Run::Plain)], LABEL, share, x, mid - t / 2.0, C::Fg, has(k, "mem-text")); }
                else { self.control(k, x, mid, w); }
                x += w + 10.0;
            }
            self.out.h = h + 8.0;
        } else {
            // a plain box around other rows
            for k in kids(n) {
                let d = row(self.ink, k, width, true, false);
                let dy = self.out.h;
                self.out.h += d.h;
                self.out.items.extend(d.items.into_iter().map(|i| i.down(dy)));
                self.out.hits.extend(d.hits.into_iter().map(|mut h| { h.r.y += dy; h }));
            }
        }
    }
}

impl Item {
    fn down(self, dy: f32) -> Item {
        let lower = |mut r: Rect| { r.y += dy; r };
        match self {
            Item::Speech { r, user } => Item::Speech { r: lower(r), user },
            Item::Plate { r, round, fill, line, dashed } => Item::Plate { r: lower(r), round, fill, line, dashed },
            Item::Text { x, y, t, c, pick } => Item::Text { x, y: y + dy, t, c, pick },
            Item::Dot { x, y, r, c } => Item::Dot { x, y: y + dy, r, c },
            Item::Swatch { r, c } => Item::Swatch { r: lower(r), c },
            Item::Line { a, b, c, wide } => Item::Line { a: (a.0, a.1 + dy), b: (b.0, b.1 + dy), c, wide },
            Item::Waiting { x, y } => Item::Waiting { x, y: y + dy },
        }
    }
}

/// What a screen reader says for a row, apart from the controls in it.
pub fn said(n: &Value, setting: bool) -> String {
    if let Some(s) = n.as_str() { return s.into(); }
    if matches!(tag(n), "button" | "input" | "select" | "textarea" | "datalist") || setting && matches!(tag(n), "label" | "span") && !has(n, "mem-text") { return String::new(); }
    let mut out = String::new();
    for k in kids(n) {
        let s = said(k, setting);
        if !out.is_empty() && !s.is_empty() && matches!(tag(k), "div" | "pre") { out.push('\n'); }
        out += &s;
    }
    let who = if has(n, "msg") { if has(n, "user") { "You: " } else if has(n, "think") { "Thinking: " } else if has(n, "pet") { "Bloop: " } else { "" } } else { "" };
    if out.trim().is_empty() { String::new() } else { who.to_string() + out.trim() }
}
pub fn is_heading(n: &Value) -> bool { has(n, "set-sec") }
pub fn is_users(n: &Value) -> bool { has(n, "user") }

/// The control `id` somewhere in a row: what to call it, and its node.
pub fn control<'a>(row: &'a Value, id: u64) -> Option<(String, &'a Value)> {
    let me = |n: &Value| n["i"].as_u64() == Some(id);
    fn near<'a>(n: &'a Value, me: &dyn Fn(&Value) -> bool) -> Option<(&'a Value, &'a Value)> { kids(n).iter().find_map(|k| if me(k) { Some((n, k)) } else { near(k, me) }) }
    let (parent, n) = if me(row) { (row, row) } else { near(row, &me)? };
    let word = |k: &str| n[k].as_str().filter(|s| !s.is_empty()).map(String::from);
    let label = || kids(parent).iter().filter(|k| tag(k) == "label").map(text_of).find(|s| !s.is_empty());
    let own = Some(text_of(n)).filter(|t| tag(n) == "button" && t.chars().any(char::is_alphanumeric));
    Some((word("say").or(own).or_else(label).or_else(|| word("title")).or_else(|| word("placeholder")).unwrap_or_default(), n))
}
pub fn is_switch(n: &Value) -> Option<bool> { has(n, "switch").then(|| has(n, "on")) }

/// Lays out one message or one line of the settings.
pub fn row(ink: &Ink, n: &Value, width: f32, setting: bool, first: bool) -> Drawn {
    let mut p = Page { ink, out: Drawn::default() };
    if setting { p.setting(n, width, first); } else { p.message(n, width); }
    p.out
}

/// The commands that fit what is being typed, like popMatches in renderer.js: names that start with it, then names that
/// contain it, then (from 3 letters) descriptions with a word that starts with it.
pub fn matches(commands: &[[String; 3]], typed: &str) -> Vec<usize> {
    let Some(q) = typed.strip_prefix('/').filter(|q| q.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) else { return vec![] };
    let q = q.to_lowercase();
    let starts = |c: &[String; 3]| c[0].starts_with(&q);
    let more = |c: &[String; 3]| q.len() > 1 && !starts(c) && (c[0].contains(&q) || q.len() > 2 && format!(" {}", c[2].to_lowercase()).contains(&format!(" {q}")));
    let all = 0..commands.len();
    all.clone().filter(|i| starts(&commands[*i])).chain(all.filter(|i| more(&commands[*i]))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ink() -> Ink { crate::audio::init(); Ink::new(&[[0; 3]; 6], 2.0, 9, 9).unwrap() }

    #[test]
    fn messages_fit_and_have_their_buttons() {
        let ink = ink();
        let long = "a long line of words that has to be broken somewhere ".repeat(5);
        let d = row(&ink, &json!({ "i": 1, "t": "div", "c": "msg user", "k": [long] }), 300.0, false, false);
        let Item::Speech { r, user: true } = d.items[0] else { panic!("no bubble") };
        assert!(r.w <= 271.0 && r.x + r.w == 300.0 && r.h > 80.0, "{r:?}");
        let code = json!({ "i": 2, "t": "div", "c": "msg pet", "k": [
            { "t": "div", "c": "md-p", "k": ["Use ", { "t": "code", "k": ["x"] }] },
            { "t": "div", "c": "md-pre", "k": [{ "t": "div", "c": "md-pre-head", "k": [{ "t": "span", "k": ["py"] }, { "i": 9, "t": "button", "c": "md-copy", "k": ["Copy"] }] }, { "t": "pre", "k": ["print(1)"] }] }] });
        let d = row(&ink, &code, 300.0, false, false);
        assert!(d.hits.len() == 1 && d.hits[0].id == 9 && d.hits[0].act == Act::Click);
    }

    #[test]
    fn settings_controls_sit_inside_their_row() {
        let ink = ink();
        let r = |k: Value| json!({ "i": 1, "t": "div", "c": "set-row", "k": [{ "t": "label", "k": ["A label"] }, k] });
        for (k, act) in [
            (json!({ "i": 5, "t": "button", "c": "switch on" }), "Click"), (json!({ "i": 5, "t": "input", "type": "range", "min": 0, "max": 10, "step": 1, "v": "5" }), "Range"),
            (json!({ "i": 5, "t": "select", "v": "b", "o": [["a", "A"], ["b", "B"]] }), "Pick"), (json!({ "i": 5, "t": "input", "type": "text", "c": "set-wide", "v": "x", "list": "ai-models" }), "Field"),
            (json!({ "i": 5, "t": "input", "type": "color", "v": "#ff0000" }), "Color"),
        ] {
            let d = row(&ink, &r(k), 340.0, true, false);
            assert_eq!(d.hits.len(), 1);
            let h = &d.hits[0];
            assert!(h.id == 5 && format!("{:?}", h.act).starts_with(act), "{:?}", h.act);
            assert!(h.r.x > 60.0 && h.r.x + h.r.w <= 340.5 && h.r.y >= 0.0 && h.r.y + h.r.h <= d.h, "{:?} in {}", h.r, d.h);
        }
    }

    #[test]
    fn a_question_has_its_buttons_side_by_side() {
        let b = |i: u64, s: &str| json!({ "i": i, "t": "button", "c": "ask-btn", "k": [s] });
        let d = row(&ink(), &json!({ "i": 1, "t": "div", "c": "msg sys ask", "k": [{ "t": "div", "k": ["Remember this?"] }, { "t": "div", "c": "ask-detail", "k": ["likes tea"] }, { "t": "div", "c": "ask-row", "k": [b(2, "Save"), b(3, "Skip")] }] }), 340.0, false, false);
        let [save, skip] = &d.hits[..] else { panic!("{} buttons", d.hits.len()) };
        assert!(save.id == 2 && skip.id == 3 && save.r.x + save.r.w < skip.r.x && skip.r.y + skip.r.h <= d.h && save.r.x > 0.0);
    }

    #[test]
    fn a_typed_key_is_never_shown() {
        let d = row(&ink(), &json!({ "i": 1, "t": "div", "c": "set-row", "k": [{ "t": "label", "k": ["API key"] }, { "i": 5, "t": "input", "type": "password", "v": "sk-secret" }] }), 340.0, true, false);
        let words: Vec<String> = d.items.iter().filter_map(|i| if let Item::Text { t, .. } = i { Some(t.part(0, 99)) } else { None }).collect();
        assert_eq!(words, ["API key", "\u{2022}".repeat(9).as_str()]);
    }

    #[test]
    fn finds_commands_like_the_page() {
        let c = |a: &str, b: &str| [a.to_string(), String::new(), b.to_string()];
        let all = [c("model", "list or switch AI models"), c("listen", "hear your music"), c("memory", "what I remember")];
        assert_eq!(matches(&all, "/m"), [0, 2]);
        assert_eq!(matches(&all, "/mus"), [1]);
        assert_eq!(matches(&all, "/list"), [1, 0]);
        assert!(matches(&all, "hello").is_empty() && matches(&all, "/todo add").is_empty());
    }
}
