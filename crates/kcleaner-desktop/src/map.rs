//! The page with the map of a disk. The engine is in `kcleaner-disk`.

use crate::{AppWindow, FileRow, MapPage, Question, State, ask, file_row, human, job, model, name_of, recycled, say, selected_text, show_files, show_folder};
use kcleaner_core::{history, win};
use kcleaner_disk::filetypes::{ColorMode, ext_colors, type_stats};
use kcleaner_disk::junk::{JunkHit, Risk, find_junk};
use kcleaner_disk::protect::Guard;
use kcleaner_disk::scan::{ScanProgress, scan};
use kcleaner_disk::search::{Query, now_secs, search};
use kcleaner_disk::tree::{ODD_NAME, Tree};
use kcleaner_disk::treemap::{Rect, SizeMode, Tile, hit, layout_rows};
use kcleaner_disk::{cushion, fsinfo};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// How many rows a list shows.
const SHOWN: usize = 1000;

#[derive(Default)]
pub struct Map {
    tree: Tree,
    /// One for each kind of file in the tree.
    colors: Vec<[u8; 3]>,
    /// The folder that fills the map.
    folder: u32,
    marked: Option<u32>,
    chosen: HashSet<u32>,
    /// What each row of the list is.
    rows: Vec<u32>,
    junk: Vec<JunkHit>,
    tiles: Vec<Tile>,
    /// In logical pixels.
    size: (f32, f32),
    view: i32,
    logical: bool,
}

impl Map {
    fn mode(&self) -> SizeMode {
        if self.logical { SizeMode::Logical } else { SizeMode::OnDisk }
    }

    fn bytes(&self, node: u32) -> u64 {
        self.mode().of(&self.tree, node)
    }

    fn row(&self, index: usize, node: u32) -> FileRow {
        let path = self.tree.path(node);
        let mut row = file_row(index, &path, self.bytes(node), self.chosen.contains(&node));
        if self.tree.is_dir(node) {
            row.detail = format!("{} αρχεία", self.tree.files[node as usize]).into();
        } else {
            row.detail = Default::default();
            row.swatch = color(self.colors[self.tree.ext[node as usize] as usize]);
        }
        row
    }
}

fn color(c: [u8; 3]) -> slint::Color {
    slint::Color::from_rgb_u8(c[0], c[1], c[2])
}

pub fn connect(ui: &AppWindow) {
    on!(ui, on_map_drive, |ui, s, i| {
        if let Some(drive) = win::fixed_drives().into_iter().nth(i as usize) {
            s.folder = drive.root;
            show_folder(ui, s);
            ui.set_page(4);
            start_scan(ui, s);
        }
    });
    on!(ui, MapPage, on_scan, |ui, s| start_scan(ui, s));
    on!(ui, MapPage, on_resized, |ui, s, w, h| {
        if s.map.size != (w, h) {
            s.map.size = (w, h);
            draw(ui, &mut s.map);
        }
    });
    on!(ui, MapPage, on_point, |ui, s, x, y| {
        if let Some(node) = node_at(ui, &s.map, x, y) {
            point(ui, &s.map, node);
        }
    });
    on!(ui, MapPage, on_pick, |ui, s, x, y| {
        s.map.marked = node_at(ui, &s.map, x, y);
        show_mark(ui, &s.map);
    });
    on!(ui, MapPage, on_enter, |ui, s, x, y| {
        let map = &mut s.map;
        // The folder just below this one, on the way to what was clicked.
        let Some(node) = node_at(ui, map, x, y) else { return };
        let below = std::iter::once(node).chain(map.tree.ancestors(node)).find(|n| map.tree.parent[*n as usize] == map.folder);
        if let Some(folder) = below.filter(|n| map.tree.is_dir(*n)) {
            enter(ui, map, folder);
        }
    });
    on!(ui, MapPage, on_up, |ui, s| {
        let map = &mut s.map;
        let from = map.folder;
        if from != 0 {
            enter(ui, map, map.tree.parent[from as usize]);
            map.marked = Some(from);
            show_mark(ui, map);
        }
    });
    on!(ui, MapPage, on_switch_size, |ui, s| {
        s.map.logical = !s.map.logical;
        ui.global::<MapPage>().set_on_disk(!s.map.logical);
        draw(ui, &mut s.map);
        show_list(ui, &mut s.map);
    });
    on!(ui, MapPage, on_show_view, |ui, s, view| {
        s.map.view = view;
        show_list(ui, &mut s.map);
    });
    on!(ui, MapPage, on_search, |ui, s| show_list(ui, &mut s.map));
    on!(ui, MapPage, on_toggle, |ui, s, i| {
        let map = &mut s.map;
        let Some(&node) = map.rows.get(i as usize) else { return };
        if !map.chosen.remove(&node) {
            map.chosen.insert(node);
        }
        show_list(ui, map);
    });
    on!(ui, MapPage, on_mark, |ui, s, i| {
        if s.map.view == 1 {
            return; // Kinds of files are not on the map as one thing.
        }
        s.map.marked = s.map.rows.get(i as usize).copied();
        show_mark(ui, &s.map);
    });
    on!(ui, MapPage, on_open, |ui, s, i| {
        let map = &mut s.map;
        let Some(&node) = map.rows.get(i as usize) else { return };
        if map.view == 1 {
            ui.global::<MapPage>().set_query(format!("ext:{}", map.tree.exts[node as usize]).into());
            map.view = 2;
            show_list(ui, map);
        } else if map.view == 0 && map.tree.is_dir(node) {
            enter(ui, map, node);
        } else if let Err(e) = win::reveal(&map.tree.path(node)) {
            ui.set_status(e.into());
        }
    });
    on!(ui, MapPage, on_recycle, |ui, s| ask_recycle(ui, s));
}

