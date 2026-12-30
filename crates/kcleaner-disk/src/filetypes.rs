// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! File-type categories, their colours and per-extension statistics.

use crate::tree::{DELETED, LINK, Tree};
use crate::treemap::SizeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Video,
    Audio,
    Image,
    Archive,
    Document,
    Code,
    Program,
    System,
    DiskImage,
    Other,
}

pub const ALL_CATEGORIES: [Category; 10] = [
    Category::Video,
    Category::Audio,
    Category::Image,
    Category::Archive,
    Category::Document,
    Category::Code,
    Category::Program,
    Category::System,
    Category::DiskImage,
    Category::Other,
];

pub fn category(ext: &str) -> Category {
    use Category::*;
    match ext {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "ts" | "m2ts" | "flv" | "3gp" | "vob" => Video,
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "aiff" | "mid" | "midi" => Audio,
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "heif" | "raw" | "cr2" | "nef" | "arw"
        | "dng" | "psd" | "svg" | "ico" | "avif" | "exr" | "hdr" | "tga" | "dds" | "kra" | "xcf" => Image,
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "cab" | "lz4" | "lzma" | "jar" | "apk" | "nupkg"
        | "whl" | "crate" => Archive,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "txt" | "rtf" | "md" | "epub"
        | "csv" | "html" | "htm" | "xml" | "json" | "yaml" | "yml" | "pub" | "one" => Document,
        "rs" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs" | "java" | "kt" | "py" | "js" | "mjs" | "tsx" | "jsx" | "go"
        | "rb" | "php" | "swift" | "lua" | "sh" | "ps1" | "bat" | "cmd" | "css" | "scss" | "toml" | "ini" | "cfg" | "rlib"
        | "rmeta" | "o" | "obj" | "pdb" | "lib" | "a" | "class" | "pyc" | "d" | "ipynb" | "gguf" | "safetensors" | "bin"
        | "pt" | "onnx" | "ckpt" => Code,
        "exe" | "dll" | "msi" | "msix" | "appx" | "sys" | "so" | "dylib" | "app" | "deb" | "rpm" | "appimage" | "com" | "scr"
        | "ocx" | "node" => Program,
        "log" | "tmp" | "temp" | "bak" | "old" | "dmp" | "etl" | "evtx" | "cache" | "db" | "dat" | "sqlite" | "ldf" | "mdf"
        | "pak" | "regtrans-ms" | "blf" | "cat" | "mui" | "manifest" => System,
        "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "dmg" | "wim" | "esd" | "swp" => DiskImage,
        _ => Other,
    }
}

/// Like `category`, with the size to tell the two meanings of ".ts" apart:
/// TypeScript source is small, an MPEG recording is not.
pub fn category_sized(ext: &str, bytes: u64) -> Category {
    if ext == "ts" && bytes < 2 << 20 { Category::Code } else { category(ext) }
}

impl Category {
    /// Colour-blind-friendly palette (based on Paul Tol's "bright"/"muted"
    /// schemes), as RGB.
    pub fn rgb(self) -> [u8; 3] {
        use Category::*;
        match self {
            Video => [0x44, 0x77, 0xAA],
            Audio => [0x66, 0xCC, 0xEE],
            Image => [0x22, 0x88, 0x33],
            Archive => [0xCC, 0xBB, 0x44],
            Document => [0xEE, 0x66, 0x77],
            Code => [0xAA, 0x33, 0x77],
            Program => [0xEE, 0x99, 0x33],
            System => [0x88, 0x88, 0x88],
            DiskImage => [0x88, 0x22, 0x55],
            Other => [0x99, 0xAA, 0xBB],
        }
    }
}

/// How files are coloured in the treemap and lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ColorMode {
    /// WinDirStat: the extensions with the most bytes get the palette colours in order.
    #[default]
    Extension,
    /// One colour per file category (video, images, …).
    Category,
}

