//! Animations: values that move from one state to another over a short time.

use std::{
    collections::HashMap,
    f32::consts::PI,
    time::{Duration, Instant},
};

use crate::canvas::Color;

/// Hover effects.
pub const QUICK: Duration = Duration::from_millis(180);
/// Changes of texts and colors.
pub const NORMAL: Duration = Duration::from_millis(320);
/// The ring and the charts.
pub const SLOW: Duration = Duration::from_millis(900);

/// How the speed changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Easing {
    /// Fast at the start, slow at the end.
    Out,
    /// Slow at both ends.
    InOut,
}

impl Easing {
    fn apply(self, progress: f32) -> f32 {
        match self {
            Self::Out => 1.0 - (1.0 - progress).powi(3),
            Self::InOut => (1.0 - (progress * PI).cos()) / 2.0,
        }
    }
}

/// A number or a color.
pub trait Value: Copy {
    /// As four numbers.
    fn pack(self) -> [f32; 4];
    /// From four numbers.
    fn unpack(parts: [f32; 4]) -> Self;
}

impl Value for f32 {
    fn pack(self) -> [f32; 4] {
        [self, 0.0, 0.0, 0.0]
    }

    fn unpack(parts: [f32; 4]) -> Self {
        parts[0]
    }
}

impl Value for Color {
    fn pack(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    fn unpack([r, g, b, a]: [f32; 4]) -> Self {
        Self { r, g, b, a }
    }
}

#[derive(Debug, Clone, Copy)]
struct Tween {
    from: [f32; 4],
    to: [f32; 4],
    start: Instant,
    duration: Duration,
    easing: Easing,
}

impl Tween {
    fn at(&self, now: Instant) -> [f32; 4] {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration {
            return self.to;
        }
        let progress = self.easing.apply(elapsed.as_secs_f32() / self.duration.as_secs_f32());
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * progress)
    }
}

/// All animated values of a window by name.
#[derive(Debug)]
pub struct Motion<K> {
    tweens: HashMap<K, Tween>,
    /// Turned off, every value changes at once.
    pub is_enabled: bool,
}

impl<K: Eq + std::hash::Hash> Motion<K> {
    /// No animations yet.
    pub fn new() -> Self {
        Self {
            tweens: HashMap::new(),
            is_enabled: true,
        }
    }

    /// Moves a value from `from` to `to`.
    pub fn run<V: Value>(&mut self, key: K, from: V, to: V, duration: Duration, easing: Easing, now: Instant) {
        let duration = if self.is_enabled { duration } else { Duration::ZERO };
        self.tweens.insert(
            key,
            Tween {
                from: from.pack(),
                to: to.pack(),
                start: now,
                duration,
                easing,
            },
        );
    }

    /// Moves a value from where it is now. The first value is set at once.
    #[allow(clippy::float_cmp, reason = "the same target is stored and passed again unchanged")]
    pub fn aim<V: Value>(&mut self, key: K, to: V, duration: Duration, easing: Easing, now: Instant) {
        let from = self.tweens.get(&key).map(|tween| (tween.at(now), tween.to));
        match from {
            Some((_, target)) if target == to.pack() => {}
            Some((current, _)) => self.run(key, V::unpack(current), to, duration, easing, now),
            None => self.run(key, to, to, Duration::ZERO, easing, now),
        }
    }

    /// Current value, or `default` if it was never set.
    pub fn value<V: Value>(&self, key: &K, default: V, now: Instant) -> V {
        self.tweens.get(key).map_or(default, |tween| V::unpack(tween.at(now)))
    }

    /// Moves all values to their targets at once.
    pub fn finish(&mut self) {
        for tween in self.tweens.values_mut() {
            tween.duration = Duration::ZERO;
        }
    }

    /// Whether anything is still moving.
    pub fn is_active(&self, now: Instant) -> bool {
        self.tweens
            .values()
            .any(|tween| now.saturating_duration_since(tween.start) < tween.duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_moves_and_stops() {
        let start = Instant::now();
        let mut motion = Motion::new();
        motion.aim("x", 10.0_f32, NORMAL, Easing::Out, start);
        assert_eq!(
            (motion.value(&"x", 0.0_f32, start), motion.is_active(start)),
            (10.0, false)
        );

        motion.aim("x", 20.0_f32, NORMAL, Easing::InOut, start);
        let middle = motion.value(&"x", 0.0_f32, start + NORMAL / 2);
        assert!((middle - 15.0).abs() < 0.1, "{middle}");
        assert!(motion.is_active(start + NORMAL / 2) && !motion.is_active(start + NORMAL));
        assert_eq!(motion.value(&"x", 0.0_f32, start + NORMAL), 20.0);
        assert_eq!(motion.value(&"y", 7.0_f32, start), 7.0);
    }

    #[test]
    fn all_animations_can_be_finished() {
        let start = Instant::now();
        let mut motion = Motion::new();
        motion.run("x", 0.0_f32, 1.0, SLOW, Easing::Out, start);
        assert!(motion.is_active(start));
        motion.finish();
        assert_eq!(
            (motion.value(&"x", 0.0_f32, start), motion.is_active(start)),
            (1.0, false)
        );
    }

    #[test]
    fn without_animations_values_change_at_once() {
        let start = Instant::now();
        let mut motion = Motion::new();
        motion.is_enabled = false;
        motion.run("x", 0.0_f32, 1.0, SLOW, Easing::Out, start);
        assert_eq!(
            (motion.value(&"x", 0.0_f32, start), motion.is_active(start)),
            (1.0, false)
        );
    }
}
