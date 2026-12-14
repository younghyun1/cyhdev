//! Orbit camera drag shared by the GPU and CPU renderers. Kept free of
//! browser types so both renderers follow one tested rule.

/// Camera rotation per CSS pixel of pointer travel.
const RADIANS_PER_PIXEL: f32 = 0.005;
/// Keeps the camera from passing over the top or under the floor.
const PITCH_LIMIT: f32 = 1.35;
const MIN_PITCH: f32 = -0.10;
/// Bit of the primary button in a pointer event's pressed-buttons mask.
const PRIMARY_BUTTON: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OrbitDrag {
    dragging: bool,
    last: (f64, f64),
    yaw: f32,
    pitch: f32,
}

impl OrbitDrag {
    pub(crate) fn initial() -> Self {
        Self::new(0.50, 0.19)
    }
    pub(crate) fn new(yaw: f32, pitch: f32) -> Self {
        Self {
            dragging: false,
            last: (0.0, 0.0),
            yaw,
            pitch,
        }
    }

    pub(crate) fn yaw(&self) -> f32 {
        self.yaw
    }

    pub(crate) fn pitch(&self) -> f32 {
        self.pitch
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// The primary button went down over the canvas at these client coordinates.
    pub(crate) fn press(&mut self, x: f64, y: f64) {
        self.dragging = true;
        self.last = (x, y);
    }

    pub(crate) fn release(&mut self) {
        self.dragging = false;
    }

    /// The pointer moved; `buttons` is the event's pressed-buttons mask.
    /// Returns whether the camera turned.
    ///
    /// A button released outside the window or the embedding frame produces
    /// no release event here. The mask on the next move shows it, and the
    /// drag ends instead of following a pointer with no button held.
    pub(crate) fn moved(&mut self, x: f64, y: f64, buttons: u16) -> bool {
        if !self.dragging {
            return false;
        }
        if buttons & PRIMARY_BUTTON == 0 {
            self.dragging = false;
            return false;
        }
        let (dx, dy) = (x - self.last.0, y - self.last.1);
        self.last = (x, y);
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        self.yaw += dx as f32 * RADIANS_PER_PIXEL;
        self.pitch = (self.pitch + dy as f32 * RADIANS_PER_PIXEL).clamp(MIN_PITCH, PITCH_LIMIT);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{MIN_PITCH, OrbitDrag, PITCH_LIMIT};

    #[test]
    fn dragging_turns_the_camera_by_pointer_travel() {
        let mut orbit = OrbitDrag::new(0.0, 0.15);
        assert!(!orbit.moved(50.0, 50.0, 1), "no drag before a press");
        orbit.press(100.0, 100.0);
        assert!(orbit.moved(300.0, 80.0, 1));
        assert!((orbit.yaw() - 1.0).abs() < 1e-6);
        assert!((orbit.pitch() - 0.05).abs() < 1e-6);
        assert!(!orbit.moved(300.0, 80.0, 1), "no travel, no turn");
        orbit.release();
        assert!(!orbit.moved(400.0, 80.0, 1));
        assert!((orbit.yaw() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn pitch_stops_at_its_limit() {
        let mut orbit = OrbitDrag::new(0.0, 0.0);
        orbit.press(0.0, 0.0);
        assert!(orbit.moved(0.0, 10_000.0, 1));
        assert_eq!(orbit.pitch(), PITCH_LIMIT);
        assert!(orbit.moved(0.0, -10_000.0, 1));
        assert_eq!(orbit.pitch(), MIN_PITCH);
    }

    /// The release happened outside the viewport, so only the mask on the
    /// next move shows that the button is up.
    #[test]
    fn move_without_the_button_ends_the_drag_and_does_not_turn() {
        let mut orbit = OrbitDrag::new(0.3, 0.15);
        orbit.press(100.0, 100.0);
        assert!(!orbit.moved(500.0, 400.0, 0));
        assert!(!orbit.is_dragging());
        assert_eq!((orbit.yaw(), orbit.pitch()), (0.3, 0.15));
        // Another button held without the primary one does not drag either.
        orbit.press(100.0, 100.0);
        assert!(!orbit.moved(500.0, 400.0, 2));
        assert!(!orbit.is_dragging());
        assert!(!orbit.moved(600.0, 400.0, 1));
    }
}
