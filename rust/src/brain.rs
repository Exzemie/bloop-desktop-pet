//! What the pet does next. No window code, so it can be tested. The odds are the ones in renderer.js (pickBehavior).
use crate::panel::Shown;
use serde_json::Value;

pub struct Settings {
    pub wander: bool,
    pub antics: bool,
    pub speed: f64,
    pub opacity: f64,
    pub on_top: bool,
    pub idle_sleep_min: f64,
    pub stretch_min: f64,
    pub water_min: f64,
    pub listen: bool,
    pub mic: bool,
    pub talk: bool,
    pub panel: Shown,
    pub panel_size: f64,
    pub roam: bool,
    pub roam_text: bool,
    /// How far up the screen it may climb, as a share of the height.
    pub roam_high: f64,
    pub care: bool,
    pub peek: bool,
    pub peek_left: bool,
    pub typing: bool,
    pub agents: bool,
    pub ai_remarks: bool,
    /// 0 when sounds are off.
    pub volume: f64,
}

impl Settings {
    pub fn read(state: &Value) -> Self {
        let s = &state["settings"];
        let on = |k: &str| s[k].as_bool().unwrap_or(true);
        let num = |k: &str, d: f64| s[k].as_f64().unwrap_or(d);
        Settings {
            wander: on("wander"),
            antics: on("antics"),
            speed: num("speed", 1.0),
            opacity: num("opacity", 1.0).clamp(0.1, 1.0),
            on_top: on("alwaysOnTop"),
            idle_sleep_min: num("idleSleep", 0.0),
            stretch_min: num("stretchEvery", 45.0),
            water_min: num("waterEvery", 60.0),
            listen: s["listen"] == true,
            mic: s["listenMode"] == "mic",
            talk: s["copilotTalk"] == true,
            panel: Shown { buttons: on("mediaControls"), time: on("mediaTime"), volume: on("mediaVolume") },
            panel_size: num("visScale", 1.0).clamp(0.7, 1.6),
            roam: s["roam"] == true && on("wander") && s["peek"] != true,
            roam_text: s["roamText"] == true,
            roam_high: num("roamHigh", 1.0 / 6.0).clamp(0.05, 1.0),
            care: on("care"),
            peek: s["peek"] == true,
            peek_left: s["peekSide"] == "left",
            typing: s["inputReactions"] == true,
            agents: s["watchAgents"] == true,
            ai_remarks: on("aiThoughts"),
            volume: if on("sound") { num("volume", 0.6).clamp(0.0, 1.0) } else { 0.0 },
        }
    }
}

pub struct Brain {
    pub state: String,
    pub since: u64,
    pub until: u64,
    pub dir: i32,
    /// 0..100; 0 when hunger is off.
    pub hunger: f64,
    extras: Vec<(String, u64, f64)>,
    last_extra: String,
    seed: u64,
}

/// States that a fast cursor or a greeting must not interrupt.
const CALM: [&str; 6] = ["idle", "walk", "zoomies", "dance", "jump", "spin"];

impl Brain {
    pub fn new(seed: u64) -> Self {
        Brain { state: "idle".into(), since: 0, until: 0, dir: 1, hunger: 0.0, extras: vec![], last_extra: String::new(), seed: seed | 1 }
    }

