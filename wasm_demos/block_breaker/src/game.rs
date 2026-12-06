//! Game state, viewport layout and the per-frame update.

use js_sys::Math;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Window};

use crate::ball::Ball;
use crate::brick_layer::BrickLayer;
use crate::bricks::{Brick, brick_grid, relaid_grid};
use crate::effects::{Particle, Star};

/// The level is the same grid at every viewport size.
const ROWS: usize = 6;
const COLS: usize = 10;
const INITIAL_BALL_SPEED: f64 = 420.0;
const INITIAL_LIVES: i32 = 3;
/// Keyboard paddle speed in CSS pixels per second.
const PADDLE_SPEED: f64 = 820.0;
/// Longest step simulated for one frame, so a stalled tab does not let the
/// ball jump through bricks.
const MAX_STEP_SECONDS: f64 = 0.05;

pub(crate) struct Game {
    window: Window,
    canvas: HtmlCanvasElement,
    pub(crate) ctx: CanvasRenderingContext2d,
    pub(crate) width: f64,
    pub(crate) height: f64,

    pub(crate) paddle_x: f64,
    pub(crate) paddle_y: f64,
    pub(crate) paddle_w: f64,
    pub(crate) paddle_h: f64,
    pub(crate) paddle_target_x: f64,
    pub(crate) pointer_active: bool,

    pub(crate) ball: Ball,
    pub(crate) ball_speed: f64,

    pub(crate) bricks: Vec<Brick>,
    pub(crate) brick_layer: BrickLayer,

    pub(crate) particles: Vec<Particle>,
    pub(crate) stars: Vec<Star>,

    pub(crate) input_left: bool,
    pub(crate) input_right: bool,
    pub(crate) lives: i32,
    pub(crate) score: i32,
    last_time: f64,
    pub(crate) time: f64,
}

impl Game {
    pub(crate) fn new(
        window: Window,
        canvas: HtmlCanvasElement,
        ctx: CanvasRenderingContext2d,
        brick_layer: BrickLayer,
    ) -> Self {
        Self {
            window,
            canvas,
            ctx,
            width: 0.0,
            height: 0.0,
            paddle_x: 0.0,
            paddle_y: 0.0,
            paddle_w: 180.0,
            paddle_h: 16.0,
            paddle_target_x: 0.0,
            pointer_active: false,
            ball: Ball::new(10.0),
            ball_speed: INITIAL_BALL_SPEED,
            bricks: Vec::new(),
            brick_layer,
            particles: Vec::new(),
            stars: Vec::new(),
            input_left: false,
            input_right: false,
            lives: INITIAL_LIVES,
            score: 0,
            last_time: 0.0,
            time: 0.0,
        }
    }

    pub(crate) fn paddle_center(&self) -> f64 {
        self.paddle_x + self.paddle_w * 0.5
    }

    pub(crate) fn dock_ball(&mut self) {
        self.ball.dock(self.paddle_center(), self.paddle_y);
    }

    /// Starts over after the last life is lost.
    pub(crate) fn reset_game(&mut self) {
        self.score = 0;
        self.lives = INITIAL_LIVES;
        self.ball_speed = INITIAL_BALL_SPEED;
        self.start_level();
    }

    /// Lays out a full level of live bricks and returns the ball to the paddle.
    fn start_level(&mut self) {
        self.bricks = brick_grid(self.width, ROWS, COLS);
        self.brick_layer.invalidate();
        self.dock_ball();
    }

    /// Fits the canvas, paddle, ball and bricks to the window. Progress
    /// survives: broken bricks stay broken and the score and lives are kept.
    /// The ball returns to the paddle to be launched again.
    pub(crate) fn resize(&mut self) {
        let width = self
            .window
            .inner_width()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(960.0);
        let height = self
            .window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(540.0);
        let dpr = self.window.device_pixel_ratio().max(1.0);

        self.width = width;
        self.height = height;

        let backing_width = (width * dpr) as u32;
        let backing_height = (height * dpr) as u32;
        self.canvas.set_width(backing_width);
        self.canvas.set_height(backing_height);
        self.brick_layer.resize(backing_width, backing_height, dpr);
        let _ = self
            .canvas
            .style()
            .set_property("width", &format!("{}px", width));
        let _ = self
            .canvas
            .style()
            .set_property("height", &format!("{}px", height));

        let _ = self.ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);

        self.paddle_w = (self.width * 0.18).clamp(120.0, 240.0);
        self.paddle_h = 16.0;
        self.paddle_y = self.height - 50.0;
        self.paddle_x = (self.width - self.paddle_w) * 0.5;
        self.paddle_target_x = self.paddle_x;

        self.bricks = relaid_grid(&self.bricks, self.width, ROWS, COLS);
        self.brick_layer.invalidate();
        self.generate_stars();
        self.ball.resize(
            (self.width * 0.012).clamp(8.0, 14.0),
            self.paddle_center(),
            self.paddle_y,
        );
    }

    /// Launches a docked ball at a random upward angle; does nothing in flight.
    pub(crate) fn launch_ball(&mut self) {
        if self.ball.is_docked() {
            let angle = (Math::random() * 0.7 + 0.15) * std::f64::consts::PI;
            self.ball.launch(self.ball_speed, angle);
        }
    }

    pub(crate) fn tick(&mut self, now: f64) {
        if self.last_time == 0.0 {
            self.last_time = now;
        }
        let dt = ((now - self.last_time) / 1000.0).min(MAX_STEP_SECONDS);
        self.last_time = now;
        self.time += dt;

        self.update(dt);
        self.brick_layer
            .redraw_if_stale(&self.bricks, self.width, self.height);
        self.draw();
    }

    fn update(&mut self, dt: f64) {
        if self.pointer_active {
            self.paddle_x = self.paddle_target_x;
        } else {
            if self.input_left {
                self.paddle_x -= PADDLE_SPEED * dt;
            }
            if self.input_right {
                self.paddle_x += PADDLE_SPEED * dt;
            }
        }
        self.paddle_x = self.paddle_x.clamp(0.0, self.width - self.paddle_w);

        self.ball.advance(dt, self.paddle_center(), self.paddle_y);
        self.handle_collisions();
        self.update_particles(dt);

        if self.bricks.iter().all(|b| !b.alive) {
            self.ball_speed *= 1.06;
            self.start_level();
        }
    }
}
