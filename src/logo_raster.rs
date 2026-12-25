// Растровый логотип Xenon Helper: шестиугольник одного синего цвета с вырезанной буквой X.
// Подключается и в приложение (значок окна), и в build.rs (значок .exe), поэтому без зависимостей.

/// Цвет знака (RGB).
pub const LOGO_RGB: [u8; 3] = [0x2F, 0x80, 0xED];

/// Покрытие точки (px, py) в координатах от центра, радиус шестиугольника r: (шестиугольник, буква X).
fn logo_hit(px: f32, py: f32, r: f32) -> (bool, bool) {
    let (ax, ay) = (px.abs(), py.abs());
    let h = r * 0.866_025_4;
    let hex = ax <= h && ax * 0.5 + ay * 0.866_025_4 <= h;
    let k = r * 0.38; // половина размера буквы
    let half = r * 0.105; // половина толщины штриха
    let d1 = (px - py).abs() * std::f32::consts::FRAC_1_SQRT_2;
    let d2 = (px + py).abs() * std::f32::consts::FRAC_1_SQRT_2;
    let x = hex && (d1 <= half || d2 <= half) && ax <= k && ay <= k;
    (hex, x)
}

/// RGBA n×n, сглаживание 6×6 выборок на пиксель. Буква X прозрачная, чтобы знак работал на любом фоне.
pub fn render_logo(n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * n * 4];
    let c = n as f32 / 2.0;
    let r = c - (n as f32 / 64.0).max(0.5);
    let ss = 6usize;
    for y in 0..n {
        for x in 0..n {
            let mut cover = 0u32;
            for sy in 0..ss {
                for sx in 0..ss {
                    let px = x as f32 + (sx as f32 + 0.5) / ss as f32 - c;
                    let py = y as f32 + (sy as f32 + 0.5) / ss as f32 - c;
                    let (hex, cut) = logo_hit(px, py, r);
                    if hex && !cut {
                        cover += 1;
                    }
                }
            }
            let i = (y * n + x) * 4;
            out[i..i + 3].copy_from_slice(&LOGO_RGB);
            out[i + 3] = ((cover as f32 / (ss * ss) as f32) * 255.0).round() as u8;
        }
    }
    out
}
