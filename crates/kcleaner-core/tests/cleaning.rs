//! Real deletions, only inside temporary folders.

use kcleaner_core::clean::{analyze, analyze_rust_builds, clean, now};
use kcleaner_core::files::{Entry, duplicates, leaves_a_copy, recycle};
use kcleaner_core::rules::{Base, Bases, Rule, Target, builtin};
use kcleaner_core::win;
use std::fs::{self, File, FileTimes};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

static GO: AtomicBool = AtomicBool::new(false);

fn bases(dir: &Path) -> Bases {
    let sub = |n: &str| {
        fs::create_dir_all(dir.join(n)).unwrap();
        dir.join(n)
    };
    Bases { local: sub("local"), roaming: sub("roaming"), home: sub("home"), program_data: sub("pd"), windows: sub("win") }
}

fn rule(path: &str) -> Rule {
    let mut rule = builtin().into_iter().find(|r| r.id == "windows.inetcache").unwrap();
    rule.targets = vec![Target { base: Base::Local, paths: vec![path.into()], files: vec!["*".into()], recursive: true }];
    rule
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn junction(link: &Path, target: &Path) {
    let args = format!("/c mklink /J \"{}\" \"{}\"", link.display(), target.display());
    assert!(Command::new("cmd").raw_arg(args).output().unwrap().status.success());
}

#[test]
fn deletes_only_inside_the_rule() {
    let dir = TempDir::new().unwrap();
    let bases = bases(dir.path());
    write(&bases.local.join("App/a/Cache/x/y/1.bin"), "12345");
    write(&bases.local.join("App/b/Cache/2.bin"), "123");
    write(&bases.local.join("App/a/Settings/keep.txt"), "keep");
    let rule = rule("App/*/Cache");
    let found = analyze(&rule, &bases, now(), &GO);
    assert_eq!((found.count, found.bytes), (2, 8));
    let report = clean(&rule, &found, &GO);
    assert_eq!((report.deleted, report.freed), (2, 8));
    assert!(bases.local.join("App/a/Cache").exists(), "the folder of the rule stays");
    assert!(!bases.local.join("App/a/Cache/x").exists(), "folders that became empty go");
    assert!(bases.local.join("App/a/Settings/keep.txt").exists());
}

#[test]
fn rust_builds_go_and_what_they_made_stays() {
    let dir = TempDir::new().unwrap();
    let bases = bases(dir.path());
    let disk = dir.path().join("disk");
    let tag = "Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cargo.\n";
    let target = disk.join("project/target");
    write(&target.join("CACHEDIR.TAG"), tag);
    write(&target.join(".rustc_info.json"), "{}");
    let go = ["debug/.fingerprint/a", "debug/deps/a.rlib", "debug/a.pdb", "x86_64-pc-windows-msvc/release/.fingerprint/b", "x86_64-pc-windows-msvc/release/build/b/out"];
    let stay = ["debug/a.exe", "debug/bundle/nsis/setup.exe", "debug/Mine/notes.txt", "doc/index.html"];
    go.iter().chain(&stay).for_each(|f| write(&target.join(f), "1"));
    // Not of cargo: another program's cache, and a project whose folder is only called target.
    write(&disk.join("other/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n# created by uv\n");
    write(&disk.join("other/.rustc_info.json"), "{}");
    write(&disk.join("other/debug/.fingerprint/keep"), "1");
    write(&disk.join("plain/target/debug/.fingerprint/keep"), "1");
    write(&disk.join("plain/target/debug/deps/keep"), "1");
    junction(&target.join("debug/examples"), &disk.join("plain"));

    let found = analyze_rust_builds(&[disk.clone()], &bases, &GO);
    assert_eq!(found.count, go.len() as u64, "{:?}", found.items);
    let mut rule = builtin().into_iter().find(|r| r.id == "dev.rust-builds").unwrap();
    assert!(!rule.default && !rule.warning.is_empty());
    // The tests themselves run under cargo.
    rule.processes.clear();
    assert_eq!(clean(&rule, &found, &GO).deleted, go.len() as u64);
    assert!(go.iter().all(|f| !target.join(f).exists()));
    assert!(stay.iter().all(|f| target.join(f).exists()));
    assert!(target.join("CACHEDIR.TAG").exists(), "the next analysis must know the folder");
    assert!(disk.join("plain/target/debug/deps/keep").exists() && disk.join("other/debug/.fingerprint/keep").exists());
}

#[test]
fn read_only_files_go_and_open_files_stay() {
    let dir = TempDir::new().unwrap();
    let bases = bases(dir.path());
    let (locked, read_only) = (bases.local.join("Cache/open"), bases.local.join("Cache/ro"));
    write(&locked, "1");
    write(&read_only, "22");
    let mut permissions = fs::metadata(&read_only).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&read_only, permissions).unwrap();
    let rule = rule("Cache");
    let found = analyze(&rule, &bases, now(), &GO);
    let _open = File::open(&locked).unwrap();
    let report = clean(&rule, &found, &GO);
    assert_eq!((report.deleted, report.in_use), (1, 1));
    assert!(locked.exists() && !read_only.exists());
}

#[test]
fn links_are_never_followed() {
    let dir = TempDir::new().unwrap();
    let bases = bases(dir.path());
    let precious = dir.path().join("precious");
    write(&precious.join("photo.jpg"), "photo");
    write(&bases.local.join("Cache/1"), "1");
    junction(&bases.local.join("Cache/link"), &precious);
    junction(&bases.local.join("LinkedCache"), &precious);
    assert_eq!(analyze(&rule("Cache"), &bases, now(), &GO).count, 1);
    assert_eq!(analyze(&rule("LinkedCache"), &bases, now(), &GO).count, 0);
    clean(&rule("Cache"), &analyze(&rule("Cache"), &bases, now(), &GO), &GO);
    assert!(precious.join("photo.jpg").exists());
}

/// Someone replaces a folder with a link after the analysis, with the same file name, size and time behind it.
#[test]
fn a_link_put_there_after_the_analysis_does_not_work() {
    for swapped in ["Cache/sub", "Cache"] {
        let dir = TempDir::new().unwrap();
        let bases = bases(dir.path());
        let cached = bases.local.join("Cache/sub/f.txt");
        let precious = dir.path().join("precious");
        let copy = precious.join(if swapped == "Cache" { "sub/f.txt" } else { "f.txt" });
        write(&cached, "same");
        write(&copy, "same");
        let time = fs::metadata(&cached).unwrap().modified().unwrap();
        File::options().write(true).open(&copy).unwrap().set_modified(time).unwrap();
        let rule = rule("Cache");
        let found = analyze(&rule, &bases, now(), &GO);
        assert_eq!(found.count, 1);
        fs::rename(bases.local.join(swapped), dir.path().join("moved")).unwrap();
        junction(&bases.local.join(swapped), &precious);
        let report = clean(&rule, &found, &GO);
        assert_eq!((report.deleted, report.skipped), (0, 1), "{swapped}");
        assert!(copy.exists());
    }
}

#[test]
fn a_file_that_changed_after_the_analysis_stays() {
    let dir = TempDir::new().unwrap();
    let bases = bases(dir.path());
    let file = bases.local.join("Cache/f");
    write(&file, "old");
    let found = analyze(&rule("Cache"), &bases, now(), &GO);
    write(&file, "new text");
    assert_eq!(clean(&rule("Cache"), &found, &GO).skipped, 1);
    assert!(file.exists());
}

#[test]
fn age_counts_the_creation_too() {
    let dir = TempDir::new().unwrap();
    let bases = bases(dir.path());
    let file = bases.local.join("Cache/unpacked");
    write(&file, "x");
    let old = SystemTime::now() - Duration::from_secs(400 * 86_400);
    File::options().write(true).open(&file).unwrap().set_times(FileTimes::new().set_modified(old)).unwrap();
    let mut rule = rule("Cache");
    rule.min_age_days = 7;
    assert_eq!(analyze(&rule, &bases, now(), &GO).count, 0, "written long ago but created now");
    assert_eq!(analyze(&rule, &bases, now() + 8 * 86_400 * 10_000_000, &GO).count, 1);
}

#[test]
fn a_running_program_blocks_its_rule() {
    let dir = TempDir::new().unwrap();
    let bases = bases(dir.path());
    write(&bases.local.join("Cache/f"), "x");
    let mut rule = rule("Cache");
    let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_uppercase();
    rule.processes = vec![me.clone()];
    let report = clean(&rule, &analyze(&rule, &bases, now(), &GO), &GO);
    assert_eq!((report.deleted, report.blocked_by), (0, Some(me)));
}

#[test]
fn duplicates_are_by_content() {
    let dir = TempDir::new().unwrap();
    let at = |n: &str| dir.path().join(n);
    let long = "a".repeat(40_000);
    write(&at("1/a.txt"), &long);
    write(&at("2/b.txt"), &long);
    write(&at("same-size.txt"), &format!("{}b", "a".repeat(39_999)));
    write(&at(".git/c.txt"), &long);
    fs::hard_link(at("1/a.txt"), at("hard-link.txt")).unwrap();
    let groups = duplicates(dir.path(), 1, &GO, &AtomicU64::new(0));
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].len(), 2, "hard links, .git and other content are left out");

    let all = groups[0].iter().map(|f| f.path.clone()).collect();
    assert!(!leaves_a_copy(&groups[0], &all));
    let first = [groups[0][0].path.clone()].into();
    assert!(leaves_a_copy(&groups[0], &first));
    fs::remove_file(&groups[0][1].path).unwrap();
    assert!(!leaves_a_copy(&groups[0], &first), "the other copy is gone");
}

/// Leaves a small file in the real Recycle Bin, so it runs only when asked: `cargo test -- --ignored`.
#[test]
#[ignore]
fn recycled_files_go_to_the_recycle_bin() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("kcleaner-test.txt");
    write(&file, "test");
    let entry = entry_of(&file);
    let before = win::recycle_bin().unwrap().1;
    recycle(&entry).unwrap();
    assert!(!file.exists());
    assert_eq!(win::recycle_bin().unwrap().1, before + 1);
    assert!(recycle(&entry).is_err(), "it is no longer there");
    // A whole folder, as the map and the uninstall page do.
    let folder = dir.path().join("kcleaner-test-folder");
    write(&folder.join("inside/a.txt"), "test");
    win::recycle(&folder).unwrap();
    assert!(!folder.exists());
    assert_eq!(win::recycle_bin().unwrap().1, before + 2);
}

fn entry_of(file: &Path) -> Entry {
    let meta = fs::metadata(file).unwrap();
    Entry { path: file.into(), size: meta.file_size(), written: meta.last_write_time() }
}
