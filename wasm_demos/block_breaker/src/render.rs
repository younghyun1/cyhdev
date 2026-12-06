//! Drawing one frame onto the visible canvas.

use crate::game::Game;

const FULL_TURN: f64 = std::f64::consts::PI * 2.0;

impl Game {
    pub(crate) fn draw(&self) {
        let ctx = &self.ctx;
        ctx.set_global_alpha(1.0);

        let gradient = ctx.create_linear_gradient(0.0, 0.0, 0.0, self.height);
        gradient.add_color_stop(0.0, "#0b1026").ok();
        gradient.add_color_stop(0.45, "#111c3f").ok();
        gradient.add_color_stop(1.0, "#1d0f2e").ok();
        ctx.set_fill_style_canvas_gradient(&gradient);
        ctx.fill_rect(0.0, 0.0, self.width, self.height);

        ctx.set_fill_style_str("rgba(255,255,255,0.08)");
        for i in 0..12 {
            let y = self.height * 0.08 + i as f64 * 48.0;
            ctx.fill_rect(0.0, y, self.width, 1.0);
        }

        // The colour is the same for every star, and each assignment copies
        // the string into the browser and parses it again, so it is set once.
        ctx.set_fill_style_str("#ffffff");
        for star in &self.stars {
            let twinkle = (self.time * 1.8 + star.phase).sin() * 0.5 + 0.6;
            ctx.set_global_alpha(twinkle.clamp(0.2, 0.9));
            ctx.fill_rect(star.x, star.y, star.r, star.r);
        }
        ctx.set_global_alpha(1.0);

        self.brick_layer.blit(ctx, self.width, self.height);

        ctx.save();
        ctx.set_shadow_blur(30.0);
        ctx.set_shadow_color("rgba(67, 214, 255, 0.7)");
        let paddle_grad = ctx.create_linear_gradient(
            self.paddle_x,
            self.paddle_y,
            self.paddle_x,
            self.paddle_y + self.paddle_h,
        );
        paddle_grad.add_color_stop(0.0, "#7ee8ff").ok();
        paddle_grad.add_color_stop(1.0, "#1aa0ff").ok();
        ctx.set_fill_style_canvas_gradient(&paddle_grad);
        ctx.fill_rect(self.paddle_x, self.paddle_y, self.paddle_w, self.paddle_h);
        ctx.restore();

        ctx.save();
        ctx.set_global_composite_operation("lighter").ok();
        // One colour for all particles, set once for the same reason as the stars.
        ctx.set_fill_style_str("rgba(110, 227, 255, 1.0)");
        for p in &self.particles {
            ctx.set_global_alpha((p.life * 1.6).clamp(0.0, 0.6));
            ctx.begin_path();
            let _ = ctx.arc(p.x, p.y, p.radius, 0.0, FULL_TURN);
            ctx.fill();
        }
        ctx.restore();
        ctx.set_global_alpha(1.0);

        let ball = &self.ball;
        ctx.save();
        ctx.set_shadow_blur(28.0);
        ctx.set_shadow_color("rgba(255, 255, 255, 0.9)");
        let ball_grad = ctx
            .create_radial_gradient(
                ball.x - 3.0,
                ball.y - 3.0,
                2.0,
                ball.x,
                ball.y,
                ball.radius * 2.2,
            )
            .ok();
        if let Some(ball_grad) = ball_grad {
            ball_grad.add_color_stop(0.0, "#ffffff").ok();
            ball_grad.add_color_stop(0.6, "#9df3ff").ok();
            ball_grad
                .add_color_stop(1.0, "rgba(120, 180, 255, 0.1)")
                .ok();
            ctx.set_fill_style_canvas_gradient(&ball_grad);
        } else {
            ctx.set_fill_style_str("#d8f7ff");
        }
        ctx.begin_path();
        let _ = ctx.arc(ball.x, ball.y, ball.radius, 0.0, FULL_TURN);
        ctx.fill();
        ctx.restore();

        ctx.set_fill_style_str("rgba(255,255,255,0.9)");
        ctx.set_font("16px system-ui, sans-serif");
        ctx.fill_text(&format!("Score: {}", self.score), 24.0, 32.0)
            .ok();
        ctx.fill_text(&format!("Lives: {}", self.lives), self.width - 120.0, 32.0)
            .ok();

        if ball.is_docked() {
            ctx.set_fill_style_str("rgba(255,255,255,0.75)");
            ctx.set_font("18px system-ui, sans-serif");
            ctx.fill_text(
                "Click / tap or press Space to launch",
                self.width * 0.5 - 180.0,
                self.height * 0.6,
            )
            .ok();
        }
    }
}