fn start_scan(ui: &AppWindow, s: &mut State) {
    let folder = s.folder.clone();
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let (progress, ended) = (ScanProgress::default(), AtomicBool::new(false));
        let tree = std::thread::scope(|scope| {
            let ticker = scope.spawn(|| {
                while !ended.load(Relaxed) {
                    progress.cancel.store(cancel.load(Relaxed), Relaxed);
                    say(ui, format!("Σάρωση… {} αρχεία, {}", progress.files.load(Relaxed), human(progress.bytes.load(Relaxed))));
                    std::thread::park_timeout(Duration::from_millis(200));
                }
            });
            let tree = scan(&folder, &progress);
            ended.store(true, Relaxed);
            ticker.thread().unpark();
            tree
        });
        let colors = ext_colors(&tree, ColorMode::Extension);
        let junk = find_junk(&tree, 0);
        (tree, colors, junk, progress.errors.load(Relaxed), cancel.load(Relaxed))
    };
    job(ui, s, "Σάρωση…", work, |ui, s, (tree, colors, junk, errors, stopped)| {
        let mut status = if stopped { "Η σάρωση σταμάτησε στη μέση, ο χάρτης δεν είναι πλήρης." } else { "Η σάρωση τελείωσε." }.to_string();
        if errors > 0 {
            status += &format!(" {errors} φάκελοι δεν διαβάστηκαν.");
        }
        ui.set_status(status.into());
        let (size, view, logical) = (s.map.size, s.map.view, s.map.logical);
        s.map = Map { tree, colors, junk, size, view, logical, ..Default::default() };
        ui.global::<MapPage>().set_scanned(true);
        enter(ui, &mut s.map, 0);
    });
}

fn enter(ui: &AppWindow, map: &mut Map, folder: u32) {
    map.folder = folder;
    map.marked = None;
    draw(ui, map);
    show_list(ui, map);
}

/// Draws the map in the real pixels of the screen.
fn draw(ui: &AppWindow, map: &mut Map) {
    let page = ui.global::<MapPage>();
    let scale = ui.window().scale_factor();
    let (w, h) = ((map.size.0 * scale).round(), (map.size.1 * scale).round());
    if map.tree.is_empty() || w < 1.0 || h < 1.0 {
        return;
    }
    let look = &cushion::CLASSIC;
    map.tiles = layout_rows(&map.tree, map.folder, Rect::new(0.0, 0.0, w, h), map.mode(), look.height, look.scale);
    let gray = cushion::rank_color(usize::MAX);
    let color = |t: &Tile| if t.dir { gray } else { map.colors[map.tree.ext[t.node as usize] as usize] };
    let pixels = cushion::render(&map.tiles, w as usize, h as usize, [27, 34, 39], look, color);
    page.set_picture(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&pixels, w as u32, h as u32)));
    page.set_can_go_up(map.folder != 0);
    let place = map.tree.path(map.folder).display().to_string();
    page.set_place(format!("{place}  ·  {}  ·  {} αρχεία", human(map.bytes(map.folder)), map.tree.files[map.folder as usize]).into());
    show_mark(ui, map);
}

