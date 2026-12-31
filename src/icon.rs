// Процедурная генерация иконки. Без внешних зависимостей:
// файл используется и приложением (src/main.rs), и сборщиком (build.rs).

pub const DEFAULT_ACCENT: [u8; 3] = [112, 100, 240];

pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if !s.is_ascii() {
        return None;
    }
    let b = |t: &str| u8::from_str_radix(t, 16).ok();
    match s.len() {
        3 => Some([b(&s[0..1])? * 17, b(&s[1..2])? * 17, b(&s[2..3])? * 17]),
        6 | 8 => Some([b(&s[0..2])?, b(&s[2..4])?, b(&s[4..6])?]),
        _ => None,
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    [l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2])]
}

pub fn lighten(c: [u8; 3], t: f32) -> [u8; 3] {
    mix(c, [255, 255, 255], t)
}

/// RGBA size×size: круг + три иглы + ядро, со сглаживанием.
pub fn icon_rgba(size: u32, acc: [u8; 3]) -> Vec<u8> {
    const SS: u32 = 3;
    let circle = [acc[0], acc[1], acc[2], 255u8];
    let n = lighten(acc, 0.45);
    let needle = [n[0], n[1], n[2], 255];
    let c = lighten(acc, 0.75);
    let core = [c[0], c[1], c[2], 255];

    let ctr = size as f32 / 2.0;
    let k = size as f32 / 32.0;
    let needles = [-0.6_f32, 0.0, 0.6];
    let mut out = vec![0u8; (size * size * 4) as usize];

    for y in 0..size {
        for x in 0..size {
            let mut sum = [0f32; 4]; // premultiplied RGB + alpha
            for sy in 0..SS {
                for sx in 0..SS {
                    let dx = x as f32 + (sx as f32 + 0.5) / SS as f32 - ctr;
                    let dy = y as f32 + (sy as f32 + 0.5) / SS as f32 - ctr;
                    let dist = (dx * dx + dy * dy).sqrt();

                    let mut col = [0u8; 4];
                    if dist < 13.0 * k {
                        col = circle;
                    }
                    if dist > 3.0 * k && dist < 14.5 * k {
                        let ang = dx.atan2(-dy);
                        for na in needles {
                            if (ang - na).abs() < 0.07 {
                                col = needle;
                            }
                        }
                    }
                    if dist < 3.0 * k {
                        col = core;
                    }

                    let a = col[3] as f32 / 255.0;
                    sum[0] += col[0] as f32 * a;
                    sum[1] += col[1] as f32 * a;
                    sum[2] += col[2] as f32 * a;
                    sum[3] += col[3] as f32;
                }
            }
            let idx = ((y * size + x) * 4) as usize;
            let a = sum[3] / (SS * SS) as f32;
            if sum[3] > 0.0 {
                out[idx] = (sum[0] / sum[3] * 255.0).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = (sum[1] / sum[3] * 255.0).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = (sum[2] / sum[3] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            out[idx + 3] = a.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}