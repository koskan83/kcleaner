// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! Squarified treemap layout (Bruls, Huizing & van Wijk, 2000).

use crate::tree::{DELETED, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum SizeMode {
    #[default]
    Logical,
    OnDisk,
}

impl SizeMode {
    pub fn of(self, t: &Tree, i: u32) -> u64 {
        match self {
            SizeMode::Logical => t.size[i as usize],
            SizeMode::OnDisk => t.alloc[i as usize],
        }
    }
}

/// How the treemap is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TreemapStyle {
    /// WinDirStat look: rows layout with cushion shading, no frames.
    #[default]
    Classic,
    /// Flat tiles with folder frames and name headers.
    Framed,
}

/// Axis-aligned rectangle: x, y, width, height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn area(&self) -> f32 {
        self.w * self.h
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Tile {
    pub rect: Rect,
    pub node: u32,
    pub depth: u16,
    pub dir: bool,
    /// Height of the label strip at the top of a folder tile (0 = none).
    pub header: f32,
    /// Paint this tile (files; folders whose contents are too small to show).
    pub fill: bool,
    /// Cushion surface coefficients (x², y², x, y) for shading.
    pub surface: [f32; 4],
}

pub const HEADER_PX: f32 = 15.0;

/// Lay out the subtree of `root` inside `bounds`. Tiles are returned parents
/// first, so drawing them in order paints children over their folder.
pub fn layout(t: &Tree, root: u32, bounds: Rect, min_px: f32, mode: SizeMode) -> Vec<Tile> {
    let mut out = Vec::new();
    if t.is_empty() || mode.of(t, root) == 0 || bounds.w < 1.0 || bounds.h < 1.0 {
        return out;
    }
    place(t, root, bounds, 0, min_px.max(0.5), mode, &mut out);
    out
}

fn place(t: &Tree, node: u32, r: Rect, depth: u16, min_px: f32, mode: SizeMode, out: &mut Vec<Tile>) {
    let is_dir = t.is_dir(node);
    let header = if is_dir && depth > 0 && r.w >= 60.0 && r.h >= 40.0 { HEADER_PX } else { 0.0 };
    out.push(Tile { rect: r, node, depth, dir: is_dir, header, fill: !is_dir, surface: [0.0; 4] });
    if !is_dir {
        return;
    }
    // Inner area for children: 1 px frame (folders other than the root) plus header.
    let pad = if depth > 0 { 1.0 } else { 0.0 };
    let inner = Rect::new(r.x + pad, r.y + pad + header, r.w - 2.0 * pad, r.h - 2.0 * pad - header);
    if inner.w < min_px || inner.h < min_px {
        return;
    }
    let mut kids: Vec<(u32, f64)> = t
        .children(node)
        .filter(|&c| t.flags[c as usize] & DELETED == 0)
        .map(|c| (c, mode.of(t, c) as f64))
        .filter(|&(_, s)| s > 0.0)
        .collect();
    if kids.is_empty() {
        return;
    }
    kids.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    for (c, cr) in squarify(&kids, inner) {
        if cr.w < min_px || cr.h < min_px {
            continue;
        }
        place(t, c, cr, depth + 1, min_px, mode, out);
    }
}

/// WinDirStat-style layout ("rows", as in KDirStat): children sorted largest
/// first fill rows from the top-left; no frames or headers; each tile carries
/// cushion coefficients built up from its ancestors' ridges.
pub fn layout_rows(t: &Tree, root: u32, bounds: Rect, mode: SizeMode, height: f32, scale: f32) -> Vec<Tile> {
    let mut out = Vec::new();
    if t.is_empty() || mode.of(t, root) == 0 || bounds.w < 1.0 || bounds.h < 1.0 {
        return out;
    }
    place_rows(t, root, bounds, [0.0; 4], height, scale, 0, mode, &mut out);
    out
}