    /// `extras`: [[state, ms, weight], ...] from the pictures file.
    pub fn set_extras(&mut self, extras: &Value) {
        self.extras = extras.as_array().into_iter().flatten()
            .filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_u64()?, e[2].as_f64()?)))
            .collect();
    }

    pub fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn enter(&mut self, state: &str, now: u64, ms: u64) {
        self.state = state.into();
        self.since = now;
        self.until = now + ms;
        if (state == "walk" || state == "zoomies") && self.random() < 0.5 { self.dir = -self.dir; }
    }

    pub fn calm(&self) -> bool { CALM.contains(&self.state.as_str()) }

    pub fn next(&mut self, now: u64, hour: u32, set: &Settings) {
        let (state, ms) = self.pick(hour, set);
        self.enter(&state, now, ms);
    }

    fn pick(&mut self, hour: u32, set: &Settings) -> (String, u64) {
        let late = !(6..23).contains(&hour);
        let r = self.random();
        let long = 6000 + (self.random() * 9000.0) as u64;
        let nap = 8000 + (self.random() * 12000.0) as u64;
        let of = |s: &str, ms: u64| (s.to_string(), ms);
        if set.peek { return if r < 0.75 { of("idle", 4000 + (self.random() * 5000.0) as u64) } else { of("sleep", 10_000 + (self.random() * 15_000.0) as u64) }; }
        if self.hunger > 78.0 && r < 0.3 { return of("sad", 4500); }
        if !set.wander {
            return match r {
                r if r < 0.7 => of("idle", long),
                r if r < 0.78 && set.antics => self.extra(hour),
                r if r < 0.84 => of("dance", 4000),
                r if r < 0.9 => of("jump", 1600),
                r if r < 0.95 => of("stretch", 3400),
                _ => of("sleep", nap),
            };
        }
        if late && r < 0.25 { return of("sleep", 15000 + (self.random() * 25000.0) as u64); }
        if set.roam && self.random() < 0.3 { return of("jump", 1600); } // hops onto a ledge when one is in reach
        match r {
            r if r < 0.25 => of("walk", 2500 + (self.random() * 4500.0) as u64),
            r if r < 0.70 => of("idle", long),
            r if r < 0.78 => if set.antics { self.extra(hour) } else { of("idle", long) },
            r if r < 0.81 => of("dance", 4000),
            r if r < 0.84 => of("jump", 1600),
            r if r < 0.86 => of("spin", 1800),
            r if r < 0.88 => of("zoomies", 2500),
            r if r < 0.91 => of("stretch", 3400),
            r if r < 0.93 => of("chase", 6000),
            _ => of("sleep", nap),
        }
    }

    fn extra(&mut self, hour: u32) -> (String, u64) {
        let night = !(6..22).contains(&hour);
        let morning = (6..11).contains(&hour);
        let hungry = self.hunger > 60.0;
        let weigh = |name: &str, w: f64, last: &str| {
            let mut k = if name == last { w * 0.1 } else { w };
            if name == "yawn" && night { k *= 4.0; }
            if name == "sip" { k *= if morning { 3.0 } else if night { 0.3 } else { 1.0 }; }
            if name == "beg" && hungry { k *= 4.0; }
            k
        };
        let total: f64 = self.extras.iter().map(|(n, _, w)| weigh(n, *w, &self.last_extra)).sum();
        let mut r = self.random() * total;
        for (n, ms, w) in &self.extras {
            r -= weigh(n, *w, &self.last_extra);
            if r <= 0.0 {
                let pick = (n.clone(), *ms);
                self.last_extra = n.clone();
                return pick;
            }
        }
        ("idle".into(), 6000)
    }
}

/// When the next reminder or scheduled task is due (ms since 1970), if there is one.
pub fn next_due(state: &Value, schedule: &Value) -> Option<u64> {
    let times = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x["at"].as_f64()).map(|t| t as u64).collect::<Vec<_>>();
    times(&state["reminders"]).into_iter().chain(times(schedule)).min()
}

/// A pomodoro that is still running (or paused) needs today's app to count it down.
pub fn pomo_running(state: &Value, now_ms: u64) -> bool {
    let p = &state["pomo"];
    p["pausedLeft"].as_f64().unwrap_or(0.0) > 0.0 || p["end"].as_f64().unwrap_or(0.0) > now_ms as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_only_known_states_and_rests_most() {
        let set = Settings::read(&json!({}));
        let mut b = Brain::new(42);
        b.set_extras(&json!([["yawn", 3000, 3], ["sip", 4200, 2]]));
        let (mut idle, mut seen) = (0, std::collections::HashSet::new());
        for i in 0..5000 {
            b.next(i, 14, &set);
            assert!(b.until > i);
            if b.state == "idle" { idle += 1; }
            seen.insert(b.state.clone());
        }
        assert!((2000..2500).contains(&idle), "idle {idle}");
        for s in ["walk", "idle", "sleep", "yawn", "sip", "chase", "zoomies"] { assert!(seen.contains(s), "{s}"); }
    }

    #[test]
    fn stays_put_when_wandering_is_off() {
        let set = Settings::read(&json!({"settings": {"wander": false, "antics": false}}));
        let mut b = Brain::new(7);
        for i in 0..3000 {
            b.next(i, 14, &set);
            assert!(!["walk", "zoomies", "chase", "yawn"].contains(&b.state.as_str()));
        }
        // tucked into the screen edge it only rests, even when hungry
        let set = Settings::read(&json!({"settings": {"peek": true, "roam": true}}));
        b.hunger = 90.0;
        for i in 0..500 { b.next(i, 14, &set); assert!(["idle", "sleep"].contains(&b.state.as_str())); }
        assert!(!set.roam);
    }

    #[test]
    fn finds_what_is_due_first() {
        let state = json!({"reminders": [{"at": 500, "msg": "x"}, {"at": 300}]});
        assert_eq!(next_due(&state, &json!([{"at": 200}])), Some(200));
        assert_eq!(next_due(&state, &Value::Null), Some(300));
        assert_eq!(next_due(&json!({}), &Value::Null), None);
        assert!(pomo_running(&json!({"pomo": {"end": 900}}), 800));
        assert!(!pomo_running(&json!({"pomo": {"end": 900}}), 1000));
        assert!(!pomo_running(&json!({"pomo": null}), 0));
    }
}
