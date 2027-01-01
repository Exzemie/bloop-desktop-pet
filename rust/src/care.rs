//! Hunger, mood and bond: the numbers in state.json under "care", with the rules of renderer.js (careTick, feedPet, onPetted).
use serde_json::{json, Value};

#[derive(Debug, PartialEq, Clone)]
pub struct Care { pub hunger: f64, pub affection: f64, pub bond: f64, pub fed: u64, last: u64 }

impl Care {
    /// `now`: ms since 1970, like everything here.
    pub fn read(v: &Value, now: u64) -> Self {
        let num = |k: &str, or: f64| v[k].as_f64().filter(|n| n.is_finite()).unwrap_or(or);
        Care {
            hunger: num("hunger", 25.0).clamp(0.0, 100.0), affection: num("affection", 60.0).clamp(0.0, 100.0), bond: num("bond", 0.0).max(0.0), fed: num("fed", 0.0) as u64,
            last: match num("last", 0.0) as u64 { 0 => now, t => t },
        }
    }
    pub fn write(&self) -> Value { json!({ "hunger": self.hunger, "affection": self.affection, "bond": self.bond, "fed": self.fed, "last": self.last }) }

    /// Time passes, a minute at a time. True when something changed.
    pub fn pass(&mut self, now: u64) -> bool {
        let min = now.saturating_sub(self.last) as f64 / 60_000.0;
        if min < 1.0 { if now < self.last { self.last = now; } return false; } // the clock was set back
        let away = min > 10.0; // closed or asleep: it ages slowly
        self.hunger = (self.hunger + min * if away { 0.2 } else { 1.1 }).min(100.0);
        self.fond(-min * if away { 0.08 } else { 0.35 });
        self.last = now;
        true
    }
    pub fn fond(&mut self, by: f64) { self.affection = (self.affection + by).clamp(0.0, 100.0); }

    /// False when it is too full to eat.
    pub fn feed(&mut self) -> bool {
        if self.hunger < 8.0 { return false; }
        self.hunger = (self.hunger - 38.0).max(0.0);
        self.fond(5.0);
        self.fed += 1;
        true
    }

    /// `levels`: BOND_LEVELS in renderer.js, [[from, name], ...]. The new level's name when this reaches one.
    pub fn closer(&mut self, by: f64, levels: &Value) -> Option<String> {
        let level = |b: f64| levels.as_array().into_iter().flatten().rfind(|l| l[0].as_f64().is_some_and(|min| b >= min)).and_then(|l| l[1].as_str());
        let was = level(self.bond);
        self.bond += by;
        level(self.bond).filter(|l| was != Some(l)).map(String::from)
    }

    pub fn mood(&self) -> &'static str {
        if self.hunger > 75.0 { "hungry" } else if self.affection < 25.0 { "lonely" } else if self.affection > 70.0 && self.hunger < 45.0 { "delighted" } else { "content" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gets_hungry_eats_and_makes_friends() {
        let min = 60_000;
        let mut c = Care::read(&json!({"hunger": 60, "affection": 50, "bond": 7, "last": 1000 * min}), 0);
        assert!(!c.pass(1000 * min + 59_000));
        assert!(c.pass(1010 * min));
        assert!((c.hunger - 71.0).abs() < 1e-9 && (c.affection - 46.5).abs() < 1e-9);
        assert!(c.pass(1110 * min)); // closed for 100 minutes: slowly
        assert!((c.hunger - 91.0).abs() < 1e-9);
        assert_eq!(c.mood(), "hungry");
        assert!(c.feed() && c.feed() && c.feed() && !c.feed());
        let levels = json!([[0, "Stranger"], [8, "Acquaintance"], [25, "Buddy"]]);
        assert_eq!(c.closer(0.5, &levels), None);
        assert_eq!(c.closer(1.0, &levels), Some("Acquaintance".into()));
        assert_eq!(Care::read(&c.write(), 0), c);
        assert_eq!(Care::read(&Value::Null, 5).hunger, 25.0);
    }
}
