//! Reports: a page, plain text, or a snapshot that SpecZ can open again.

use crate::describe::{self, Level, date};
use crate::hw::Pc;
use crate::settings::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Page,
    Text,
    Snapshot,
    /// A verdict for each part, on one page.
    Check,
}

impl Kind {
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Page | Kind::Check => "html",
            Kind::Text => "txt",
            Kind::Snapshot => "specz",
        }
    }
}

fn when(p: &Pc) -> String {
    let (y, m, d) = date(p.taken);
    format!("{d:02}/{m:02}/{y}")
}

pub fn make(p: &Pc, kind: Kind, l: Lang) -> String {
    match kind {
        Kind::Snapshot => serde_json::to_string_pretty(p).unwrap_or_default(),
        Kind::Text => text(p, l),
        Kind::Page => page(p, l),
        Kind::Check => check_page(p, l),
    }
}

/// None if the file is not one of ours.
pub fn open(s: &str) -> Option<Pc> {
    serde_json::from_str::<Pc>(s).ok().filter(|p| p.taken > 0)
}

pub fn text(p: &Pc, l: Lang) -> String {
    let mut o = format!("SpecZ {}  {}  {}\r\n", env!("CARGO_PKG_VERSION"), describe::title(p, l), when(p));
    for s in describe::all(p, l) {
        o += &format!("\r\n==== {}: {} ====\r\n", s.part.name(l), s.head);
        for n in &s.notes {
            o += &format!("  {} {} - {}\r\n", match n.level { Level::Good => "+", Level::Info => "i", Level::Look => "!", Level::Bad => "!!" }, n.title, n.text);
        }
        for g in &s.groups {
            o += &format!("\r\n  {}\r\n", g.title);
            for (k, v) in &g.rows {
                o += &format!("    {k}: {v}\r\n");
            }
        }
    }
    o
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// One line of the PC check.
#[derive(Debug, Clone)]
pub struct Item {
    pub part: describe::Part,
    pub level: Level,
    pub head: String,
    /// What needs a look, or why it is fine.
    pub why: Vec<String>,
}

pub fn check(p: &Pc, l: Lang) -> Vec<Item> {
    describe::all(p, l)
        .into_iter()
        .map(|s| {
            let level = if s.worst() >= Level::Look { s.worst() } else { Level::Good };
            let why = s.notes.iter().filter(|n| if level >= Level::Look { n.level >= Level::Look } else { n.level == Level::Good }).map(|n| n.title.clone()).collect();
            Item { part: s.part, level, head: s.head, why }
        })
        .collect()
}

/// What could not be looked at, so that nobody takes silence for "fine".
pub fn unchecked(p: &Pc, l: Lang) -> Vec<&'static str> {
    let mut o = Vec::new();
    if p.cpu.cool.is_none() {
        o.push(l.t("Cooling under full work", "Ψύξη σε πλήρη δουλειά"));
    }
    if !p.admin && p.disks.iter().any(|d| d.bus == "SATA") {
        o.push(l.t("Health of SATA drives", "Υγεία των δίσκων SATA"));
    }
    if p.battery.is_some() && p.wear.is_empty() {
        o.push(l.t("Wear of the battery", "Φθορά της μπαταρίας"));
    }
    if !p.trouble.read {
        o.push(l.t("Troubles of the last month", "Προβλήματα του τελευταίου μήνα"));
    }
    o.push(l.t("Screen, keyboard, ports and sound: try them by hand", "Οθόνη, πληκτρολόγιο, θύρες και ήχος: δοκίμασέ τα με το χέρι"));
    o
}

pub fn verdict(items: &[Item], l: Lang) -> (Level, String) {
    let n = |x| items.iter().filter(|i| i.level == x).count();
    match (n(Level::Bad), n(Level::Look)) {
        (0, 0) => (Level::Good, l.t("No problems found", "Δεν βρέθηκαν προβλήματα").into()),
        (0, k) => (Level::Look, format!("{k} {}", if k == 1 { l.t("part needs a look", "σημείο θέλει μια ματιά") } else { l.t("parts need a look", "σημεία θέλουν μια ματιά") })),
        (b, _) => (Level::Bad, format!("{b} {}", if b == 1 { l.t("serious problem", "σοβαρό πρόβλημα") } else { l.t("serious problems", "σοβαρά προβλήματα") })),
    }
}

