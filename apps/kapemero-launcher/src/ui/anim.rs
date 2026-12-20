//! On-demand animation values (only `transform`/`opacity`-style scalars; nothing is animated while idle).

use std::collections::HashMap;
use std::time::Instant;

struct Slot {
    cur: f32,
    target: f32,
    speed: f32,
}

pub struct Anim {
    slots: HashMap<u32, Slot>,
    last: Instant,
    started: Instant,
    moving: bool,
}

impl Default for Anim {
    fn default() -> Self {
        let now = Instant::now();
        Self { slots: HashMap::new(), last: now, started: now, moving: false }
    }
}

impl Anim {
    /// Advances every value toward its target. Returns the elapsed seconds.
    pub fn step(&mut self) -> f32 {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        for s in self.slots.values_mut() {
            let d = s.target - s.cur;
            if d.abs() < 0.002 {
                s.cur = s.target;
            } else {
                s.cur += d * (1.0 - (-s.speed * dt).exp());
            }
        }
        dt
    }

    /// Current value of `id`, easing toward `target` (exponential ease-out, `speed` ~ 1/seconds).
    /// Registers that something is still moving so the caller keeps its timer alive.
    pub fn to(&mut self, id: u32, target: f32, speed: f32) -> f32 {
        let s = self.slots.entry(id).or_insert(Slot { cur: target, target, speed });
        s.target = target;
        s.speed = speed;
        if (s.target - s.cur).abs() >= 0.002 {
            self.moving = true;
        }
        s.cur
    }

    pub fn set(&mut self, id: u32, v: f32) {
        let s = self.slots.entry(id).or_insert(Slot { cur: v, target: v, speed: 12.0 });
        s.cur = v;
    }

    /// True (once) if some value was still moving during the last paint; resets the flag.
    pub fn take_moving(&mut self) -> bool {
        std::mem::take(&mut self.moving)
    }

    /// Seconds since start, for the slow glow pulse.
    pub fn time(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }
}

/// 0..1 triangle-smoothed pulse with the given period.
pub fn pulse(t: f32, period: f32) -> f32 {
    0.5 + 0.5 * (t * std::f32::consts::TAU / period).sin()
}

/// FNV-1a id for a widget label.
pub fn id(s: &str) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for b in s.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_converge_and_report_motion() {
        let mut a = Anim::default();
        assert_eq!(a.to(1, 0.0, 20.0), 0.0);
        assert!(!a.take_moving());
        a.to(1, 1.0, 40.0);
        assert!(a.take_moving());
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(1));
            a.step();
        }
        assert!((a.to(1, 1.0, 40.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn ids_differ_and_pulse_is_bounded() {
        assert_ne!(id("a"), id("b"));
        for i in 0..100 {
            let p = pulse(i as f32 * 0.1, 2.4);
            assert!((0.0..=1.0).contains(&p));
        }
    }
}