/// Palette colour (at cushion brightness) for every extension id of the tree.
/// Ranks are taken over the whole scan so colours stay the same when zooming.
pub fn ext_colors(t: &Tree, mode: ColorMode) -> Vec<[u8; 3]> {
    let mut out = vec![crate::cushion::rank_color(usize::MAX); t.exts.len().max(1)];
    match mode {
        ColorMode::Extension => {
            for (rank, s) in type_stats(t, 0, SizeMode::Logical).iter().enumerate() {
                out[s.ext as usize] = crate::cushion::rank_color(rank);
            }
        }
        ColorMode::Category => {
            for s in type_stats(t, 0, SizeMode::Logical) {
                let c = category_sized(&t.exts[s.ext as usize], s.average());
                out[s.ext as usize] = crate::cushion::make_bright(c.rgb(), crate::cushion::PALETTE_BRIGHTNESS);
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct ExtStat {
    pub ext: u16,
    pub bytes: u64,
    pub count: u64,
}

impl ExtStat {
    pub fn average(&self) -> u64 {
        self.bytes / self.count.max(1)
    }
}

/// Bytes and file counts per extension under `root`, largest first.
pub fn type_stats(t: &Tree, root: u32, mode: SizeMode) -> Vec<ExtStat> {
    let mut acc = vec![(0u64, 0u64); t.exts.len().max(1)];
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        if t.flags[i as usize] & DELETED != 0 {
            continue;
        }
        if t.is_dir(i) {
            stack.extend(t.children(i));
        } else if !t.has(i, LINK) {
            // Links are not files, just as in the folder totals.
            let e = &mut acc[t.ext[i as usize] as usize];
            e.0 += mode.of(t, i);
            e.1 += 1;
        }
    }
    let mut out: Vec<ExtStat> = acc
        .into_iter()
        .enumerate()
        .filter(|(_, (_, c))| *c > 0)
        .map(|(i, (b, c))| ExtStat { ext: i as u16, bytes: b, count: c })
        .collect();
    out.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes).then(b.count.cmp(&a.count)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::sample;

    #[test]
    fn category_known_exts() {
        assert_eq!(category("mp4"), Category::Video);
        assert_eq!(category("iso"), Category::DiskImage);
        assert_eq!(category("dll"), Category::Program);
        assert_eq!(category("docx"), Category::Document);
        assert_eq!(category("weird"), Category::Other);
        assert_eq!(category(""), Category::Other);
    }

    #[test]
    fn ts_is_code_when_small_and_video_when_big() {
        assert_eq!(category_sized("ts", 4_000), Category::Code);
        assert_eq!(category_sized("ts", 900 << 20), Category::Video);
        assert_eq!(category_sized("mp4", 10), Category::Video);
    }

    #[test]
    fn links_are_not_counted_as_files() {
        let mut t = sample();
        let i = crate::tree::tests::find(&t, "x.txt");
        t.flags[i as usize] |= LINK;
        assert_eq!(type_stats(&t, 0, SizeMode::Logical).iter().map(|x| x.count).sum::<u64>(), 3);
    }

    #[test]
    fn biggest_extension_gets_first_palette_colour() {
        let t = sample();
        let c = ext_colors(&t, ColorMode::Extension);
        let iso = t.exts.iter().position(|e| e == "iso").unwrap();
        let mp4 = t.exts.iter().position(|e| e == "mp4").unwrap();
        assert_eq!(c[iso], crate::cushion::rank_color(0));
        assert_eq!(c[mp4], crate::cushion::rank_color(1));
    }

    #[test]
    fn stats_sorted_and_complete() {
        let t = sample();
        let s = type_stats(&t, 0, SizeMode::Logical);
        assert_eq!(t.exts[s[0].ext as usize], "iso");
        assert_eq!(s.iter().map(|x| x.bytes).sum::<u64>(), t.size[0]);
        assert_eq!(s.iter().map(|x| x.count).sum::<u64>(), 4);
        assert!(s.windows(2).all(|w| w[0].bytes >= w[1].bytes));
    }
}