fn check_page(p: &Pc, l: Lang) -> String {
    let items = check(p, l);
    let (level, words) = verdict(&items, l);
    let color = |x| match x { Level::Bad => "#d6453d", Level::Look => "#d98a00", _ => "#1f9d55" };
    let word = |x| match x { Level::Bad => l.t("Problem", "Πρόβλημα"), Level::Look => l.t("Look", "Δες"), _ => l.t("Good", "Καλά") };
    let mut o = format!(
        r#"<!doctype html><html lang="{}"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>SpecZ {}</title><style>
body{{font:14.5px/1.45 "Segoe UI",sans-serif;color:#10203a;margin:0;padding:30px}}main{{max-width:760px;margin:auto}}h1{{font-size:24px;margin:0}}header p{{color:#40516f;margin:2px 0 16px}}
.v{{border-radius:16px;padding:16px 20px;color:#fff;font-size:20px;font-weight:600;margin-bottom:14px;print-color-adjust:exact;-webkit-print-color-adjust:exact}}table{{width:100%;border-collapse:collapse}}td{{padding:9px 8px;border-top:1px solid #d5deec;vertical-align:top}}td:first-child{{color:#40516f;width:120px}}td:last-child{{text-align:right;font-weight:600;white-space:nowrap}}small{{display:block;color:#40516f}}ul{{color:#40516f;padding-left:20px}}
</style><main><header><h1>{}</h1><p>{} · {} · SpecZ {}</p></header><div class="v" style="background:{}">{}</div><table>"#,
        l.t("en", "el"), when(p), l.t("PC check", "Έλεγχος υπολογιστή"), esc(describe::title(p, l)), when(p), env!("CARGO_PKG_VERSION"), color(level), esc(&words)
    );
    for i in &items {
        o += &format!(r#"<tr><td>{}</td><td>{}{}</td><td style="color:{}">{}</td></tr>"#, i.part.name(l), esc(&i.head), i.why.iter().map(|w| format!("<small>{}</small>", esc(w))).collect::<String>(), color(i.level), word(i.level));
    }
    o += &format!("</table><p><b>{}</b></p><ul>{}</ul></main></html>", l.t("Not checked", "Δεν ελέγχθηκαν"), unchecked(p, l).iter().map(|w| format!("<li>{w}</li>")).collect::<String>());
    o
}

fn page(p: &Pc, l: Lang) -> String {
    let mut o = format!(
        r#"<!doctype html><html lang="{}"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>SpecZ {}</title><style>
body{{font:15px/1.5 "Segoe UI",sans-serif;color:#10203a;background:#e6eefb;margin:0;padding:28px}}main{{max-width:900px;margin:auto}}h1{{font-size:26px;margin:0}}header p{{color:#40516f;margin:2px 0 20px}}
section{{background:#fff;border-radius:18px;padding:20px 24px;margin:0 0 14px;break-inside:avoid}}h2{{font-size:13px;color:#40516f;margin:0}}h2+b{{font-size:19px}}h2+b+p{{margin:0;color:#40516f}}
.g{{display:grid;grid-template-columns:repeat(auto-fit,minmax(330px,1fr));gap:6px 34px}}h3{{font-size:14px;margin:14px 0 4px}}dl{{display:grid;grid-template-columns:minmax(120px,42%) 1fr;gap:3px 14px;margin:0}}dt{{color:#40516f}}dd{{margin:0;overflow-wrap:anywhere}}
.n{{border-left:4px solid #22b35e;padding:3px 12px;margin:10px 0}}.n small{{display:block;color:#40516f}}.i{{border-color:#0b6cf0}}.w{{border-color:#f0a020}}.x{{border-color:#d6453d}}@media print{{body{{background:#fff;padding:0}}section{{padding:8px 0}}}}
</style><main><header><h1>{}</h1><p>{} · SpecZ {}</p></header>"#,
        l.t("en", "el"), when(p), esc(describe::title(p, l)), when(p), env!("CARGO_PKG_VERSION")
    );
    for s in describe::all(p, l) {
        o += &format!("<section><h2>{}</h2><b>{}</b><p>{}</p>", s.part.name(l), esc(&s.head), esc(&s.sub));
        for n in &s.notes {
            o += &format!(r#"<div class="n {}">{}<small>{}</small></div>"#, match n.level { Level::Good => "", Level::Info => "i", Level::Look => "w", Level::Bad => "x" }, esc(&n.title), esc(&n.text));
        }
        o += r#"<div class="g">"#;
        for g in &s.groups {
            o += &format!("<div><h3>{}</h3><dl>", esc(&g.title));
            for (k, v) in &g.rows {
                o += &format!("<dt>{}</dt><dd>{}</dd>", esc(k), esc(v));
            }
            o += "</dl></div>";
        }
        o += "</div></section>";
    }
    o + "</main></html>"
}

/// One line that is not the same on two PCs, or on one PC at two times.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub part: describe::Part,
    pub what: String,
    pub a: String,
    pub b: String,
}

pub fn compare(a: &Pc, b: &Pc, l: Lang) -> Vec<Change> {
    // Temperatures and hours always differ, so they are not news.
    let moving = [l.t("Temperature", "Θερμοκρασία"), l.t("Fan", "Ανεμιστήρας"), l.t("Power", "Κατανάλωση"), l.t("On for", "Ανοιχτά εδώ και"), l.t("Hours on", "Ώρες λειτουργίας"), l.t("Times switched on", "Φορές που άνοιξε"), l.t("Hottest so far", "Υψηλότερη ως τώρα"), l.t("Last update", "Τελευταία ενημέρωση")];
    let mut out = Vec::new();
    for (x, y) in describe::all(a, l).into_iter().zip(describe::all(b, l)).filter(|x| x.0.part != describe::Part::Trouble) {
        let key = |s: &describe::Section| -> Vec<(String, String)> {
            let mut v: Vec<(String, String)> = Vec::new();
            for g in &s.groups {
                for (k, w) in &g.rows {
                    if !moving.contains(&k.as_str()) {
                        v.push((if s.groups.len() > 1 && g.title != s.part.name(l) { format!("{} · {k}", g.title) } else { k.clone() }, w.clone()));
                    }
                }
            }
            v
        };
        let (p, q) = (key(&x), key(&y));
        for (k, v) in &p {
            let other = q.iter().find(|o| &o.0 == k).map_or("–", |o| o.1.as_str());
            if other != v {
                out.push(Change { part: x.part, what: k.clone(), a: v.clone(), b: other.into() });
            }
        }
        for (k, v) in q.iter().filter(|o| !p.iter().any(|e| e.0 == o.0)) {
            out.push(Change { part: x.part, what: k.clone(), a: "–".into(), b: v.clone() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::*;

    fn pc() -> Pc {
        Pc { taken: 1_798_122_863, cpu: Cpu { name: "A<b>&\"c".into(), cores: 8, threads: 16, ..Default::default() }, disks: vec![Disk { name: "One".into(), bytes: 1_000_000_000_000, hours: Some(5), ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn snapshot_comes_back_the_same() {
        let p = pc();
        let q = open(&make(&p, Kind::Snapshot, Lang::En)).unwrap();
        assert_eq!(text(&p, Lang::El), text(&q, Lang::El));
        assert!(open("{}").is_none() && open("hello").is_none());
    }

    #[test]
    fn page_cannot_be_broken_by_a_name() {
        let h = make(&pc(), Kind::Page, Lang::En);
        assert!(h.contains("A&lt;b&gt;&amp;&quot;c") && !h.contains("A<b>"));
    }

    #[test]
    fn the_check_says_what_it_could_not_see() {
        let mut p = pc();
        p.disks[0].bus = "SATA".into();
        assert_eq!(verdict(&check(&p, Lang::En), Lang::En).0, Level::Good);
        assert!(unchecked(&p, Lang::En).iter().any(|w| w.contains("SATA")));
        p.disks[0].failing = true;
        let (level, words) = verdict(&check(&p, Lang::En), Lang::En);
        assert_eq!((level, words.as_str()), (Level::Bad, "1 serious problem"));
        assert!(make(&p, Kind::Check, Lang::El).contains("Πρόβλημα"));
    }

    #[test]
    fn only_real_changes_are_shown() {
        let (a, mut b) = (pc(), pc());
        b.disks[0].hours = Some(900);
        assert_eq!(compare(&a, &b, Lang::En), []);
        b.cpu.cores = 12;
        b.disks.push(Disk { name: "Two".into(), bytes: 5_000_000_000, ..Default::default() });
        let c = compare(&a, &b, Lang::En);
        assert!(c.iter().any(|x| x.what.ends_with("Cores") && x.a == "8" && x.b == "12"));
        assert!(c.iter().any(|x| x.what == "Two · Size" && x.a == "–" && x.b == "5 GB"));
    }
}
