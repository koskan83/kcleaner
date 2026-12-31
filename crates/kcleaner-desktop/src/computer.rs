//! The page about the computer: its parts, whether they are well, what they do now, and the test for USB sticks.
//! The engine is in `kcleaner-specz`.

use crate::{AppWindow, ComputerPage, LiveRow, PartRow, Question, State, StickRow, ask, load, model, with};
use kcleaner_specz::cool::{self, Outcome, Test};
use kcleaner_specz::describe::{self, Level, dec, drive, ghz, rate, span};
use kcleaner_specz::hw::live::{self, Live, Sample};
use kcleaner_specz::hw::{Pc, pawn};
use kcleaner_specz::report::{self, Kind};
use kcleaner_specz::settings::Lang::El;
use kcleaner_specz::stick::{self, Job, Step, Stick, Verdict};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// Opens on the processor temperature, after Windows gave the rights for it.
pub const TEMPERATURE: &str = "--temperature";
/// Only removes the driver, if the program ended badly before.
pub const REMOVE_DRIVER: &str = "--remove-driver";

pub const PAGE: i32 = 8;
const CHECK: i32 = 0;
const LIVE: i32 = 2;
const USB: i32 = 3;
/// Seconds in a graph. The page draws it as wide as this.
const GRAPH: usize = 60;
/// Fewer blocks than these say nothing about a stick.
const LEAST_BLOCKS: u64 = 64;

#[derive(Default)]
pub struct Computer {
    pc: Option<Pc>,
    live: Option<Arc<Live>>,
    /// What was measured before the page closed.
    past: VecDeque<Sample>,
    /// The temperature was asked for before the parts were read.
    wants_heat: bool,
    cool: Option<Test>,
    sticks: Vec<Stick>,
    looking: bool,
    /// The test goes on when another page opens.
    job: Option<(Stick, Arc<Job>)>,
    /// Looks at the sticks and at their test.
    timer: Timer,
}

impl Computer {
    /// A test that would be lost if the program closed now.
    pub fn testing_stick(&self) -> bool {
        self.job.as_ref().is_some_and(|(_, j)| verdict(j).is_none())
    }
}

