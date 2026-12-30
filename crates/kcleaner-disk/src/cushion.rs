// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! WinDirStat-style cushion shading and colours.
//!
//! Each file tile is shaded per pixel from the quadratic "cushion" surface
//! built in [`crate::treemap::layout_rows`], lit from the top-left
//! (van Wijk & van de Wetering, 1999). Default values match WinDirStat's
//! "Classic" treemap: brightness 0.88, height 0.38, scale 0.91, ambient 0.13.

use rayon::prelude::*;

use crate::treemap::Tile;

#[derive(Debug, Clone, Copy)]
pub struct Params {
    pub brightness: f32,
    pub height: f32,
    pub scale: f32,
    pub ambient: f32,
    pub light: [f32; 2],
}

pub const CLASSIC: Params = Params { brightness: 0.88, height: 0.38, scale: 0.91, ambient: 0.13, light: [-1.0, -1.0] };

/// Brightness every palette colour is normalised to.
pub const PALETTE_BRIGHTNESS: f32 = 0.6;

/// WinDirStat's default treemap colours, in rank order (biggest extension first).
pub const PALETTE: [[u8; 3]; 18] = [
    [0, 0, 255],
    [255, 0, 0],
    [0, 255, 0],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
    [255, 170, 0],
    [0, 85, 255],
    [255, 0, 85],
    [85, 255, 0],
    [170, 0, 255],
    [0, 255, 85],
    [255, 0, 170],
    [0, 170, 255],
    [255, 85, 0],
    [0, 255, 170],
    [85, 0, 255],
    [255, 255, 255],
];