#[allow(clippy::too_many_arguments)]
fn place_rows(t: &Tree, node: u32, r: Rect, surface: [f32; 4], h: f32, scale: f32, depth: u16, mode: SizeMode, out: &mut Vec<Tile>) {
    let is_dir = t.is_dir(node);
    let idx = out.len();
    out.push(Tile { rect: r, node, depth, dir: is_dir, header: 0.0, fill: !is_dir, surface });
    if !is_dir {
        return;
    }
    let mut kids: Vec<(u32, f64)> = t
        .children(node)
        .filter(|&c| t.flags[c as usize] & DELETED == 0)
        .map(|c| (c, mode.of(t, c) as f64))
        .filter(|&(_, s)| s > 0.0)
        .collect();
    if kids.is_empty() {
        out[idx].fill = true;
        return;
    }
    kids.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    let ch = h * scale;
    let mut culled = false;
    for (c, cr) in arrange_rows(&kids, r) {
        // Too thin to cover a pixel: leave it to the parent's fill.
        if cr.w < 0.75 || cr.h < 0.75 || cr.area() < 1.0 {
            culled = true;
            continue;
        }
        let mut s = surface;
        add_ridge(&cr, &mut s, ch);
        place_rows(t, c, cr, s, ch, scale, depth + 1, mode, out);
    }
    if culled {
        out[idx].fill = true;
    }
}

/// Add a cushion ridge over rectangle `r` with height `h` (van Wijk & van de Wetering).
pub fn add_ridge(r: &Rect, s: &mut [f32; 4], h: f32) {
    let h4 = 4.0 * h;
    if r.w > 0.0 {
        let wf = h4 / r.w;
        s[2] += wf * (2.0 * r.x + r.w);
        s[0] -= wf;
    }
    if r.h > 0.0 {
        let hf = h4 / r.h;
        s[3] += hf * (2.0 * r.y + r.h);
        s[1] -= hf;
    }
}

/// KDirStat/WinDirStat "rows": fill strips along the longer side, adding the
/// next child while it would not become too thin (width/height < 0.4).
pub fn arrange_rows(items: &[(u32, f64)], r: Rect) -> Vec<(u32, Rect)> {
    let mut out = Vec::with_capacity(items.len());
    let total: f64 = items.iter().map(|i| i.1).sum();
    if total <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
        return out;
    }
    let horizontal = r.w >= r.h;
    let (long, short) = if horizontal { (r.w as f64, r.h as f64) } else { (r.h as f64, r.w as f64) };
    let norm = long / short;
    let mut i = 0;
    let mut offset = 0.0f64;
    while i < items.len() {
        let mut row = 0.0;
        let mut j = i;
        while j < items.len() {
            let w = items[j].1;
            let rw = row + w;
            let frac = rw / total;
            let child_w = (w / total) * norm / frac;
            if j > i && child_w / frac < 0.4 {
                break;
            }
            row = rw;
            j += 1;
        }
        let last_row = j >= items.len();
        let thickness = if last_row { short - offset } else { row / total * short };
        let mut along = 0.0f64;
        for (k, item) in items[i..j].iter().enumerate() {
            let ext = if i + k + 1 == j { long - along } else { item.1 / row * long };
            let rect = if horizontal {
                Rect::new((r.x as f64 + along) as f32, (r.y as f64 + offset) as f32, ext as f32, thickness as f32)
            } else {
                Rect::new((r.x as f64 + offset) as f32, (r.y as f64 + along) as f32, thickness as f32, ext as f32)
            };
            out.push((item.0, rect));
            along += ext;
        }
        offset += thickness;
        i = j;
    }
    out
}