pub fn connect(ui: &AppWindow) {
    on!(ui, ComputerPage, on_refresh, |ui, s| {
        close(s);
        s.computer.pc = None;
        read(ui);
    });
    on!(ui, ComputerPage, on_show_view, |ui, s, view| {
        ui.global::<ComputerPage>().set_view(view);
        show(ui, s);
    });
    on!(ui, ComputerPage, on_heat, |ui, s| {
        let detail = "Τα Windows τη δίνουν μόνο μέσα από έναν οδηγό. Το KCleaner θα βάλει τον PawnIO, που είναι μικρός και υπογεγραμμένος, \
            θα διαβάζει μόνο, και θα τον βγάλει όταν κλείσει. Αν τον έχει ήδη φέρει άλλο πρόγραμμα, δεν τον πειράζει.";
        let admin = if s.elevated { "" } else { "\nΘα ξανανοίξει ως διαχειριστής." };
        ask(ui, s, Question::Heat, "Να φαίνεται η θερμοκρασία του επεξεργαστή;", &format!("{detail}{admin}"), "Ναι");
    });
    on!(ui, ComputerPage, on_remove_driver, |ui, s| {
        ask(ui, s, Question::RemoveDriver, "Να αφαιρεθεί ο οδηγός θερμοκρασίας;", "Είχε μείνει από την προηγούμενη φορά, επειδή το KCleaner δεν έκλεισε κανονικά.", "Αφαίρεση");
    });
    on!(ui, ComputerPage, on_cool, |ui, s| {
        if s.computer.cool.as_ref().is_some_and(|t| t.outcome.is_none()) {
            s.computer.cool = None;
            show_cooling(ui, s);
            return;
        }
        let detail = "Ο επεξεργαστής θα δουλέψει στο φουλ για ένα λεπτό. Οι ανεμιστήρες θα ακούγονται και ο υπολογιστής θα αργεί, γι' αυτό \
            αποθήκευσε πρώτα τη δουλειά σου. Σταματά μόνη της αν φτάσει στο όριο, ή αν αλλάξεις σελίδα.";
        ask(ui, s, Question::Cooling, "Να αρχίσει η δοκιμή ψύξης;", detail, "Έναρξη");
    });
    on!(ui, ComputerPage, on_test_stick, |ui, s, i| {
        let Some(stick) = s.computer.sticks.get(i as usize).cloned() else { return };
        let mut detail = format!(
            "Θα γραφτούν {} με αρχεία δοκιμής στον ελεύθερο χώρο, θα διαβαστούν ξανά και θα σβηστούν. Ένα μεγάλο στικάκι μπορεί να \
             πάρει ώρες, αλλά σταματάς όποτε θέλεις.",
            drive(stick::blocks(stick.free) * stick::BLOCK as u64, El)
        );
        if stick.used() {
            detail += "\nΠΡΟΣΟΧΗ: έχει ήδη αρχεία. Αν το στικάκι είναι ψεύτικο, η δοκιμή μπορεί να τα χαλάσει. Συνέχισε μόνο αν τα έχεις κι αλλού.";
        }
        ask(ui, s, Question::TestStick(stick.clone()), &format!("Να ελεγχθεί το {};", name_of(&stick)), &detail, "Έναρξη");
    });
    on!(ui, ComputerPage, on_end_test, |ui, s| {
        match &s.computer.job {
            Some((_, job)) if verdict(job).is_none() => job.stop.store(true, Relaxed),
            _ => s.computer.job = None,
        }
        show_sticks(ui, s);
    });

    // Outside `with`: the dialog runs its own event loop, which may call the other callbacks.
    let weak = ui.as_weak();
    ui.global::<ComputerPage>().on_save(move || {
        let ui = weak.unwrap();
        let check = ui.global::<ComputerPage>().get_view() == CHECK;
        let Some(taken) = with(|s| s.computer.pc.as_ref().map(|p| p.taken)) else { return };
        let (year, month, day) = describe::date(taken);
        let name = format!("{} {year}-{month:02}-{day:02}.html", if check { "Έλεγχος υπολογιστή" } else { "Υπολογιστής" });
        let mut dialog = rfd::FileDialog::new().set_parent(&ui.window().window_handle()).set_file_name(name).add_filter("Σελίδα για εκτύπωση", &["html"]);
        if !check {
            dialog = dialog.add_filter("Απλό κείμενο", &["txt"]).add_filter("Στιγμιότυπο του SpecZ", &["specz"]);
        }
        let Some(file) = dialog.save_file() else { return };
        let kind = match file.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            _ if check => Kind::Check,
            Some("txt") => Kind::Text,
            Some("specz") => Kind::Snapshot,
            _ => Kind::Page,
        };
        // Such a file is made to be given to others.
        let text = with(|s| s.computer.pc.as_ref().map(|p| report::make(&p.without_private(false, false, false), kind, El)));
        let status = match text.map(|t| std::fs::write(&file, t)) {
            Some(Ok(())) => format!("Αποθηκεύτηκε, χωρίς σειριακούς αριθμούς, διευθύνσεις και ονόματα: {}", file.display()),
            Some(Err(e)) => format!("Δεν αποθηκεύτηκε: {e}"),
            None => return,
        };
        ui.set_status(status.into());
    });
}

/// Reads the computer the first time only: later there is a button for it.
pub fn open(ui: &AppWindow, s: &mut State) {
    if s.computer.pc.is_none() && !ui.global::<ComputerPage>().get_reading() {
        read(ui);
    }
    show(ui, s);
}

/// As if the user had opened the page and said yes to the temperature.
pub fn open_with_heat(ui: &AppWindow, s: &mut State) {
    ui.set_page(PAGE);
    ui.global::<ComputerPage>().set_view(LIVE);
    s.computer.wants_heat = true;
    open(ui, s);
}

/// Another page or view opened: nobody looks at the measures, and the cooling test may not go on unseen.
pub fn close(s: &mut State) {
    let c = &mut s.computer;
    if let Some(live) = c.live.take() {
        live.stop();
        c.past = live.take();
    }
    c.cool = None;
    c.timer.stop();
}

/// The window closed. Takes away the test files and the driver, and waits for that.
pub fn finish(s: &mut State) {
    close(s);
    if let Some((_, job)) = &s.computer.job {
        job.stop.store(true, Relaxed);
        wait(Duration::from_secs(20), || verdict(job).is_some());
    }
    wait(Duration::from_secs(60), || pawn::state() != pawn::State::Working);
    if pawn::state() == pawn::State::On {
        pawn::remove();
    }
}

