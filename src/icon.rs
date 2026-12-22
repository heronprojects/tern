//! The Tern icon, drawn from polygons. There is no image file: the UI uses `svg()`, the window
//! uses `rgba()` and `build.rs` puts `ico_images()` into the exe.

/// Points on a 32 x 32 grid and an RGB colour. Later shapes are painted on top.
type Shape = (&'static [(f32, f32)], [u8; 3]);

const SHAPES: &[Shape] = &[
    // far wing
    (&[(9.0, 17.0), (5.0, 3.0), (17.0, 16.0)], [0x1f, 0x5f, 0xb8]),
    // body: beak on the left, forked tail on the right
    (
        &[
            (1.0, 21.0), (8.0, 16.0), (19.0, 18.0), (31.0, 21.0),
            (24.5, 22.5), (29.0, 28.0), (17.0, 24.5), (8.0, 22.0),
        ],
        [0x2f, 0x80, 0xed],
    ),
    // near wing
    (&[(9.5, 17.0), (29.0, 2.0), (20.0, 21.5)], [0x7f, 0xb8, 0xff]),
];

/// Silent Tern: the same bird in white and grey, still on a transparent background.
const MONO: [[u8; 3]; 3] = [[0x78; 3], [0xb8; 3], [0xff; 3]];

fn inside(points: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut hit = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let ((xi, yi), (xj, yj)) = (points[i], points[j]);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            hit = !hit;
        }
        j = i;
    }
    hit
}

/// Straight-alpha RGBA pixels, top row first.
pub fn rgba(size: u32, mono: bool) -> Vec<u8> {
    const SUB: u32 = 6;
    let step = 32.0 / (size * SUB) as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut sum, mut hits) = ([0u32; 3], 0u32);
            for s in 0..SUB * SUB {
                let x = ((px * SUB + s % SUB) as f32 + 0.5) * step;
                let y = ((py * SUB + s / SUB) as f32 + 0.5) * step;
                let shape = SHAPES.iter().rposition(|(points, _)| inside(points, x, y));
                let color = match (shape, mono) {
                    (Some(i), false) => Some(SHAPES[i].1),
                    (Some(i), true) => Some(MONO[i]),
                    _ => None,
                };
                if let Some(rgb) = color {
                    hits += 1;
                    for c in 0..3 {
                        sum[c] += rgb[c] as u32;
                    }
                }
            }
            let mean = |c: usize| if hits == 0 { 0 } else { (sum[c] / hits) as u8 };
            out.extend_from_slice(&[mean(0), mean(1), mean(2), (hits * 255 / (SUB * SUB)) as u8]);
        }
    }
    out
}

#[allow(dead_code)] // not used by build.rs
pub fn svg(mono: bool) -> String {
    let mut out = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">");
    for (i, (points, color)) in SHAPES.iter().enumerate() {
        let [r, g, b] = if mono { MONO[i] } else { *color };
        let list: Vec<String> = points.iter().map(|(x, y)| format!("{x},{y}")).collect();
        out.push_str(&format!("<path fill=\"#{r:02x}{g:02x}{b:02x}\" d=\"M{}z\"/>", list.join(" ")));
    }
    out.push_str("</svg>");
    out
}

/// (size, icon image) pairs in the 32-bit bitmap format used inside .ico files and exe resources.
#[allow(dead_code)] // only used by build.rs
pub fn ico_images() -> Vec<(u32, Vec<u8>)> {
    [16u32, 20, 24, 32, 48, 64, 256]
        .into_iter()
        .map(|size| {
            let pixels = rgba(size, false);
            let mask_len = (size.div_ceil(32) * 4 * size) as usize;
            let mut data = Vec::with_capacity(40 + pixels.len() + mask_len);
            // BITMAPINFOHEADER; the height counts the colour and the mask bitmap
            for value in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
                data.extend_from_slice(&value.to_le_bytes());
            }
            for row in pixels.chunks_exact((size * 4) as usize).rev() {
                for p in row.chunks_exact(4) {
                    data.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
            }
            data.resize(data.len() + mask_len, 0);
            (size, data)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    /// `cargo test icon -- --nocapture` prints the icon as text.
    #[test]
    fn icon_preview() {
        for size in [16, 32] {
            let px = super::rgba(size, false);
            for row in px.chunks_exact((size * 4) as usize) {
                let line: String = row
                    .chunks_exact(4)
                    .map(|p| match (p[3], p[0]) {
                        (0..=70, _) => "  ",
                        (71..=160, _) => "..",
                        (_, 0..=0x27) => "--",
                        (_, 0x28..=0x50) => "oo",
                        _ => "##",
                    })
                    .collect();
                println!("{line}");
            }
            assert!(px.chunks_exact(4).any(|p| p[3] == 255));
            assert_eq!(px[3], 0, "corner must be transparent");
        }
        assert!(super::svg(true).ends_with("</svg>"));
        let mono = super::rgba(32, true);
        assert!(mono.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2]), "mono stays grey");
        assert_eq!(mono[3], 0, "mono corner must be transparent too");
        assert!(mono.chunks_exact(4).any(|p| p[3] == 255));
    }
}