/// Split `r` among `items` (sorted largest first) so each area is
/// proportional to its weight and the rectangles are close to square.
pub fn squarify(items: &[(u32, f64)], r: Rect) -> Vec<(u32, Rect)> {
    let mut out = Vec::with_capacity(items.len());
    let total: f64 = items.iter().map(|i| i.1).sum();
    if total <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
        return out;
    }
    let scale = (r.w as f64 * r.h as f64) / total;
    let (mut x, mut y, mut w, mut h) = (r.x as f64, r.y as f64, r.w as f64, r.h as f64);
    let mut i = 0;
    while i < items.len() {
        let side = w.min(h);
        // Grow the row while the worst aspect ratio does not get worse.
        let mut j = i + 1;
        let mut row_sum = items[i].1 * scale;
        let mut best = worst(items[i].1 * scale, items[i].1 * scale, row_sum, side);
        while j < items.len() {
            let a = items[j].1 * scale;
            let s = row_sum + a;
            let wr = worst(items[i].1 * scale, a, s, side);
            if wr > best {
                break;
            }
            best = wr;
            row_sum = s;
            j += 1;
        }
        // Lay the row along the shorter side.
        let thickness = if side > 0.0 { row_sum / side } else { 0.0 };
        let mut offset = 0.0;
        for item in &items[i..j] {
            let len = if thickness > 0.0 { item.1 * scale / thickness } else { 0.0 };
            let rect = if w >= h {
                // Row is a column on the left.
                Rect::new(x as f32, (y + offset) as f32, thickness as f32, len as f32)
            } else {
                Rect::new((x + offset) as f32, y as f32, len as f32, thickness as f32)
            };
            out.push((item.0, rect));
            offset += len;
        }
        if w >= h {
            x += thickness;
            w -= thickness;
        } else {
            y += thickness;
            h -= thickness;
        }
        i = j;
    }
    out
}

/// Worst aspect ratio of a row with largest area `max`, smallest `min`, total `sum`.
fn worst(max: f64, min: f64, sum: f64, side: f64) -> f64 {
    if sum <= 0.0 || min <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = sum * sum;
    let w2 = side * side;
    (w2 * max / s2).max(s2 / (w2 * min))
}