fn wait(at_most: Duration, done: impl Fn() -> bool) {
    let end = Instant::now() + at_most;
    while !done() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn read(ui: &AppWindow) {
    let page = ui.global::<ComputerPage>();
    page.set_rows(ModelRc::default());
    page.set_live(ModelRc::default());
    page.set_ready(false);
    page.set_reading(true);
    load(ui, || std::panic::catch_unwind(Pc::read), |ui, s, result| {
        let page = ui.global::<ComputerPage>();
        page.set_reading(false);
        let Ok(pc) = result else {
            ui.set_status("Κάτι πήγε στραβά και ο υπολογιστής δεν διαβάστηκε.".into());
            return;
        };
        page.set_ready(true);
        page.set_can_heat(pawn::supported(&pc.cpu.family));
        s.computer.pc = Some(pc);
        if std::mem::take(&mut s.computer.wants_heat) {
            heat_on(ui, s);
        }
        if ui.get_page() == PAGE {
            show(ui, s);
        }
    });
}

fn show(ui: &AppWindow, s: &mut State) {
    close(s);
    let page = ui.global::<ComputerPage>();
    match page.get_view() {
        LIVE => measure(ui, s),
        USB => watch_sticks(ui, s),
        view => {
            let rows = s.computer.pc.as_ref().map(|pc| if view == CHECK { check_rows(pc) } else { part_rows(pc) });
            page.set_rows(model(rows.unwrap_or_default()));
        }
    }
}

// ---------------------------------------------------------------- The parts and the check

fn heading(title: String) -> PartRow {
    PartRow { kind: 0, title: title.into(), ..Default::default() }
}

fn note(level: Level, title: String, text: &str) -> PartRow {
    PartRow { kind: 1, level: level as i32, title: title.into(), value: text.into() }
}

fn group(title: &str) -> PartRow {
    PartRow { kind: 2, title: title.into(), ..Default::default() }
}

fn fact(name: &str, value: &str) -> PartRow {
    PartRow { kind: 3, title: name.into(), value: value.into(), ..Default::default() }
}

fn part_rows(pc: &Pc) -> Vec<PartRow> {
    let mut rows = Vec::new();
    for section in describe::all(pc, El) {
        rows.push(heading(format!("{}: {}", section.part.name(El), section.head)));
        rows.extend(section.notes.into_iter().map(|n| note(n.level, n.title, &n.text)));
        for g in &section.groups {
            rows.push(group(&g.title));
            rows.extend(g.rows.iter().map(|(name, value)| fact(name, value)));
        }
    }
    rows
}

fn check_rows(pc: &Pc) -> Vec<PartRow> {
    let items = report::check(pc, El);
    let mut rows = vec![heading(report::verdict(&items, El).1)];
    for item in items {
        rows.push(note(item.level, format!("{}: {}", item.part.name(El), item.head), ""));
        rows.extend(item.why.iter().map(|why| fact(why, "")));
    }
    rows.push(group("Δεν ελέγχθηκαν"));
    rows.extend(report::unchecked(pc, El).into_iter().map(|what| fact(what, "")));
    rows
}

// ---------------------------------------------------------------- Live

fn measure(ui: &AppWindow, s: &mut State) {
    let c = &mut s.computer;
    if let Some(pc) = &c.pc {
        let weak = ui.as_weak();
        c.live = Some(live::start(pc, std::mem::take(&mut c.past), move || {
            let _ = weak.upgrade_in_event_loop(|ui| with(|s| measured(&ui, s)));
        }));
    }
    show_heat(ui);
    show_cooling(ui, s);
}

/// Once a second.
fn measured(ui: &AppWindow, s: &mut State) {
    let c = &mut s.computer;
    // None: the page closed in the meantime.
    let (Some(live), Some(pc)) = (&c.live, &mut c.pc) else { return };
    let log: Vec<Sample> = live.log.lock().map(|l| l.iter().skip(l.len().saturating_sub(GRAPH)).cloned().collect()).unwrap_or_default();
    let Some(now) = log.last() else { return };
    remember(pc, now);
    if let (Some(test), Some(heat)) = (&mut c.cool, now.heat) {
        test.feed(heat.temp, heat.limit, heat.watts);
        pc.cpu.cool = test.outcome.or(pc.cpu.cool);
    }
    let rows = live_rows(pc, &log);
    let page = ui.global::<ComputerPage>();
    let shown = page.get_live();
    match shown.as_any().downcast_ref::<VecModel<LiveRow>>() {
        Some(old) if old.row_count() == rows.len() => rows.into_iter().enumerate().for_each(|(i, r)| old.set_row_data(i, r)),
        _ => page.set_live(model(rows)),
    }
    show_heat(ui);
    show_cooling(ui, s);
}

/// The parts and the saved report also show what was measured last.
fn remember(pc: &mut Pc, now: &Sample) {
    pc.mem.used = now.mem;
    for (gpu, live) in pc.gpus.iter_mut().zip(&now.gpus) {
        gpu.live = live.clone();
    }
    for (index, temp) in &now.disks {
        pc.disks.iter_mut().filter(|d| d.index == *index).for_each(|d| d.temp = Some(*temp));
    }
    if !now.fans.is_empty() {
        pc.fans = now.fans.clone();
    }
    if let Some(heat) = now.heat {
        let cpu = &mut pc.cpu;
        cpu.temp = Some(heat.temp);
        cpu.limit = Some(heat.limit);
        cpu.watts = heat.watts.or(cpu.watts);
        cpu.peak = Some(cpu.peak.map_or(heat.temp, |p| p.max(heat.temp)));
    }
}

fn live_rows(pc: &Pc, log: &[Sample]) -> Vec<LiveRow> {
    let Some(now) = log.last() else { return Vec::new() };
    let mut rows = Vec::new();
    // `level`: from 0 to 1. A moment without a value has an empty place in the graph.
    let mut add = |title: String, detail: String, value: String, level: &dyn Fn(&Sample) -> Option<f32>| {
        let graph = log.iter().map(|s| level(s).unwrap_or(0.0).clamp(0.0, 1.0)).collect();
        rows.push(LiveRow { title: title.into(), detail: detail.into(), value: value.into(), graph: model(graph) });
    };
    let degrees = |t: f32| format!("{t:.0} °C");
    let join = |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");

    add("Επεξεργαστής".into(), now.mhz.map(|m| ghz(m as f64, El)).unwrap_or_default(), format!("{:.0}%", now.cpu), &|s| Some(s.cpu / 100.0));
    if let Some(h) = now.heat {
        let detail = join(vec![Some(format!("όριο {}", degrees(h.limit))), h.watts.map(|w| format!("{w:.0} W"))]);
        add("Επεξεργαστής: θερμοκρασία".into(), detail, degrees(h.temp), &|s| s.heat.map(|h| h.temp / 100.0));
    }
    let (total, gb) = (pc.mem.total.max(1) as f32, |b: u64| dec(b as f64 / (1u64 << 30) as f64, 1, El));
    add("Μνήμη".into(), format!("{} από {} GB", gb(now.mem), gb(pc.mem.total)), format!("{:.0}%", now.mem as f32 / total * 100.0), &|s| Some(s.mem as f32 / total));
    for (i, (gpu, g)) in pc.gpus.iter().zip(&now.gpus).enumerate() {
        if let Some(load) = g.load {
            let detail = join(vec![g.mhz.map(|m| ghz(m as f64, El)), g.used.map(|u| format!("μνήμη {} GB", gb(u))), g.watts.map(|w| format!("{w:.0} W"))]);
            add(gpu.name.clone(), detail, format!("{load}%"), &|s| s.gpus.get(i)?.load.map(|l| l as f32 / 100.0));
        }
        if let Some(temp) = g.temp {
            let fan = g.fan.map(|f| format!("ανεμιστήρας {f}%")).unwrap_or_default();
            add(format!("{}: θερμοκρασία", gpu.name), fan, degrees(temp), &|s| s.gpus.get(i)?.temp.map(|t| t / 100.0));
        }
    }
    for (index, temp) in &now.disks {
        let name = pc.disks.iter().find(|d| d.index == *index).map(|d| d.name.clone()).unwrap_or_default();
        add("Δίσκος: θερμοκρασία".into(), name, degrees(*temp as f32), &|s| s.disks.iter().find(|d| d.0 == *index).map(|d| d.1 as f32 / 100.0));
    }
    for (i, rpm) in now.fans.iter().enumerate().filter(|(_, rpm)| **rpm > 0) {
        add(format!("Ανεμιστήρας {}", i + 1), "στροφές το λεπτό".into(), rpm.to_string(), &|s| s.fans.get(i).map(|r| *r as f32 / 3000.0));
    }
    // There is no fixed limit here: the highest of the last minute fills the graph, but noise does not.
    for (way, down) in [("λήψη", true), ("αποστολή", false)] {
        let of = |s: &Sample| if down { s.down } else { s.up };
        let most = log.iter().map(of).fold(100_000.0, f64::max);
        add(format!("Δίκτυο: {way}"), String::new(), rate(of(now), El), &|s| Some((of(s) / most) as f32));
    }
    rows
}

// ---------------------------------------------------------------- Processor temperature

pub fn heat_on(ui: &AppWindow, s: &mut State) {
    if !s.elevated {
        crate::restart_elevated(ui, s, TEMPERATURE);
        return;
    }
    let Some(pc) = &s.computer.pc else { return };
    let weak = ui.as_weak();
    pawn::start(pc.cpu.family.clone(), pc.cpu.name.clone(), move || {
        let _ = weak.upgrade_in_event_loop(|ui| show_heat(&ui));
    });
    show_heat(ui);
}

pub fn remove_driver(ui: &AppWindow, s: &mut State) {
    if s.elevated {
        load(ui, pawn::remove, |ui, _s, ()| show_heat(ui));
    } else if let Err(e) = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| kcleaner_core::win::shell_execute("runas", exe.as_os_str(), REMOVE_DRIVER)) {
        ui.set_status(e.into());
    }
}