fn node_at(ui: &AppWindow, map: &Map, x: f32, y: f32) -> Option<u32> {
    let scale = ui.window().scale_factor();
    hit(&map.tiles, x * scale, y * scale).map(|t| t.node)
}

fn point(ui: &AppWindow, map: &Map, node: u32) {
    ui.global::<MapPage>().set_pointed(format!("{}  ·  {}", human(map.bytes(node)), map.tree.path(node).display()).into());
}

fn show_mark(ui: &AppWindow, map: &Map) {
    let page = ui.global::<MapPage>();
    let scale = ui.window().scale_factor();
    let tile = map.marked.and_then(|n| map.tiles.iter().find(|t| t.node == n));
    let rect = tile.map(|t| t.rect).unwrap_or_default();
    page.set_mark_x(rect.x / scale);
    page.set_mark_y(rect.y / scale);
    page.set_mark_width(rect.w / scale);
    page.set_mark_height(rect.h / scale);
    match map.marked {
        Some(node) => point(ui, map, node),
        None => page.set_pointed("".into()),
    }
}

fn show_list(ui: &AppWindow, map: &mut Map) {
    let page = ui.global::<MapPage>();
    page.set_view(map.view);
    if map.tree.is_empty() {
        page.set_hint("Κάνε πρώτα μια σάρωση.".into());
        return;
    }
    let mut hint = "Ο φάκελος είναι άδειος.".to_string();
    let rows: Vec<FileRow> = match map.view {
        // Kinds of files. Here a row is the number of an extension.
        1 => {
            let mut stats = type_stats(&map.tree, map.folder, map.mode());
            stats.truncate(SHOWN);
            map.rows = stats.iter().map(|t| t.ext as u32).collect();
            let row = |(i, t): (usize, &kcleaner_disk::filetypes::ExtStat)| {
                let ext = &map.tree.exts[t.ext as usize];
                let name = fsinfo::type_name(ext).unwrap_or_default();
                FileRow {
                    index: i as i32,
                    title: if ext.is_empty() { "Χωρίς κατάληξη".into() } else { format!(".{ext}").into() },
                    detail: format!("{} αρχεία  {name}", t.count).into(),
                    amount: human(t.bytes).into(),
                    swatch: color(map.colors[t.ext as usize]),
                    ..Default::default()
                }
            };
            stats.iter().enumerate().map(row).collect()
        }
        2 => {
            map.rows.clear();
            hint = "Για παράδειγμα >1g για πάνω από 1 GB, older:365 για αρχεία που έχουν να αλλάξουν ένα χρόνο, ext:mp4, *.iso, dir: για φακέλους.".into();
            match Query::parse(&page.get_query()) {
                Ok(query) if !query.is_empty() => {
                    map.rows = search(&map.tree, map.folder, &query, now_secs(), map.mode(), SHOWN);
                    hint = "Δεν βρέθηκε τίποτα.".into();
                }
                Ok(_) => {}
                Err(e) => hint = format!("Δεν κατάλαβα την αναζήτηση: {e}"),
            }
            let row = |(i, &n): (usize, &u32)| FileRow { detail: folder_of(&map.tree.path(n)).into(), ..map.row(i, n) };
            map.rows.iter().enumerate().map(row).collect()
        }
        3 => {
            hint = "Δεν βρέθηκαν γνωστά περιττά αρχεία εδώ.".into();
            let here: Vec<&JunkHit> = map.junk.iter().filter(|j| !map.tree.is_gone(j.node) && map.tree.is_ancestor_or_self(map.folder, j.node)).collect();
            map.rows = here.iter().map(|j| j.node).collect();
            let row = |(i, j): (usize, &&JunkHit)| {
                let look = if j.rule.risk == Risk::CheckFirst { "ΕΛΕΓΞΕ ΠΡΩΤΑ. " } else { "" };
                let path = map.tree.path(j.node);
                FileRow { title: path.display().to_string().into(), detail: format!("{look}{}", j.rule.el).into(), ..map.row(i, j.node) }
            };
            here.iter().enumerate().map(row).collect()
        }
        _ => {
            let mut nodes: Vec<u32> = map.tree.live_children(map.folder).collect();
            nodes.sort_unstable_by_key(|n| std::cmp::Reverse(map.bytes(*n)));
            nodes.truncate(SHOWN);
            map.rows = nodes;
            map.rows.iter().enumerate().map(|(i, n)| map.row(i, *n)).collect()
        }
    };
    page.set_hint(hint.into());
    if let Some(new) = show_files(page.get_rows(), rows) {
        page.set_rows(new);
    }
    page.set_chosen(selected_text(topmost(map).iter().map(|n| map.bytes(*n))));
}

