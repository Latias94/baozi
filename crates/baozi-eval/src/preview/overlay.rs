use super::camera::{Camera, Rect};
use super::raster::Frame;
use super::{AXIS_COLORS, PreviewView};

// Five pixels per row, most significant bit at the left.
const GLYPHS: [[u8; 7]; 26] = [
    [14, 17, 17, 31, 17, 17, 17], // A
    [30, 17, 17, 30, 17, 17, 30], // B
    [14, 17, 16, 16, 16, 17, 14], // C
    [30, 17, 17, 17, 17, 17, 30], // D
    [31, 16, 16, 30, 16, 16, 31], // E
    [31, 16, 16, 30, 16, 16, 16], // F
    [14, 17, 16, 23, 17, 17, 14], // G
    [17, 17, 17, 31, 17, 17, 17], // H
    [14, 4, 4, 4, 4, 4, 14],      // I
    [7, 2, 2, 2, 18, 18, 12],     // J
    [17, 18, 20, 24, 20, 18, 17], // K
    [16, 16, 16, 16, 16, 16, 31], // L
    [17, 27, 21, 21, 17, 17, 17], // M
    [17, 25, 21, 19, 17, 17, 17], // N
    [14, 17, 17, 17, 17, 17, 14], // O
    [30, 17, 17, 30, 16, 16, 16], // P
    [14, 17, 17, 17, 21, 18, 13], // Q
    [30, 17, 17, 30, 20, 18, 17], // R
    [15, 16, 16, 14, 1, 1, 30],   // S
    [31, 4, 4, 4, 4, 4, 4],       // T
    [17, 17, 17, 17, 17, 17, 14], // U
    [17, 17, 17, 17, 17, 10, 4],  // V
    [17, 17, 17, 21, 21, 27, 17], // W
    [17, 17, 10, 4, 10, 17, 17],  // X
    [17, 17, 10, 4, 4, 4, 4],     // Y
    [31, 1, 2, 4, 8, 16, 31],     // Z
];

pub(super) fn draw(frame: &mut Frame, view: PreviewView, camera: &Camera) {
    let mut overlay = Overlay {
        frame,
        rect: camera.rect,
    };
    overlay.label(view.label());
    overlay.triad(camera);
}

struct Overlay<'a> {
    frame: &'a mut Frame,
    rect: Rect,
}

impl Overlay<'_> {
    fn label(&mut self, text: &str) {
        let scale = if self.rect.width.min(self.rect.height) >= 380 {
            2
        } else {
            1
        };
        let margin = 6 * scale;
        let width = (text.len() as i64 * 6 - 1 + 10) * scale;
        let height = 15 * scale;
        if (width + margin) as usize > self.rect.width
            || (height + margin) as usize > self.rect.height
        {
            return;
        }
        let left = self.rect.x as i64 + margin;
        let top = self.rect.y as i64 + margin;
        for y in 0..height {
            let inset = if y < scale || y >= height - scale {
                3 * scale
            } else if y < 3 * scale || y >= height - 3 * scale {
                scale
            } else {
                0
            };
            for x in inset..width - inset {
                self.pixel([left + x, top + y], [12, 16, 24], 0.87);
            }
        }
        self.text(
            [left + 5 * scale, top + 4 * scale],
            text.as_bytes(),
            scale,
            [231, 238, 248],
        );
    }

    fn triad(&mut self, camera: &Camera) {
        if self.rect.width < 62 || self.rect.height < 69 {
            return;
        }
        let large = self.rect.width.min(self.rect.height) >= 380;
        let size = if large { 24.0 } else { 15.0 };
        let radius = if large { 37 } else { 27 };
        let center = [
            self.rect.x as i64 + radius + 6,
            self.rect.bottom() as i64 - radius - 6,
        ];
        for y in -radius..=radius {
            for x in -radius..=radius {
                let distance = ((x * x + y * y) as f64).sqrt();
                let alpha = (radius as f64 - distance).clamp(0.0, 1.0) as f32;
                if alpha > 0.0 {
                    self.pixel([center[0] + x, center[1] + y], [12, 16, 24], 0.72 * alpha);
                }
            }
        }
        let right = camera.right.to_array();
        let up = camera.up.to_array();
        let toward = camera.toward.to_array();
        let mut axes = [0, 1, 2];
        axes.sort_by(|&a, &b| toward[a].total_cmp(&toward[b]));
        for axis in axes {
            let [x, y] = [f64::from(right[axis]), -f64::from(up[axis])];
            let color = AXIS_COLORS[axis];
            self.axis(center, size, [x, y], toward[axis], b'X' + axis as u8, color);
        }
    }

    fn axis(
        &mut self,
        center: [i64; 2],
        size: f64,
        [x, y]: [f64; 2],
        depth: f32,
        letter: u8,
        color: [u8; 3],
    ) {
        let endpoint = [
            center[0] + (size * x).round() as i64,
            center[1] + (size * y).round() as i64,
        ];
        let length = x.hypot(y);
        let label = if length > 0.0 {
            let [dx, dy] = [x / length, y / length];
            self.line(center, endpoint, color);
            for side in [-1.0, 1.0] {
                let tail = [
                    endpoint[0] + (-4.0 * dx + side * 2.5 * dy).round() as i64,
                    endpoint[1] + (-4.0 * dy - side * 2.5 * dx).round() as i64,
                ];
                self.line(tail, endpoint, color);
            }
            [
                endpoint[0] + (7.0 * dx).round() as i64 - 2,
                endpoint[1] + (7.0 * dy).round() as i64 - 3,
            ]
        } else {
            for delta in [-1, 1] {
                self.pixel([center[0] + delta, center[1]], color, 1.0);
                self.pixel([center[0], center[1] + delta], color, 1.0);
            }
            if depth > 0.0 {
                self.pixel(center, color, 1.0);
            }
            [center[0] + 5, center[1] + 4]
        };
        self.text(label, &[letter], 1, color);
    }

    fn text(&mut self, [left, top]: [i64; 2], text: &[u8], scale: i64, color: [u8; 3]) {
        for (index, &letter) in text.iter().enumerate() {
            if !letter.is_ascii_uppercase() {
                continue;
            }
            for (y, &bits) in GLYPHS[usize::from(letter - b'A')].iter().enumerate() {
                for x in 0..5 {
                    if bits & (1 << (4 - x)) != 0 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                self.pixel(
                                    [
                                        left + (index as i64 * 6 + x) * scale + dx,
                                        top + y as i64 * scale + dy,
                                    ],
                                    color,
                                    1.0,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn line(&mut self, [mut x, mut y]: [i64; 2], [end_x, end_y]: [i64; 2], color: [u8; 3]) {
        let dx = (end_x - x).abs();
        let dy = -(end_y - y).abs();
        let sx = (end_x - x).signum();
        let sy = (end_y - y).signum();
        let mut error = dx + dy;
        loop {
            self.pixel([x, y], color, 0.94);
            if (x, y) == (end_x, end_y) {
                break;
            }
            let step = 2 * error;
            if step >= dy {
                error += dy;
                x += sx;
            }
            if step <= dx {
                error += dx;
                y += sy;
            }
        }
    }

    fn pixel(&mut self, [x, y]: [i64; 2], color: [u8; 3], alpha: f32) {
        if x >= self.rect.x as i64
            && x < self.rect.right() as i64
            && y >= self.rect.y as i64
            && y < self.rect.bottom() as i64
        {
            self.frame.blend(x as usize, y as usize, color, alpha);
        }
    }
}