fn show_heat(ui: &AppWindow) {
    let page = ui.global::<ComputerPage>();
    let state = pawn::state();
    page.set_heat_on(state == pawn::State::On);
    page.set_heat_starting(state == pawn::State::Working);
    page.set_driver_left(!matches!(state, pawn::State::On | pawn::State::Working) && pawn::ours());
    page.set_heat_problem(if let pawn::State::Failed(why) = state { format!("Η θερμοκρασία δεν ενεργοποιήθηκε: {why}").into() } else { Default::default() });
}

// ---------------------------------------------------------------- Cooling test

pub fn start_cooling(ui: &AppWindow, s: &mut State) {
    // The page may have closed behind the question.
    if s.computer.live.is_some() && pawn::state() == pawn::State::On {
        s.computer.cool = Some(Test::start());
        show_cooling(ui, s);
    }
}

fn show_cooling(ui: &AppWindow, s: &mut State) {
    let page = ui.global::<ComputerPage>();
    // Its threads end by themselves; without a temperature there is nothing to say about them.
    if s.computer.cool.as_ref().is_some_and(|t| t.outcome.is_none() && t.secs() > cool::SECS + 5.0) {
        s.computer.cool = None;
        ui.set_status("Η δοκιμή ψύξης δεν τελείωσε: η θερμοκρασία σταμάτησε να διαβάζεται.".into());
    }
    let test = s.computer.cool.as_ref();
    let running = test.is_some_and(|t| t.outcome.is_none());
    let (title, detail, level) = match test {
        None => Default::default(),
        Some(Test { outcome: Some(o), .. }) => cooling_text(o),
        Some(t) => {
            let temp = t.log.last().map(|l| format!(" · {:.0} °C", l.1)).unwrap_or_default();
            (format!("Δοκιμή ψύξης{temp}"), format!("Ακόμα {:.0} δευτερόλεπτα", (cool::SECS - t.secs()).max(0.0)), Level::Info as i32)
        }
    };
    page.set_cooling(running);
    page.set_cool_title(title.into());
    page.set_cool_detail(detail.into());
    page.set_cool_level(level);
}