fn folder_of(path: &Path) -> String {
    path.parent().map(|p| p.display().to_string()).unwrap_or_default()
}

/// What is chosen, without what is inside another chosen folder.
fn topmost(map: &Map) -> Vec<u32> {
    let live = |n: &u32| !map.tree.is_gone(*n) && !map.tree.ancestors(*n).any(|a| map.chosen.contains(&a));
    let mut nodes: Vec<u32> = map.chosen.iter().copied().filter(live).collect();
    nodes.sort_unstable_by_key(|n| std::cmp::Reverse(map.bytes(*n)));
    nodes
}

/// One thing to send to the Recycle Bin.
pub struct Doomed {
    node: u32,
    path: PathBuf,
    bytes: u64,
    /// Size and time at the scan; only for files.
    seen: Option<(u64, i64)>,
}

fn ask_recycle(ui: &AppWindow, s: &mut State) {
    let map = &s.map;
    let mut guard = Guard::default();
    let (mut doomed, mut refused) = (Vec::new(), Vec::new());
    for chosen in topmost(map) {
        // Of folders such as Temp only the contents go: programs expect to find the folder.
        let junk = map.junk.iter().find(|j| j.node == chosen);
        for node in junk.map_or_else(|| vec![chosen], |j| j.targets(&map.tree)) {
            let path = map.tree.path(node);
            let odd = std::iter::once(node).chain(map.tree.ancestors(node)).any(|n| map.tree.has(n, ODD_NAME));
            if odd || guard.protects(&path) {
                refused.push(path.display().to_string());
                continue;
            }
            let i = node as usize;
            let seen = (!map.tree.is_dir(node)).then(|| (map.tree.size[i], map.tree.mtime[i]));
            doomed.push(Doomed { node, path, bytes: map.bytes(node), seen });
        }
    }
    let mut lines = Vec::new();
    if let Some(first) = refused.first() {
        lines.push(format!("Δεν θα πειραχτούν όσα ανήκουν στα Windows ή σε προγράμματα ({}): {first}", refused.len()));
    }
    if doomed.is_empty() {
        ui.set_status(lines.join(" ").into());
        return;
    }
    const NAMED: usize = 8;
    lines.extend(doomed.iter().take(NAMED).map(|d| format!("{}  ({})", d.path.display(), human(d.bytes))));
    if doomed.len() > NAMED {
        lines.push(format!("και {} ακόμα", doomed.len() - NAMED));
    }
    let title = format!("Να πάνε {} στον Κάδο Ανακύκλωσης;", human(doomed.iter().map(|d| d.bytes).sum()));
    ask(ui, s, Question::RecycleFromMap(doomed), &title, &lines.join("\n"), "Στον Κάδο");
}

pub fn recycle(ui: &AppWindow, s: &mut State, doomed: Vec<Doomed>) {
    let bases = s.bases.clone();
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let (mut gone, mut problems) = (Vec::new(), Vec::new());
        for d in doomed {
            if cancel.load(Relaxed) {
                break;
            }
            say(ui, format!("Στον Κάδο: {}", d.path.display()));
            let now = std::fs::symlink_metadata(&d.path).ok().map(|m| (m.len(), fsinfo::mtime_secs(&m)));
            let result = match d.seen {
                Some(seen) if now != Some(seen) => Err("άλλαξε μετά τη σάρωση".to_string()),
                _ => win::recycle(&d.path),
            };
            match result {
                Ok(()) => {
                    history::record(&bases, "Στον Κάδο", d.bytes, &d.path.display().to_string());
                    gone.push(d.node);
                }
                Err(e) => problems.push(format!("{}: {e}", name_of(&d.path))),
            }
        }
        (gone, problems)
    };
    job(ui, s, "Στον Κάδο…", work, |ui, s, (gone, problems)| {
        recycled(ui, gone.len(), &problems);
        let map = &mut s.map;
        for node in gone {
            map.tree.remove(node);
        }
        map.chosen.clear();
        ui.global::<MapPage>().set_rows(model(Vec::new()));
        draw(ui, map);
        show_list(ui, map);
    });
}
