//! Translate the small, fixed panel input vocabulary to native desktop events.
//! Panel data is never deserialized as a Bridge command.
use myness::{key::*, Input};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use myness::panel_keys::key_code;

pub struct Controller {
    pos: (f64, f64),
    flags: u64,
    pressed: BTreeSet<u16>,
    buttons: BTreeSet<u16>,
    click: Option<(u16, Instant, (f64, f64), i32)>,
}
impl Default for Controller {
    fn default() -> Self {
        Self {
            pos: (0.5, 0.5),
            flags: 0,
            pressed: BTreeSet::new(),
            buttons: BTreeSet::new(),
            click: None,
        }
    }
}
impl Controller {
    pub fn pinching(&self) -> bool {
        self.flags & (1 << 19) != 0 && self.buttons.contains(&0)
    }
    pub fn event(&self, event: u8) -> Input {
        Input {
            event,
            flags: self.flags,
            x: self.pos.0,
            y: self.pos.1,
            code: 0,
            n: 0,
            z: 0,
            text: String::new(),
        }
    }
    pub fn parse(&mut self, value: &Value) -> Vec<Input> {
        let mut out = Vec::new();
        if let Some(items) = value.as_array() {
            if let Some(i) = self.single(items, &mut out) {
                out.push(i);
            }
        }
        out
    }
    fn single(&mut self, a: &[Value], result: &mut Vec<Input>) -> Option<Input> {
        let int = |i: usize, max: u64| a.get(i)?.as_u64().filter(|n| *n <= max);
        match (a.first()?.as_str()?, a.len()) {
            ("m", 3) | ("p", 4) => {
                self.pos = (
                    int(1, 32766)? as f64 / 32766.,
                    int(2, 32766)? as f64 / 32766.,
                );
                Some(self.event(MOVE))
            }
            ("w", 3) => {
                let delta = |i: usize| {
                    a[i].as_i64()
                        .filter(|v| (-3600..=3600).contains(v))
                        .map(|n| (n as f64 / 3.).round() as i32)
                };
                let mut e = self.event(SCROLL);
                e.n = delta(1)?;
                e.z = delta(2)?;
                (e.n != 0 || e.z != 0).then_some(e)
            }
            ("b", 3) => {
                let code = match int(1, 3)? {
                    1 => 0,
                    3 => 1,
                    2 => 2,
                    _ => return None,
                };
                let down = int(2, 1)? == 1;
                let mut e = self.event(if down { DOWN } else { UP });
                e.code = code;
                if down {
                    if !self.buttons.insert(code) {
                        return None;
                    }
                    let now = Instant::now();
                    let n = self
                        .click
                        .filter(|(button, time, pos, _)| {
                            *button == code
                                && time.elapsed() < Duration::from_millis(440)
                                && (pos.0 - self.pos.0).abs() < 0.003
                                && (pos.1 - self.pos.1).abs() < 0.003
                        })
                        .map_or(1, |(_, _, _, n)| (n + 1).min(4));
                    self.click = Some((code, now, self.pos, n));
                } else if !self.buttons.remove(&code) {
                    return None;
                }
                e.n = self.click.map_or(1, |(_, _, _, n)| n);
                Some(e)
            }
            ("k", 4) => {
                let code = key_code(int(1, 254)?)?;
                let down = int(2, 1)? == 1;
                let mods = int(3, 15)?;
                let was_held = if down {
                    !self.pressed.insert(code)
                } else if self.pressed.remove(&code) {
                    false
                } else {
                    return None;
                };
                self.flags = mods << 17;
                let modifier = (54..=62).contains(&code);
                let mut e = self.event(if modifier {
                    FLAGS
                } else if down {
                    KEYDOWN
                } else {
                    KEYUP
                });
                e.code = code;
                e.n = if modifier {
                    i32::from(down)
                } else {
                    i32::from(was_held)
                };
                Some(e)
            }
            ("t", 2) => {
                let text = a[1].as_str().filter(|s| {
                    !s.is_empty()
                        && s.len() <= 4096
                        && s.encode_utf16().count() <= 950
                        && s.chars()
                            .all(|c| !c.is_control() && !(0xf700..=0xf8ff).contains(&(c as u32)))
                })?;
                // Never turn an IME commit into a shortcut or tear a UTF-16 pair.
                if self.flags != 0 || !self.pressed.is_empty() {
                    return None;
                }
                let mut rest = text;
                while !rest.is_empty() {
                    let end = rest.char_indices().nth(8).map_or(rest.len(), |(i, _)| i);
                    let (part, tail) = rest.split_at(end);
                    rest = tail;
                    for phase in [KEYDOWN, KEYUP] {
                        let mut e = self.event(phase);
                        e.text = part.to_owned();
                        result.push(e);
                    }
                }
                None
            }
            ("reset", 1) => {
                let pos = self.pos;
                *self = Self::default();
                self.pos = pos;
                Some(self.event(RESET))
            }
            _ => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn translation() {
        let mut c = Controller::default();
        c.parse(&json!(["m", 32766, 16383]));
        let p = &c.parse(&json!(["b", 3, 1]))[0];
        assert_eq!((p.event, p.code, p.x, p.y, p.n), (DOWN, 1, 1., 0.5, 1));
        assert!(c.parse(&json!(["b", 3, 1])).is_empty());
        assert_eq!(c.parse(&json!(["b", 3, 0]))[0].event, UP);
        assert_eq!(c.parse(&json!(["b", 3, 1]))[0].n, 2);
        let m = &c.parse(&json!(["k", 91, 1, 8]))[0];
        assert_eq!((m.event, m.code, m.flags, m.n), (FLAGS, 55, 1 << 20, 1));
        let copy = &c.parse(&json!(["k", 67, 1, 8]))[0];
        assert_eq!((copy.event, copy.code, copy.flags), (KEYDOWN, 8, 1 << 20));
        assert!(c.parse(&json!(["t", "text"])).is_empty());
        assert_eq!(c.parse(&json!(["reset"]))[0].event, RESET);
        assert!(c.parse(&json!(["k", 67, 0, 0])).is_empty());
        assert_eq!(c.parse(&json!(["m", 0, 0]))[0].flags, 0);
    }
    #[test]
    fn text_and_boundaries() {
        let mut c = Controller::default();
        let text = "Ёж 😀 é あいうえお 🦀";
        let a = c.parse(&json!(["t", text]));
        assert_eq!(
            a.iter()
                .step_by(2)
                .map(|p| p.text.as_str())
                .collect::<String>(),
            text
        );
        let (pairs, remainder) = a.as_chunks::<2>();
        assert!(remainder.is_empty());
        for pair in pairs {
            assert_eq!(pair[0].event, KEYDOWN);
            assert_eq!(pair[1].event, KEYUP);
            assert_eq!(pair[0].text, pair[1].text);
            assert!(pair[0].text.encode_utf16().count() <= 16);
        }
        for bad in [
            json!({"op":"stop"}),
            json!(["t", "x\n"]),
            json!(["m", 32767, 0]),
            json!(["k", 8, -1, 0]),
            json!(["w", 99, 80000]),
            json!(["b", 9, 1]),
            json!(["t", "x".repeat(951)]),
        ] {
            assert!(c.parse(&bad).is_empty())
        }
    }
}