fn cooling_text(o: &Outcome) -> (String, String, i32) {
    let mut detail = format!("Έφτασε στους {:.0} °C, με όριο τους {:.0} °C.", o.peak, o.limit);
    if o.held > 0.0 && o.held < o.watts * 0.8 {
        detail += &format!(" Τράβηξε ως {:.0} W, αλλά στη συνέχεια κρατούσε μόνο {:.0} W.", o.watts, o.held);
    }
    let (title, level) = match o.verdict {
        cool::Verdict::Strong => ("Η ψύξη είναι πολύ καλή", Level::Good),
        cool::Verdict::Enough => ("Η ψύξη αρκεί", Level::Good),
        cool::Verdict::Weak => ("Η ψύξη δεν προλαβαίνει", Level::Look),
    };
    if o.verdict == cool::Verdict::Weak {
        detail += " Δες αν έχει σκόνη, αν γυρίζει ο ανεμιστήρας και αν θέλει αλλαγή η θερμοαγώγιμη πάστα. Σε λεπτά laptop είναι συνηθισμένο.";
    }
    (title.into(), detail, level as i32)
}

// ---------------------------------------------------------------- USB sticks

fn verdict(job: &Job) -> Option<Verdict> {
    job.verdict.lock().ok().and_then(|v| v.clone())
}