/// Spread any channel above 255 onto the other two (keeps the overall brightness).
pub fn normalize(c: [i32; 3]) -> [u8; 3] {
    let mut c = c;
    let first = if c[0] > 255 { Some(0) } else if c[1] > 255 { Some(1) } else if c[2] > 255 { Some(2) } else { None };
    if let Some(f) = first {
        let (s, t) = match f {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let h = (c[f] - 255) / 2;
        c[f] = 255;
        c[s] += h;
        c[t] += h;
        if c[s] > 255 {
            let h2 = c[s] - 255;
            c[s] = 255;
            c[t] += h2;
        } else if c[t] > 255 {
            let h2 = c[t] - 255;
            c[t] = 255;
            c[s] += h2;
        }
    }
    [c[0].clamp(0, 255) as u8, c[1].clamp(0, 255) as u8, c[2].clamp(0, 255) as u8]
}

/// Scale a colour so that its average channel equals `brightness` (0..1).
pub fn make_bright(c: [u8; 3], brightness: f32) -> [u8; 3] {
    let (r, g, b) = (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
    let sum = r + g + b;
    if sum <= 0.0 {
        let v = (brightness * 255.0) as i32;
        return normalize([v, v, v]);
    }
    let f = 3.0 * brightness / sum;
    normalize([(r * f * 255.0) as i32, (g * f * 255.0) as i32, (b * f * 255.0) as i32])
}

/// Palette colour for the extension of rank `rank` (0 = biggest). Extensions
/// past the palette get the last colour (grey after normalisation), as in WinDirStat.
pub fn rank_color(rank: usize) -> [u8; 3] {
    make_bright(PALETTE[rank.min(PALETTE.len() - 1)], PALETTE_BRIGHTNESS)
}

/// The colour a flat (unshaded) tile shows, for legends and the framed style:
/// roughly the average tone of a cushion (its lit centre is brighter).
pub fn flat_color(c: [u8; 3], p: &Params) -> [u8; 3] {
    let k = p.brightness / PALETTE_BRIGHTNESS * 0.72;
    normalize([(c[0] as f32 * k) as i32, (c[1] as f32 * k) as i32, (c[2] as f32 * k) as i32])
}

/// Render the tiles into an RGBA image of `w`×`h` pixels. Tiles must be in
/// layout order (parents before children); `color` returns the palette colour
/// of a tile (already at [`PALETTE_BRIGHTNESS`]).
pub fn render<F>(tiles: &[Tile], w: usize, h: usize, bg: [u8; 3], p: &Params, color: F) -> Vec<u8>
where
    F: Fn(&Tile) -> [u8; 3] + Sync,
{
    let mut img = vec![0u8; w * h * 4];
    for px in img.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
    }
    if w == 0 || h == 0 {
        return img;
    }
    // Light vector (lx, ly, 10), normalised.
    let len = (p.light[0] * p.light[0] + p.light[1] * p.light[1] + 100.0).sqrt();
    let (lx, ly, lz) = (p.light[0] / len, p.light[1] / len, 10.0 / len);
    let ia = p.ambient;
    let is = 1.0 - ia;
    let k = p.brightness / PALETTE_BRIGHTNESS;
    let cushion = p.ambient < 1.0 && p.height > 0.0 && p.scale > 0.0;

    // Work in horizontal bands so rows can be shaded in parallel.
    const BAND: usize = 32;
    let bands = h.div_ceil(BAND);
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); bands];
    for (i, t) in tiles.iter().enumerate() {
        if !t.fill {
            continue;
        }
        let y0 = t.rect.y.round().max(0.0) as usize;
        let y1 = ((t.rect.y + t.rect.h).round().max(0.0) as usize).min(h);
        if y1 <= y0 {
            continue;
        }
        for bucket in buckets.iter_mut().take((y1 - 1) / BAND + 1).skip(y0 / BAND) {
            bucket.push(i as u32);
        }
    }
    img.par_chunks_mut(w * 4 * BAND).enumerate().for_each(|(b, band)| {
        let band_y0 = b * BAND;
        let rows = band.len() / (w * 4);
        for &ti in &buckets[b] {
            let t = &tiles[ti as usize];
            let base = color(t);
            let (x0, x1) = ((t.rect.x.round().max(0.0) as usize).min(w), ((t.rect.x + t.rect.w).round().max(0.0) as usize).min(w));
            let ty0 = t.rect.y.round().max(0.0) as usize;
            let ty1 = ((t.rect.y + t.rect.h).round().max(0.0) as usize).min(h);
            let (r0, r1) = (ty0.max(band_y0), ty1.min(band_y0 + rows));
            let s = &t.surface;
            for y in r0..r1 {
                let row = &mut band[(y - band_y0) * w * 4..(y - band_y0 + 1) * w * 4];
                let py = y as f32 + 0.5;
                let ny = -(2.0 * s[1] * py + s[3]);
                for x in x0..x1 {
                    let shade = if cushion {
                        let px = x as f32 + 0.5;
                        let nx = -(2.0 * s[0] * px + s[2]);
                        let cosa = ((nx * lx + ny * ly + lz) / (nx * nx + ny * ny + 1.0).sqrt()).min(1.0);
                        (is * cosa).max(0.0) + ia
                    } else {
                        1.0
                    } * k;
                    let c = normalize([
                        (base[0] as f32 * shade) as i32,
                        (base[1] as f32 * shade) as i32,
                        (base[2] as f32 * shade) as i32,
                    ]);
                    row[x * 4..x * 4 + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
    });
    img
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treemap::{Rect, add_ridge};

    #[test]
    fn normalize_spreads_overflow() {
        assert_eq!(normalize([100, 100, 100]), [100, 100, 100]);
        // 359 blue → 255 blue and 52 to each of the others.
        assert_eq!(normalize([0, 0, 359]), [52, 52, 255]);
        let c = make_bright([0, 0, 255], PALETTE_BRIGHTNESS);
        let avg = (c[0] as f32 + c[1] as f32 + c[2] as f32) / 3.0 / 255.0;
        assert!((avg - 0.6).abs() < 0.02, "{c:?}");
        assert_eq!(rank_color(99), rank_color(17), "past the palette: last colour");
    }

    #[test]
    fn cushion_is_lit_top_left_and_dark_at_bottom_right() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        let mut s = [0.0; 4];
        add_ridge(&r, &mut s, 0.38 * 0.91);
        let tile = Tile { rect: r, node: 0, depth: 1, dir: false, header: 0.0, fill: true, surface: s };
        let img = render(&[tile], 100, 100, [0, 0, 0], &CLASSIC, |_| [153, 153, 153]);
        let lum = |x: usize, y: usize| img[(y * 100 + x) * 4] as u32;
        assert!(lum(30, 30) > lum(85, 85), "top-left brighter than bottom-right");
        assert!(lum(50, 50) > lum(1, 50) || lum(50, 50) > lum(98, 50), "middle raised above an edge");
        assert!(img.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn unfilled_and_offscreen_tiles_leave_background() {
        let t1 = Tile { rect: Rect::new(0.0, 0.0, 10.0, 10.0), node: 0, depth: 0, dir: true, header: 0.0, fill: false, surface: [0.0; 4] };
        let t2 = Tile { rect: Rect::new(-50.0, 500.0, 10.0, 10.0), node: 1, depth: 1, dir: false, header: 0.0, fill: true, surface: [0.0; 4] };
        let img = render(&[t1, t2], 20, 20, [7, 8, 9], &CLASSIC, |_| [200, 0, 0]);
        assert!(img.as_chunks::<4>().0.iter().all(|p| *p == [7, 8, 9, 255]));
    }
}
