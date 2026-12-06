//! Brick grid layout and colours, kept free of browser types so the rules run
//! under host unit tests.

const MARGIN_X: f64 = 40.0;
const TOP: f64 = 80.0;
const SPACING: f64 = 12.0;
const BRICK_HEIGHT: f64 = 28.0;
const MIN_USABLE_WIDTH: f64 = 200.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Brick {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
    pub(crate) alive: bool,
    pub(crate) hue: f64,
    pub(crate) palette: BrickPalette,
}

/// Fill and glow colours for one brick, formatted once per layout instead of
/// three `format!` calls per brick per frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BrickPalette {
    pub(crate) top: String,
    pub(crate) bottom: String,
    pub(crate) glow: String,
}

impl BrickPalette {
    pub(crate) fn for_hue(hue: f64) -> Self {
        Self {
            top: format!("hsla({hue}, 88%, 68%, 0.95)"),
            bottom: format!("hsla({hue}, 80%, 46%, 0.95)"),
            glow: format!("hsla({hue}, 90%, 60%, 0.7)"),
        }
    }
}

/// Lays out a fresh level of `rows` by `cols` live bricks across a viewport
/// `width` CSS pixels wide, with hues shifting by row and column.
pub(crate) fn brick_grid(width: f64, rows: usize, cols: usize) -> Vec<Brick> {
    let columns = cols as f64;
    let usable_w = (width - MARGIN_X * 2.0 - SPACING * (columns - 1.0)).max(MIN_USABLE_WIDTH);
    let brick_w = usable_w / columns;
    let mut bricks = Vec::with_capacity(rows.saturating_mul(cols));
    for row in 0..rows {
        for col in 0..cols {
            let hue = 200.0 + (row as f64 * 12.0) + (col as f64 * 4.0);
            bricks.push(Brick {
                x: MARGIN_X + col as f64 * (brick_w + SPACING),
                y: TOP + row as f64 * (BRICK_HEIGHT + SPACING),
                w: brick_w,
                h: BRICK_HEIGHT,
                alive: true,
                hue,
                palette: BrickPalette::for_hue(hue),
            });
        }
    }
    bricks
}

/// Lays the level out again for a new viewport width. Each brick keeps
/// whether it was broken: the grid has the same rows and columns at every
/// width, so bricks correspond by index. With no previous level every brick
/// is alive.
pub(crate) fn relaid_grid(previous: &[Brick], width: f64, rows: usize, cols: usize) -> Vec<Brick> {
    let mut bricks = brick_grid(width, rows, cols);
    for (brick, old) in bricks.iter_mut().zip(previous) {
        brick.alive = old.alive;
    }
    bricks
}

impl Brick {
    pub(crate) fn center(&self) -> (f64, f64) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    /// Whether a ball of `radius` centred on `(x, y)` overlaps this brick.
    pub(crate) fn touches(&self, x: f64, y: f64, radius: f64) -> bool {
        let dx = x - x.clamp(self.x, self.x + self.w);
        let dy = y - y.clamp(self.y, self.y + self.h);
        dx * dx + dy * dy <= radius * radius
    }

    /// Whether a touching ball struck a vertical side, so its horizontal
    /// velocity reverses. The ball entered along the axis on which it
    /// overlaps the brick least.
    pub(crate) fn struck_from_the_side(&self, x: f64, y: f64, radius: f64) -> bool {
        let (center_x, center_y) = self.center();
        let overlap_x = (self.w * 0.5 + radius) - (x - center_x).abs();
        let overlap_y = (self.h * 0.5 + radius) - (y - center_y).abs();
        overlap_x < overlap_y
    }
}

#[cfg(test)]
mod tests {
    use super::{BrickPalette, brick_grid, relaid_grid};

    /// A resize used to rebuild the level with every brick alive while the
    /// score stayed.
    #[test]
    fn relaid_grid_keeps_broken_bricks_broken_at_the_new_width() {
        let mut bricks = brick_grid(1280.0, 6, 10);
        for index in [0, 17, 59] {
            bricks[index].alive = false;
        }
        let relaid = relaid_grid(&bricks, 800.0, 6, 10);
        assert_eq!(relaid.len(), 60);
        let broken: Vec<usize> = relaid
            .iter()
            .enumerate()
            .filter(|(_, brick)| !brick.alive)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(broken, [0, 17, 59]);
        assert!(relaid[1].w < bricks[1].w);
        assert_eq!(relaid, {
            let mut fresh = brick_grid(800.0, 6, 10);
            for index in [0, 17, 59] {
                fresh[index].alive = false;
            }
            fresh
        });
    }

    #[test]
    fn first_layout_has_every_brick_alive() {
        let bricks = relaid_grid(&[], 1280.0, 6, 10);
        assert_eq!(bricks, brick_grid(1280.0, 6, 10));
    }

    #[test]
    fn ball_contact_and_struck_side_follow_the_overlap() {
        let bricks = brick_grid(1280.0, 1, 1);
        let brick = &bricks[0];
        let (center_x, center_y) = brick.center();
        // Just below the bottom edge: touching, and a vertical bounce.
        let below = brick.y + brick.h + 9.0;
        assert!(brick.touches(center_x, below, 10.0));
        assert!(!brick.touches(center_x, below + 2.0, 10.0));
        assert!(!brick.struck_from_the_side(center_x, below, 10.0));
        // Just left of the left edge: a horizontal bounce.
        let left = brick.x - 9.0;
        assert!(brick.touches(left, center_y, 10.0));
        assert!(brick.struck_from_the_side(left, center_y, 10.0));
    }

    #[test]
    fn palette_matches_the_per_frame_format_it_replaces() {
        let palette = BrickPalette::for_hue(212.0);
        assert_eq!(palette.top, "hsla(212, 88%, 68%, 0.95)");
        assert_eq!(palette.bottom, "hsla(212, 80%, 46%, 0.95)");
        assert_eq!(palette.glow, "hsla(212, 90%, 60%, 0.7)");
    }

    #[test]
    fn grid_precomputes_each_brick_palette_from_its_hue() {
        let bricks = brick_grid(1280.0, 6, 10);
        assert_eq!(bricks.len(), 60);
        assert!(bricks.iter().all(|brick| brick.alive));
        assert!(
            bricks
                .iter()
                .all(|brick| brick.palette == BrickPalette::for_hue(brick.hue))
        );
        let last = bricks.last().map(|brick| brick.hue);
        assert_eq!(last, Some(200.0 + 5.0 * 12.0 + 9.0 * 4.0));
    }

    #[test]
    fn grid_keeps_a_minimum_width_on_narrow_viewports() {
        let bricks = brick_grid(100.0, 1, 4);
        let widths = bricks.iter().map(|brick| brick.w).collect::<Vec<_>>();
        assert_eq!(widths, [50.0; 4]);
    }
}
