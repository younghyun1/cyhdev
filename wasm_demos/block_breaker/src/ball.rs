//! The ball and its two states, kept free of browser types so the rules run
//! under host unit tests.

/// Gap between a docked ball and the top of the paddle, in CSS pixels.
const DOCK_GAP: f64 = 6.0;

/// Whether the ball rides the paddle or flies. A flying ball always carries
/// its velocity, so a ball that was launched but has no velocity cannot be
/// represented: whatever takes the velocity away docks the ball, and a docked
/// ball can always be launched again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BallState {
    Docked,
    Flying { vx: f64, vy: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ball {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) radius: f64,
    pub(crate) state: BallState,
}

impl Ball {
    pub(crate) fn new(radius: f64) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            radius,
            state: BallState::Docked,
        }
    }

    pub(crate) fn is_docked(&self) -> bool {
        self.state == BallState::Docked
    }

    /// Puts the ball back on the paddle, whatever it was doing.
    pub(crate) fn dock(&mut self, paddle_center_x: f64, paddle_top: f64) {
        self.state = BallState::Docked;
        self.ride(paddle_center_x, paddle_top);
    }

    fn ride(&mut self, paddle_center_x: f64, paddle_top: f64) {
        self.x = paddle_center_x;
        self.y = paddle_top - self.radius - DOCK_GAP;
    }

    /// Sends a docked ball off at `speed`, `angle` radians above the positive
    /// x axis. A flying ball keeps its course.
    pub(crate) fn launch(&mut self, speed: f64, angle: f64) {
        if self.is_docked() {
            self.state = BallState::Flying {
                vx: speed * angle.cos(),
                vy: -speed * angle.sin(),
            };
        }
    }

    /// Moves a flying ball by its velocity and keeps a docked one on the paddle.
    pub(crate) fn advance(&mut self, dt: f64, paddle_center_x: f64, paddle_top: f64) {
        match self.state {
            BallState::Docked => self.ride(paddle_center_x, paddle_top),
            BallState::Flying { vx, vy } => {
                self.x += vx * dt;
                self.y += vy * dt;
            }
        }
    }

    /// Applies a new viewport. The ball takes the radius for that size and
    /// returns to the paddle, because its position and course belong to the
    /// old layout; the player launches it again.
    pub(crate) fn resize(&mut self, radius: f64, paddle_center_x: f64, paddle_top: f64) {
        self.radius = radius;
        self.dock(paddle_center_x, paddle_top);
    }
}

#[cfg(test)]
mod tests {
    use super::{Ball, BallState};

    #[test]
    fn docked_ball_rides_the_paddle_and_launches_upward() {
        let mut ball = Ball::new(10.0);
        ball.dock(300.0, 500.0);
        assert_eq!((ball.x, ball.y), (300.0, 484.0));
        ball.advance(0.016, 340.0, 500.0);
        assert_eq!((ball.x, ball.y), (340.0, 484.0));

        ball.launch(420.0, std::f64::consts::FRAC_PI_2);
        let BallState::Flying { vx, vy } = ball.state else {
            return assert!(!ball.is_docked(), "launch must leave the dock");
        };
        assert!(vx.abs() < 1e-9);
        assert_eq!(vy, -420.0);
        ball.advance(0.5, 0.0, 500.0);
        assert_eq!(ball.y, 484.0 - 210.0);
    }

    #[test]
    fn launching_a_flying_ball_keeps_its_course() {
        let mut ball = Ball::new(10.0);
        ball.launch(420.0, 1.0);
        let course = ball.state;
        ball.launch(900.0, 2.0);
        assert_eq!(ball.state, course);
    }

    /// A resize used to zero the velocity of a launched ball and leave it
    /// marked as launched, so it hung in place and could not be launched.
    #[test]
    fn resize_docks_a_flying_ball_so_it_can_be_launched_again() {
        let mut ball = Ball::new(10.0);
        ball.dock(300.0, 500.0);
        ball.launch(420.0, 1.0);
        ball.advance(0.25, 300.0, 500.0);

        ball.resize(12.0, 640.0, 670.0);
        assert_eq!(ball.state, BallState::Docked);
        assert_eq!((ball.x, ball.y, ball.radius), (640.0, 652.0, 12.0));

        ball.launch(420.0, 1.0);
        assert!(!ball.is_docked());
    }
}
