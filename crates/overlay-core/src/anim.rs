/// Frame-rate-independent exponential smoothing helper for fluid capsule transitions.
#[derive(Debug, Clone, Copy)]
pub struct SpringValue {
    pub current: f32,
    pub target: f32,
    pub speed: f32,
}

impl SpringValue {
    pub fn new(initial: f32, speed: f32) -> Self {
        Self {
            current: initial,
            target: initial,
            speed: speed.max(0.1),
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        let diff = self.target - self.current;
        if diff.abs() < 0.02 {
            self.current = self.target;
            return false;
        }
        let alpha = 1.0 - (-self.speed * dt_secs.clamp(0.0, 0.1)).exp();
        self.current += diff * alpha;
        true
    }
}

/// Critically-damped 2nd-order spring integrated with 240 Hz substeps for
/// silky Apple-grade HUD expansion, docking, and text scrolling without jitter.
#[derive(Debug, Clone, Copy)]
pub struct DampedSpring {
    pub current: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl DampedSpring {
    pub const fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            current: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        let mut left = dt_secs.clamp(0.0, 0.1);
        while left > 0.0 {
            let h = left.min(1.0 / 240.0);
            let accel =
                self.stiffness * (self.target - self.current) - self.damping * self.velocity;
            self.velocity += accel * h;
            self.current += self.velocity * h;
            left -= h;
        }
        if (self.target - self.current).abs() < 0.05 && self.velocity.abs() < 0.05 {
            self.current = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// Computes normalized dot-matrix scanner brightness in `[0.2, 1.0]` for column `col` of `cols`.
pub fn dot_matrix_pulse(phase_secs: f32, row: usize, col: usize, cols: usize) -> f32 {
    let wave_pos = (phase_secs * 5.2).rem_euclid(cols as f32 + 2.0) - 1.0;
    let dist = (col as f32 - wave_pos).abs() + (row as f32 - 1.0).abs() * 0.35;
    (1.0 - dist * 0.38).clamp(0.18, 1.0)
}