fn name_of(stick: &Stick) -> String {
    let letter = stick.root.display().to_string();
    format!("{} {}", letter.trim_end_matches('\\'), if stick.label.is_empty() { &stick.name } else { &stick.label })
}

fn watch_sticks(ui: &AppWindow, s: &mut State) {
    show_sticks(ui, s);
    look_for_sticks(ui, s);
    let weak = ui.as_weak();
    let mut ticks = 0;
    s.computer.timer.start(TimerMode::Repeated, Duration::from_millis(500), move || {
        let ui = weak.unwrap();
        ticks += 1;
        with(|s| {
            if s.computer.job.is_some() {
                show_sticks(&ui, s);
            } else if ticks % 6 == 0 {
                look_for_sticks(&ui, s);
            }
        });
    });
}

fn look_for_sticks(ui: &AppWindow, s: &mut State) {
    if s.computer.looking || s.computer.job.is_some() {
        return;
    }
    s.computer.looking = true;
    load(ui, || std::panic::catch_unwind(stick::sticks).unwrap_or_default(), |ui, s, sticks| {
        s.computer.looking = false;
        // While a question is open, the list behind it stays as it was.
        if s.computer.sticks != sticks && s.question.is_none() {
            s.computer.sticks = sticks;
        }
        show_sticks(ui, s);
    });
}

pub fn test_stick(ui: &AppWindow, s: &mut State, stick: Stick) {
    if s.computer.job.is_none() {
        let job = stick::start(stick.root.clone(), stick.free, || ());
        s.computer.job = Some((stick, job));
        show_sticks(ui, s);
    }
}

fn show_sticks(ui: &AppWindow, s: &State) {
    let page = ui.global::<ComputerPage>();
    let row = |stick: &Stick| StickRow {
        title: name_of(stick).into(),
        detail: format!("{} · {} ελεύθερα από {}", stick.name, drive(stick.free, El), drive(stick.total, El)).into(),
        enough: stick::blocks(stick.free) >= LEAST_BLOCKS,
    };
    page.set_sticks(model(s.computer.sticks.iter().map(row).collect()));
    let Some((stick, job)) = &s.computer.job else {
        page.set_stick_test(0);
        return;
    };
    let (title, detail, level) = match verdict(job) {
        Some(verdict) => {
            page.set_stick_test(2);
            page.set_stick_progress(1.0);
            verdict_text(stick, &verdict)
        }
        None => {
            page.set_stick_test(1);
            let (title, detail, progress) = progress_text(job);
            page.set_stick_progress(progress);
            (title.into(), detail, Level::Info as i32)
        }
    };
    page.set_stick_name(name_of(stick).into());
    page.set_stick_title(title.into());
    page.set_stick_detail(detail.into());
    page.set_stick_level(level);
    page.set_stick_stopping(job.stop.load(Relaxed));
}