/// Topmost tile under a point (children are later in the list).
pub fn hit(tiles: &[Tile], x: f32, y: f32) -> Option<&Tile> {
    tiles.iter().rev().find(|t| t.rect.contains(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::{find, sample};

    fn items(sizes: &[f64]) -> Vec<(u32, f64)> {
        sizes.iter().enumerate().map(|(i, &s)| (i as u32, s)).collect()
    }

    #[test]
    fn areas_proportional() {
        let it = items(&[6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0]);
        let r = Rect::new(0.0, 0.0, 600.0, 400.0);
        let out = squarify(&it, r);
        assert_eq!(out.len(), it.len());
        let total: f64 = it.iter().map(|i| i.1).sum();
        for (id, rect) in &out {
            let want = it[*id as usize].1 / total * 240_000.0;
            assert!((rect.area() as f64 - want).abs() < 1.0, "item {id}: {} vs {want}", rect.area());
        }
    }

    #[test]
    fn tiles_inside_bounds() {
        let it = items(&[50.0, 20.0, 10.0, 9.0, 5.0, 3.0, 2.0, 1.0]);
        let r = Rect::new(10.0, 20.0, 300.0, 100.0);
        for (_, q) in squarify(&it, r) {
            assert!(q.x >= r.x - 0.01 && q.y >= r.y - 0.01);
            assert!(q.x + q.w <= r.x + r.w + 0.01 && q.y + q.h <= r.y + r.h + 0.01);
        }
    }

    #[test]
    fn no_overlap_siblings() {
        let it = items(&[30.0, 20.0, 20.0, 10.0, 8.0, 7.0, 5.0]);
        let out = squarify(&it, Rect::new(0.0, 0.0, 500.0, 300.0));
        for (a, ra) in &out {
            for (b, rb) in &out {
                if a >= b {
                    continue;
                }
                let ox = (ra.x + ra.w).min(rb.x + rb.w) - ra.x.max(rb.x);
                let oy = (ra.y + ra.h).min(rb.y + rb.h) - ra.y.max(rb.y);
                assert!(ox <= 0.01 || oy <= 0.01, "{a} and {b} overlap");
            }
        }
    }

    #[test]
    fn aspect_ratios_reasonable() {
        let it = items(&[1.0; 16]);
        for (_, q) in squarify(&it, Rect::new(0.0, 0.0, 400.0, 400.0)) {
            let ar = (q.w / q.h).max(q.h / q.w);
            assert!(ar < 2.0, "aspect {ar}");
        }
    }

    #[test]
    fn rows_areas_proportional_and_inside() {
        let it = items(&[40.0, 20.0, 15.0, 10.0, 8.0, 4.0, 2.0, 1.0]);
        for r in [Rect::new(0.0, 0.0, 600.0, 300.0), Rect::new(5.0, 7.0, 200.0, 500.0)] {
            let out = arrange_rows(&it, r);
            assert_eq!(out.len(), it.len());
            let total: f64 = it.iter().map(|i| i.1).sum();
            let area = (r.w * r.h) as f64;
            for (id, q) in &out {
                let want = it[*id as usize].1 / total * area;
                assert!((q.area() as f64 - want).abs() < want * 0.01 + 1.0, "item {id}: {} vs {want}", q.area());
                assert!(q.x >= r.x - 0.01 && q.y >= r.y - 0.01);
                assert!(q.x + q.w <= r.x + r.w + 0.01 && q.y + q.h <= r.y + r.h + 0.01);
            }
            // Largest item starts at the top-left corner.
            assert_eq!(out[0].0, 0);
            assert!((out[0].1.x - r.x).abs() < 0.01 && (out[0].1.y - r.y).abs() < 0.01);
        }
    }

    #[test]
    fn rows_layout_hits_files_and_ridges_accumulate() {
        let t = sample();
        let tiles = layout_rows(&t, 0, Rect::new(0.0, 0.0, 800.0, 600.0), SizeMode::Logical, 0.38, 0.91);
        let iso = find(&t, "top.iso");
        let tile = tiles.iter().find(|x| x.node == iso).unwrap();
        assert!(tile.fill);
        assert!((tile.rect.area() / 480_000.0 - 5000.0 / 6110.0).abs() < 0.01);
        // A file inside a folder has two ridges (folder + file), so a steeper surface.
        let y = tiles.iter().find(|x| x.node == find(&t, "y.mp4")).unwrap();
        let a = tiles.iter().find(|x| x.node == find(&t, "a")).unwrap();
        assert!(y.surface[0] < a.surface[0] || y.surface[1] < a.surface[1]);
        assert!(!a.fill, "folder with drawable children is not painted itself");
    }

    #[test]
    fn zero_size_root_no_tiles() {
        let t = sample();
        let b = find(&t, "b"); // empty folder
        assert!(layout(&t, b, Rect::new(0.0, 0.0, 100.0, 100.0), 2.0, SizeMode::Logical).is_empty());
        assert!(layout(&t, 0, Rect::new(0.0, 0.0, 0.0, 100.0), 2.0, SizeMode::Logical).is_empty());
    }

    #[test]
    fn layout_covers_files_and_hits() {
        let t = sample();
        let tiles = layout(&t, 0, Rect::new(0.0, 0.0, 800.0, 600.0), 1.0, SizeMode::Logical);
        assert_eq!(tiles[0].node, 0);
        let iso = find(&t, "top.iso");
        let tile = tiles.iter().find(|x| x.node == iso).unwrap();
        // 5000 of 6110 bytes.
        assert!((tile.rect.area() / 480_000.0 - 5000.0 / 6110.0).abs() < 0.01);
        let (cx, cy) = (tile.rect.x + tile.rect.w / 2.0, tile.rect.y + tile.rect.h / 2.0);
        assert_eq!(hit(&tiles, cx, cy).unwrap().node, iso);
    }
}
