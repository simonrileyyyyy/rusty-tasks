// The app icon, drawn in code: a rust-orange rounded square with a white pulse line.
// Shared by build.rs (the .exe icon) and the app (the window icon).
#[allow(dead_code)]
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let ss = 4u32;
    let pts: [(f32, f32); 6] = [(0.17, 0.56), (0.35, 0.56), (0.45, 0.28), (0.57, 0.76), (0.67, 0.48), (0.83, 0.48)];
    let th = (0.085 * s).max(1.6);
    let (m, r) = (0.06 * s, 0.22 * s);
    let mut out = vec![0u8; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let (mut cr, mut cg, mut cb, mut ca) = (0f32, 0f32, 0f32, 0f32);
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = px as f32 + (sx as f32 + 0.5) / ss as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / ss as f32;
                    // rounded square
                    let qx = (x - s / 2.0).abs() - (s / 2.0 - m - r);
                    let qy = (y - s / 2.0).abs() - (s / 2.0 - m - r);
                    let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
                    if d > 0.0 { continue; }
                    let t = y / s;
                    let mut col = (247.0 - 40.0 * t, 112.0 - 62.0 * t, 32.0 - 4.0 * t);
                    // pulse line
                    let mut best = f32::MAX;
                    for w in pts.windows(2) {
                        let (ax, ay, bx, by) = (w[0].0 * s, w[0].1 * s, w[1].0 * s, w[1].1 * s);
                        let (vx, vy) = (bx - ax, by - ay);
                        let k = (((x - ax) * vx + (y - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                        let (dx, dy) = (x - ax - k * vx, y - ay - k * vy);
                        best = best.min((dx * dx + dy * dy).sqrt());
                    }
                    if best <= th / 2.0 { col = (255.0, 255.0, 255.0); }
                    cr += col.0; cg += col.1; cb += col.2; ca += 1.0;
                }
            }
            let i = ((py * size + px) * 4) as usize;
            if ca > 0.0 {
                out[i] = (cr / ca) as u8;
                out[i + 1] = (cg / ca) as u8;
                out[i + 2] = (cb / ca) as u8;
                out[i + 3] = (ca / (ss * ss) as f32 * 255.0) as u8;
            }
        }
    }
    out
}