fn progress_text(job: &Job) -> (&'static str, String, f32) {
    let (step, since) = job.step.lock().map(|g| *g).unwrap_or((Step::Writing, Instant::now()));
    let (done, all) = (job.done.load(Relaxed), job.total.max(1));
    let half = done as f32 / all as f32 / 2.0;
    let (title, progress, speed) = match step {
        Step::Writing => ("Γράφει…", half, job.write.load(Relaxed)),
        Step::Reading => ("Διαβάζει ξανά…", 0.5 + half, job.read.load(Relaxed)),
        Step::Cleaning => return ("Σβήνει τα αρχεία δοκιμής…", String::new(), 1.0),
    };
    if speed == 0 {
        return (title, String::new(), progress);
    }
    let mut detail = format!("{} από {}, με {}", drive(done, El), drive(all, El), rate(speed as f64, El));
    if since.elapsed() > Duration::from_secs(5) {
        // Sticks read at least as fast as they write.
        let left = all.saturating_sub(done) / speed + if step == Step::Writing { all / speed } else { 0 };
        detail += &format!(". Το πολύ {} ακόμα", span(left.max(60), El));
    }
    (title, detail, progress)
}

fn verdict_text(stick: &Stick, verdict: &Verdict) -> (String, String, i32) {
    let (title, detail, level) = match verdict {
        Verdict::Real { tested } => {
            let whole = tested / 9 * 10 >= stick.total;
            let rest = if whole { "" } else { " Ελέγχθηκε μόνο ο ελεύθερος χώρος. Για σίγουρη απάντηση, δοκίμασέ το άδειο." };
            let title = if whole { "Είναι γνήσιο" } else { "Όσο ελέγχθηκε είναι εντάξει" };
            (title, format!("Γράφτηκαν {} και διαβάστηκαν όλα σωστά.{rest}", drive(*tested, El)), Level::Good)
        }
        Verdict::Fake { good, tested } => (
            "Είναι ψεύτικο ή χαλασμένο",
            format!("Μόνο {} από τα {} διαβάστηκαν σωστά. Μην κρατάς αρχεία εκεί, και αν γίνεται επίστρεψέ το.", drive(*good, El), drive(*tested, El)),
            Level::Bad,
        ),
        Verdict::Stopped => ("Σταμάτησε", "Τα αρχεία δοκιμής σβήστηκαν. Δεν βγήκε αποτέλεσμα.".into(), Level::Info),
        Verdict::Failed(e) => ("Ο έλεγχος δεν έγινε", format!("{e} Ίσως το στικάκι είναι κλειδωμένο ή βγήκε."), Level::Look),
    };
    (title.into(), detail, level as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kcleaner_specz::hw::{Disk, Gpu, GpuLive};

    #[test]
    fn live_rows_leave_out_what_is_not_known() {
        let mut pc = Pc { gpus: vec![Gpu { name: "A".into(), ..Default::default() }], disks: vec![Disk { index: 3, name: "D".into(), ..Default::default() }], ..Default::default() };
        pc.mem.total = 4 << 30;
        let mut now = Sample { cpu: 20.7, mem: 1 << 30, gpus: vec![GpuLive::default()], disks: vec![(3, 40)], ..Default::default() };
        let titles = |rows: Vec<LiveRow>| rows.iter().map(|r| format!("{} {}", r.title, r.value)).collect::<Vec<_>>();
        let expected = ["Επεξεργαστής 21%", "Μνήμη 25%", "Δίσκος: θερμοκρασία 40 °C", "Δίκτυο: λήψη 0 KB/s", "Δίκτυο: αποστολή 0 KB/s"];
        assert_eq!(titles(live_rows(&pc, &[now.clone()])), expected);
        now.heat = Some(pawn::Heat { temp: 80.0, limit: 100.0, watts: None });
        let rows = live_rows(&pc, &[Sample::default(), now]);
        assert_eq!(rows[1].value, "80 °C");
        assert_eq!(rows[1].graph.iter().collect::<Vec<_>>(), [0.0, 0.8]);
    }

    #[test]
    fn a_used_stick_is_not_called_genuine() {
        let stick = Stick { root: "K:\\".into(), name: "S".into(), label: String::new(), total: 100_000_000_000, free: 0 };
        assert_eq!(verdict_text(&stick, &Verdict::Real { tested: 99_000_000_000 }).0, "Είναι γνήσιο");
        assert_eq!(verdict_text(&stick, &Verdict::Real { tested: 50_000_000_000 }).0, "Όσο ελέγχθηκε είναι εντάξει");
        assert_eq!(verdict_text(&stick, &Verdict::Fake { good: 1, tested: 2 }).2, 3);
    }
}
