//! Background stars and the particles a moving ball and breaking bricks shed.

use js_sys::Math;

use crate::game::Game;

/// Particles kept at most; the oldest are dropped past this.
const MAX_PARTICLES: usize = 260;
const DROPPED_WHEN_FULL: usize = 80;

pub(crate) struct Particle {
    pub(crate) x: f64,
    pub(crate) y: f64,
    vx: f64,
    vy: f64,
    pub(crate) life: f64,
    pub(crate) radius: f64,
}

pub(crate) struct Star {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) r: f64,
    pub(crate) phase: f64,
}

impl Game {
    pub(crate) fn generate_stars(&mut self) {
        self.stars.clear();
        let count = ((self.width * self.height) / 12000.0).round().max(60.0) as usize;
        for _ in 0..count {
            self.stars.push(Star {
                x: Math::random() * self.width,
                y: Math::random() * self.height,
                r: 0.7 + Math::random() * 1.8,
                phase: Math::random() * std::f64::consts::PI * 2.0,
            });
        }
    }

    pub(crate) fn spawn_hit_particles(&mut self, x: f64, y: f64) {
        for _ in 0..12 {
            let angle = Math::random() * std::f64::consts::PI * 2.0;
            let speed = 60.0 + Math::random() * 180.0;
            self.particles.push(Particle {
                x,
                y,
                vx: speed * angle.cos(),
                vy: speed * angle.sin(),
                life: 0.6 + Math::random() * 0.6,
                radius: 1.5 + Math::random() * 2.5,
            });
        }
        if self.particles.len() > MAX_PARTICLES {
            self.particles.drain(0..DROPPED_WHEN_FULL);
        }
    }

    pub(crate) fn update_particles(&mut self, dt: f64) {
        // Only a ball in flight leaves a trail.
        if !self.ball.is_docked() {
            for _ in 0..3 {
                let jitter = (Math::random() - 0.5) * self.ball.radius * 0.8;
                self.particles.push(Particle {
                    x: self.ball.x + jitter,
                    y: self.ball.y + jitter,
                    vx: (Math::random() - 0.5) * 20.0,
                    vy: 40.0 + Math::random() * 60.0,
                    life: 0.4 + Math::random() * 0.4,
                    radius: 1.5 + Math::random() * 2.5,
                });
            }
        }

        for p in &mut self.particles {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.life -= dt;
            p.radius *= 0.98;
        }
        self.particles.retain(|p| p.life > 0.0 && p.radius > 0.4);
    }
}
