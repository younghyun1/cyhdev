//! What a flying ball bounces off: walls, the paddle and bricks.

use crate::ball::BallState;
use crate::game::Game;

impl Game {
    /// Resolves this frame's contacts. A docked ball touches nothing.
    pub(crate) fn handle_collisions(&mut self) {
        let BallState::Flying { mut vx, mut vy } = self.ball.state else {
            return;
        };
        let r = self.ball.radius;

        if self.ball.x - r <= 0.0 {
            self.ball.x = r;
            vx = vx.abs();
        }
        if self.ball.x + r >= self.width {
            self.ball.x = self.width - r;
            vx = -vx.abs();
        }
        if self.ball.y - r <= 0.0 {
            self.ball.y = r;
            vy = vy.abs();
        }
        if self.ball.y - r > self.height {
            self.lives -= 1;
            if self.lives <= 0 {
                self.reset_game();
            } else {
                self.dock_ball();
            }
            return;
        }

        if vy > 0.0
            && self.ball.y + r >= self.paddle_y
            && self.ball.y + r <= self.paddle_y + self.paddle_h + 4.0
            && self.ball.x >= self.paddle_x
            && self.ball.x <= self.paddle_x + self.paddle_w
        {
            // The further from the paddle's centre, the flatter the bounce.
            let hit = (self.ball.x - self.paddle_center()) / (self.paddle_w * 0.5);
            let angle = hit.clamp(-1.0, 1.0) * 75.0_f64.to_radians();
            let speed = (vx * vx + vy * vy).sqrt().max(self.ball_speed * 0.85);
            vx = speed * angle.sin();
            vy = -speed * angle.cos();
            self.ball.y = self.paddle_y - r - 1.0;
        }

        let (x, y) = (self.ball.x, self.ball.y);
        let struck = self
            .bricks
            .iter_mut()
            .find(|brick| brick.alive && brick.touches(x, y, r));
        if let Some(brick) = struck {
            brick.alive = false;
            let (center_x, center_y) = brick.center();
            if brick.struck_from_the_side(x, y, r) {
                vx = -vx;
            } else {
                vy = -vy;
            }
            self.score += 100;
            self.brick_layer.invalidate();

            // Every broken brick speeds the ball up a little.
            self.ball_speed *= 1.003;
            let speed = (vx * vx + vy * vy).sqrt();
            if speed > 0.0 {
                let scale = self.ball_speed / speed;
                vx *= scale;
                vy *= scale;
            }
            self.spawn_hit_particles(center_x, center_y);
        }

        self.ball.state = BallState::Flying { vx, vy };
    }
}
