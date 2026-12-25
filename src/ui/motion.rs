//! Spring animation primitives for UI motion.
use gpui::{SpringConfig, SpringState};

pub const JELLY: SpringConfig = SpringConfig::new(520.0, 46.0, 1.0);
pub const POP: SpringConfig = SpringConfig::new(760.0, 56.0, 1.0);
pub const MODAL: SpringConfig = SpringConfig::new(420.0, 42.0, 1.0);
pub const SOFT: SpringConfig = SpringConfig::new(260.0, 33.0, 1.0);
pub const SNAPPY: SpringConfig = SpringConfig::new(700.0, 54.0, 1.0);
pub const SETTLE: SpringConfig = SpringConfig::new(420.0, 42.0, 1.0);

#[derive(Clone, Copy, Debug)]
pub struct SpringValue {
    pub state: SpringState,
    pub target: f32,
    pub config: SpringConfig,
}

impl SpringValue {
    pub fn new(value: f32, config: SpringConfig) -> Self {
        Self { state: SpringState { position: value, velocity: 0.0 }, target: value, config }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self) {
        self.state = SpringState { position: self.target, velocity: 0.0 };
    }

    pub fn value(&self) -> f32 {
        self.state.position
    }

    pub fn advance(&mut self, dt: f32) -> bool {
        self.state = self.config.step(self.state, self.target, dt);
        if self.config.is_settled(self.state, self.target, 0.001) {
            self.state = SpringState { position: self.target, velocity: 0.0 };
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jelly_settles_without_overshoot() {
        let mut spring = SpringValue::new(0.0, JELLY);
        spring.set_target(1.0);
        let mut peak: f32 = 0.0;
        let mut settled = false;
        for _ in 0..240 {
            settled = spring.advance(1.0 / 60.0);
            peak = peak.max(spring.value());
            if settled {
                break;
            }
        }
        assert!(settled, "spring should settle within four seconds");
        assert!(peak <= 1.0 + 1e-3, "spring should not overshoot, peak was {peak}");
        assert!((spring.value() - 1.0).abs() < 1e-3);
    }

    #[test]
    fn spring_retargets_without_restarting() {
        let mut spring = SpringValue::new(0.0, JELLY);
        spring.set_target(1.0);
        for _ in 0..8 {
            spring.advance(1.0 / 60.0);
        }
        assert!(spring.value() > 0.0);
        let before = spring.state;
        spring.set_target(0.0);
        assert_eq!(spring.state.position, before.position);
        assert_eq!(spring.state.velocity, before.velocity);
    }
}
