//! Turns the readings into words: one section for each kind of part, in Greek
//! or English, used by the window, the reports and the comparison alike.

use crate::hw::{Device, Disk, Pc};
use crate::settings::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Windows,
    Cpu,
    Memory,
    Board,
    Graphics,
    Drives,
    Sound,
    Network,
    Devices,
    Trouble,
}

pub const PARTS: [Part; 10] = [Part::Windows, Part::Cpu, Part::Memory, Part::Board, Part::Graphics, Part::Drives, Part::Sound, Part::Network, Part::Devices, Part::Trouble];

impl Part {
    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Part::Windows => "Windows",
            Part::Cpu => l.t("Processor", "Επεξεργαστής"),
            Part::Memory => l.t("Memory", "Μνήμη"),
            Part::Board => l.t("Motherboard", "Μητρική"),
            Part::Graphics => l.t("Graphics", "Γραφικά"),
            Part::Drives => l.t("Drives", "Δίσκοι"),
            Part::Sound => l.t("Sound", "Ήχος"),
            Part::Network => l.t("Network", "Δίκτυο"),
            Part::Devices => l.t("Devices", "Συσκευές"),
            Part::Trouble => l.t("Troubles", "Προβλήματα"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Good,
    Info,
    Look,
    Bad,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub level: Level,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct Group {
    pub title: String,
    pub rows: Vec<(String, String)>,
}

impl Group {
    fn new(title: impl Into<String>) -> Group {
        Group { title: title.into(), rows: Vec::new() }
    }
    /// Lines without a value are left out.
    fn row(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        if !v.is_empty() {
            self.rows.push((k.to_string(), v));
        }
    }
}

#[derive(Debug, Clone)]
pub struct Section {
    pub part: Part,
    pub head: String,
    pub sub: String,
    pub notes: Vec<Note>,
    pub groups: Vec<Group>,
}

impl Section {
    /// The most serious note, if anything needs a look.
    pub fn worst(&self) -> Level {
        self.notes.iter().map(|n| n.level).max().unwrap_or(Level::Good)
    }
}

// ------------------------------------------------------------------- numbers

pub fn dec(v: f64, places: usize, l: Lang) -> String {
    let s = format!("{v:.places$}");
    if l == Lang::El { s.replace('.', ",") } else { s }
}

/// Memory and caches, counted in 1024s.
pub fn bin(b: u64, l: Lang) -> String {
    let v = b as f64;
    if b >= 1 << 30 {
        let g = v / (1u64 << 30) as f64;
        format!("{} GB", dec(g, if g < 10.0 && (g - g.round()).abs() > 0.05 { 1 } else { 0 }, l))
    } else if b >= 1 << 20 {
        format!("{} MB", b >> 20)
    } else {
        format!("{} KB", b >> 10)
    }
}

/// Graphics memory as on the box: Windows keeps a little for itself.
pub fn vram(b: u64, l: Lang) -> String {
    let g = b as f64 / (1u64 << 30) as f64;
    if g > 0.75 && g.ceil() - g < 0.25 { format!("{} GB", g.ceil()) } else { bin(b, l) }
}

/// Drives, counted in 1000s as on their box.
pub fn drive(b: u64, l: Lang) -> String {
    let v = b as f64;
    if v >= 0.9995e12 {
        let t = v / 1e12;
        format!("{} TB", dec(t, if (t - t.round()).abs() < 0.05 { 0 } else { 1 }, l))
    } else if v >= 1e9 {
        format!("{} GB", dec(v / 1e9, 0, l))
    } else {
        format!("{} MB", dec(v / 1e6, 0, l))
    }
}

pub fn ghz(mhz: f64, l: Lang) -> String {
    if mhz >= 1000.0 { format!("{} GHz", dec(mhz / 1000.0, 1, l)) } else { format!("{mhz:.0} MHz") }
}

pub fn rate(bytes: f64, l: Lang) -> String {
    if bytes >= 1e6 { format!("{} MB/s", dec(bytes / 1e6, 1, l)) } else { format!("{} KB/s", dec(bytes / 1e3, 0, l)) }
}

fn bits(b: u64, l: Lang) -> String {
    if b >= 1_000_000_000 {
        let g = b as f64 / 1e9;
        format!("{} Gbps", dec(g, if (g - g.round()).abs() < 0.05 { 0 } else { 1 }, l))
    } else {
        format!("{} Mbps", b / 1_000_000)
    }
}

pub fn span(secs: u64, l: Lang) -> String {
    let (n, one, many) = match secs {
        s if s >= 86400 => (s / 86400, l.t("day", "μέρα"), l.t("days", "μέρες")),
        s if s >= 3600 => (s / 3600, l.t("hour", "ώρα"), l.t("hours", "ώρες")),
        s => (s / 60, l.t("minute", "λεπτό"), l.t("minutes", "λεπτά")),
    };
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Year, month, day of a moment given in seconds since 1970.
pub fn date(secs: u64) -> (i64, u32, u32) {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = ((doy - (153 * mp + 2) / 5 + 1) as u32, (if mp < 10 { mp + 3 } else { mp - 9 }) as u32);
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

fn day(secs: u64) -> String {
    let (y, m, d) = date(secs);
    if secs == 0 { String::new() } else { format!("{d:02}/{m:02}/{y}") }
}

/// (year, month) of the board's MM/DD/YYYY.
fn bios_month(s: &str) -> Option<(i64, u32)> {
    let p: Vec<&str> = s.split('/').collect();
    Some((p.get(2)?.parse().ok()?, p.first()?.parse().ok().filter(|m| (1..=12).contains(m))?))
}

fn month(ym: (i64, u32), l: Lang) -> String {
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const EL: [&str; 12] = ["Ιανουάριος", "Φεβρουάριος", "Μάρτιος", "Απρίλιος", "Μάιος", "Ιούνιος", "Ιούλιος", "Αύγουστος", "Σεπτέμβριος", "Οκτώβριος", "Νοέμβριος", "Δεκέμβριος"];
    format!("{} {}", l.t(EN[ym.1 as usize - 1], EL[ym.1 as usize - 1]), ym.0)
}

/// Company names without their legal ending.
fn maker(s: &str) -> &str {
    let mut t = s;
    for cut in [" Technology Co., Ltd.", " Co., Ltd.", " COMPUTER INC.", " Computer Inc.", " Inc.", ", Inc.", " Corporation", " Corp."] {
        t = t.strip_suffix(cut).unwrap_or(t);
    }
    t
}

fn plain_gpu(s: &str) -> String {
    s.replace("(R)", "").replace("(TM)", "").replace("  ", " ")
}

fn yes(b: bool, l: Lang) -> &'static str {
    if b { l.t("Yes", "Ναι") } else { l.t("No", "Όχι") }
}

// ------------------------------------------------------------------ sections

pub fn title(p: &Pc, l: Lang) -> &'static str {
    if p.board.laptop || p.battery.is_some() { l.t("Laptop", "Φορητός υπολογιστής") } else { l.t("Desktop PC", "Επιτραπέζιος υπολογιστής") }
}

pub fn all(p: &Pc, l: Lang) -> Vec<Section> {
    PARTS.iter().map(|x| section(p, *x, l)).collect()
}

pub fn section(p: &Pc, part: Part, l: Lang) -> Section {
    let mut s = Section { part, head: String::new(), sub: String::new(), notes: Vec::new(), groups: Vec::new() };
    match part {
        Part::Windows => windows(p, l, &mut s),
        Part::Cpu => {
            cpu(p, l, &mut s);
            cpu_more(p, l, &mut s);
        }
        Part::Memory => memory(p, l, &mut s),
        Part::Board => board(p, l, &mut s),
        Part::Graphics => graphics(p, l, &mut s),
        Part::Drives => drives(p, l, &mut s),
        Part::Sound => sound(p, l, &mut s),
        Part::Network => network(p, l, &mut s),
        Part::Devices => devices(p, l, &mut s),
        Part::Trouble => trouble(p, l, &mut s),
    }
    s.groups.retain(|g| !g.rows.is_empty());
    if s.head.is_empty() {
        s.head = l.t("Could not be read", "Δεν διαβάστηκε").into();
    }
    s
}

fn windows(p: &Pc, l: Lang, s: &mut Section) {
    let o = &p.os;
    s.head = o.name.clone();
    s.sub = format!("{} {}", l.t("Version", "Έκδοση"), o.version);
    let mut g = Group::new(l.t("Windows", "Windows"));
    g.row(l.t("Edition", "Έκδοση"), &o.name);
    g.row(l.t("Version", "Αριθμός έκδοσης"), format!("{} ({})", o.version, o.build));
    g.row(l.t("Installed", "Εγκατάσταση"), day(o.installed));
    g.row(l.t("On for", "Ανοιχτά εδώ και"), span(o.up_secs, l));
    g.row(l.t("Restart waiting", "Περιμένει επανεκκίνηση"), yes(o.restart, l));
    g.row("Secure Boot", o.secure_boot.map_or(String::new(), |b| l.t(if b { "On" } else { "Off" }, if b { "Ενεργό" } else { "Κλειστό" }).into()));
    s.groups.push(g);
    let mut g = Group::new(l.t("Safety", "Ασφάλεια"));
    let f = &p.safety;
    let on = |v: Option<bool>| v.map_or("", |b| if b { l.t("On", "Ενεργό") } else { l.t("Off", "Κλειστό") });
    g.row(l.t("Antivirus", "Προστασία από ιούς"), on(f.antivirus));
    g.row(l.t("Firewall", "Τείχος προστασίας"), on(f.firewall));
    g.row(l.t("Automatic updates", "Αυτόματες ενημερώσεις"), on(f.updates));
    g.row(l.t("Last update", "Τελευταία ενημέρωση"), day(p.trouble.updated));
    g.row(l.t("Windows drive encrypted", "Κρυπτογραφημένος δίσκος Windows"), f.encrypted.map_or("", |b| yes(b, l)));
    g.row("TPM", f.tpm.map_or(String::new(), |v| match v { 0 => l.t("None", "Δεν υπάρχει").into(), 1 => "1.2".into(), v => format!("{v}.0") }));
    g.row(l.t("Windows is genuine", "Γνήσια Windows"), f.genuine.map_or("", |b| yes(b, l)));
    s.groups.push(g);
    if f.antivirus == Some(false) {
        s.notes.push(Note { level: Level::Bad, title: l.t("No protection from viruses", "Χωρίς προστασία από ιούς").into(), text: l.t("Turn it on in Windows Security.", "Ενεργοποίησέ την στην Ασφάλεια των Windows.").into() });
    }
    if f.firewall == Some(false) {
        s.notes.push(Note { level: Level::Look, title: l.t("The firewall is off", "Το τείχος προστασίας είναι κλειστό").into(), text: l.t("Turn it on in Windows Security.", "Ενεργοποίησέ το στην Ασφάλεια των Windows.").into() });
    }
    if p.trouble.read && p.trouble.updated == 0 {
        s.notes.push(Note { level: Level::Look, title: l.t("No updates for a month", "Καμία ενημέρωση εδώ και έναν μήνα").into(), text: l.t("Check Windows Update.", "Έλεγξε το Windows Update.").into() });
    }
    if f.encrypted == Some(false) && (p.board.laptop || p.battery.is_some()) {
        s.notes.push(Note { level: Level::Info, title: l.t("The drive is not encrypted", "Ο δίσκος δεν είναι κρυπτογραφημένος").into(), text: l.t("Whoever finds or steals the laptop can read the files.", "Όποιος βρει ή κλέψει τον φορητό μπορεί να διαβάσει τα αρχεία.").into() });
    }
    let mut g = Group::new(l.t("This PC", "Αυτός ο υπολογιστής"));
    g.row(l.t("Computer name", "Όνομα υπολογιστή"), &o.computer);
    g.row(l.t("User", "Χρήστης"), &o.user);
    if let Some(b) = &p.battery {
        g.row(l.t("Battery", "Μπαταρία"), format!("{}%{}", b.percent, if b.plugged { l.t(", plugged in", ", στην πρίζα") } else { "" }));
    }
    s.groups.push(g);
    for w in &p.wear {
        let mut g = Group::new(l.t("Battery", "Μπαταρία"));
        let Some(n) = w.percent() else { continue };
        g.row(l.t("Holds now", "Κρατά τώρα"), format!("{n:.0}% {}", l.t("of when it was new", "από όσο όταν ήταν καινούρια")));
        g.row(l.t("Capacity new", "Χωρητικότητα καινούριας"), format!("{} Wh", dec(w.new as f64 / 1000.0, 1, l)));
        g.row(l.t("Capacity now", "Χωρητικότητα τώρα"), format!("{} Wh", dec(w.now as f64 / 1000.0, 1, l)));
        g.row(l.t("Times charged", "Κύκλοι φόρτισης"), if w.cycles > 0 { w.cycles.to_string() } else { String::new() });
        s.groups.push(g);
        s.notes.push(if n < 60.0 {
            Note { level: Level::Look, title: format!("{} {n:.0}%", l.t("The battery is worn:", "Η μπαταρία έχει φθαρεί:")), text: l.t("It lasts much less than when new. Consider a new one.", "Κρατά πολύ λιγότερο από όταν ήταν καινούρια. Σκέψου αλλαγή.").into() }
        } else if n < 80.0 {
            Note { level: Level::Info, title: format!("{} {n:.0}%", l.t("The battery holds", "Η μπαταρία κρατά")), text: l.t("Normal for its age, but it lasts less than when new.", "Φυσιολογικό με τον καιρό, αλλά κρατά λιγότερο από καινούρια.").into() }
        } else {
            Note { level: Level::Good, title: format!("{} {n:.0}%", l.t("The battery holds", "Η μπαταρία κρατά")), text: l.t("It is in good shape.", "Είναι σε καλή κατάσταση.").into() }
        });
    }
    if o.restart {
        s.notes.push(Note { level: Level::Look, title: l.t("Windows is waiting for a restart", "Τα Windows περιμένουν επανεκκίνηση").into(), text: l.t("An update finishes only after you restart.", "Μια ενημέρωση ολοκληρώνεται μόνο αφού κάνεις επανεκκίνηση.").into() });
    }
    if o.up_secs > 14 * 86400 {
        s.notes.push(Note { level: Level::Info, title: format!("{} {}", l.t("On for", "Ανοιχτός εδώ και"), span(o.up_secs, l)), text: l.t("A restart often helps a slow PC.", "Μια επανεκκίνηση συχνά βοηθά έναν αργό υπολογιστή.").into() });
    }
}

fn cpu(p: &Pc, l: Lang, s: &mut Section) {
    let c = &p.cpu;
    s.head = c.name.clone();
    s.sub = format!("{} {}, {} {}", c.cores, l.t("cores", "πυρήνες"), c.threads, l.t("threads", "νήματα"));
    let mut g = Group::new(l.t("Processor", "Επεξεργαστής"));
    g.row(l.t("Model", "Μοντέλο"), &c.name);
    g.row(l.t("Cores", "Πυρήνες"), if c.fast > 0 { format!("{} ({} {} + {} {})", c.cores, c.fast, l.t("fast", "γρήγοροι"), c.cores - c.fast, l.t("economical", "οικονομικοί")) } else { c.cores.to_string() });
    g.row(l.t("Threads", "Νήματα"), c.threads.to_string());
    g.row(l.t("Base speed", "Βασική ταχύτητα"), ghz(c.base_mhz as f64, l));
    g.row(l.t("Cache L2", "Κρυφή μνήμη L2"), if c.l2 > 0 { bin(c.l2, l) } else { String::new() });
    g.row(l.t("Cache L3", "Κρυφή μνήμη L3"), if c.l3 > 0 { bin(c.l3, l) } else { String::new() });
    s.groups.push(g);
    let mut g = Group::new(l.t("Heat and power", "Θερμοκρασία και κατανάλωση"));
    let deg = |t: Option<f32>| t.map_or(String::new(), |t| format!("{t:.0} °C"));
    g.row(l.t("Temperature", "Θερμοκρασία"), deg(c.temp));
    g.row(l.t("Hottest so far", "Υψηλότερη ως τώρα"), deg(c.peak));
    g.row(l.t("Its limit", "Το όριό του"), deg(c.limit));
    g.row(l.t("Power", "Κατανάλωση"), c.watts.map_or(String::new(), |w| format!("{w:.0} W")));
    s.groups.push(g);
    let mut g = Group::new(l.t("Technical", "Τεχνικά"));
    g.row(l.t("Socket", "Υποδοχή"), &c.socket);
    g.row(l.t("Family", "Οικογένεια"), &c.family);
    g.row(l.t("Microcode", "Μικροκώδικας"), if c.microcode > 0 { format!("0x{:X}", c.microcode) } else { String::new() });
    g.row(l.t("Features", "Δυνατότητες"), c.features.join(", "));
    s.groups.push(g);
    let near = |t: Option<f32>| matches!((t, c.limit), (Some(t), Some(l)) if t >= l - 3.0);
    if near(c.peak) {
        s.notes.push(Note { level: Level::Look, title: format!("{} {:.0} °C", l.t("It reached its limit:", "Έφτασε στο όριό του:"), c.peak.unwrap_or(0.0)), text: l.t("It slows down there to stay safe. Check the cooler, its fan, dust and the thermal paste.", "Εκεί κόβει ταχύτητα για να προστατευτεί. Δες την ψύκτρα, τον ανεμιστήρα, τη σκόνη και τη θερμοαγώγιμη πάστα.").into() });
    } else if c.temp.is_some() {
        s.notes.push(Note { level: Level::Good, title: l.t("Below its limit", "Κάτω από το όριό του").into(), text: l.t("Use the PC for a while and look again: the hottest value stays here.", "Δούλεψε λίγο στον υπολογιστή και ξαναδές: η υψηλότερη τιμή μένει εδώ.").into() });
    } else if crate::hw::pawn::supported(&c.family) {
        s.notes.push(Note { level: Level::Info, title: l.t("Temperature is off", "Η θερμοκρασία είναι κλειστή").into(), text: l.t("It needs a small signed driver (PawnIO). SpecZ adds it only if you ask, and removes it when it closes.", "Θέλει έναν μικρό υπογεγραμμένο οδηγό (PawnIO). Το SpecZ τον βάζει μόνο αν το ζητήσεις και τον βγάζει όταν κλείνει.").into() });
    } else {
        s.notes.push(Note { level: Level::Info, title: l.t("No temperature for this processor yet", "Χωρίς θερμοκρασία για αυτόν τον επεξεργαστή ακόμη").into(), text: l.t("SpecZ can show it for Intel Core and AMD Ryzen.", "Το SpecZ τη δείχνει για Intel Core και AMD Ryzen.").into() });
    }
}

/// What the processor's page says about the cooling test and Intel's faulty series.
fn cpu_more(p: &Pc, l: Lang, s: &mut Section) {
    use crate::cool::Verdict;
    let c = &p.cpu;
    if let Some(o) = &c.cool {
        let (level, title) = match o.verdict {
            Verdict::Strong => (Level::Good, l.t("Cooling test: strong", "Δοκιμή ψύξης: πολύ καλή")),
            Verdict::Enough => (Level::Good, l.t("Cooling test: enough", "Δοκιμή ψύξης: αρκετή")),
            Verdict::Weak => (Level::Look, l.t("Cooling test: weak", "Δοκιμή ψύξης: αδύναμη")),
        };
        let text = if o.verdict == Verdict::Weak && o.secs < crate::cool::SECS {
            format!("{} {:.0} °C {} {:.0} {}", l.t("It reached", "Έφτασε"), o.peak, l.t("after", "σε"), o.secs, l.t("seconds of full work.", "δευτερόλεπτα πλήρους δουλειάς."))
        } else {
            format!("{} {:.0} °C {}", l.t("Highest", "Υψηλότερη"), o.peak, l.t("in a minute of full work.", "σε ένα λεπτό πλήρους δουλειάς."))
        };
        s.notes.push(Note { level, title: title.into(), text });
    }
    if c.microcode > 0 && crate::hw::extra::raptor(&c.family, &c.name) {
        s.notes.push(if c.microcode >= 0x12F {
            Note { level: Level::Good, title: l.t("Intel's correction is in place", "Η διόρθωση της Intel υπάρχει").into(), text: l.t("Processors of this series could wear out early. This one runs the corrected microcode.", "Οι επεξεργαστές αυτής της σειράς μπορούσαν να φθαρούν νωρίς. Αυτός έχει τον διορθωμένο μικροκώδικα.").into() }
        } else {
            Note { level: Level::Bad, title: l.t("Update the BIOS soon", "Ενημέρωσε σύντομα το BIOS").into(), text: l.t("Processors of this series can wear out early, for good. Intel's correction (0x12F or later) is missing here.", "Οι επεξεργαστές αυτής της σειράς μπορεί να φθαρούν νωρίς, μόνιμα. Εδώ λείπει η διόρθωση της Intel (0x12F ή νεότερη).").into() }
        });
    }
}

fn link_group(p: &Pc, l: Lang, graphics: bool, s: &mut Section) {
    let mut g = Group::new(l.t("Connection to the board", "Σύνδεση με τη μητρική"));
    for k in p.links.iter().filter(|k| k.graphics == graphics) {
        g.row(&plain_gpu(&k.name), format!("PCIe {}.0 ×{} {} ×{}", if graphics { k.speed_max } else { k.speed }, k.lanes, l.t("of", "από"), k.lanes_max));
        if k.slow() {
            s.notes.push(Note { level: Level::Info, title: format!("{}: {}", plain_gpu(&k.name), l.t("not at full speed", "όχι σε πλήρη ταχύτητα")), text: format!("{} {} {} {}. {}", l.t("It uses", "Χρησιμοποιεί"), k.lanes, l.t("lanes of", "γραμμές από"), k.lanes_max, l.t("Another slot of the board may be faster.", "Ίσως άλλη θέση της μητρικής είναι πιο γρήγορη.")) });
        }
    }
    s.groups.push(g);
}

fn trouble(p: &Pc, l: Lang, s: &mut Section) {
    use crate::hw::events::{DAYS, Kind};
    let t = &p.trouble;
    if !t.read {
        s.head = l.t("The log could not be read", "Το αρχείο συμβάντων δεν διαβάστηκε").into();
        return;
    }
    let times = |n: u32| if n == 1 { l.t("once", "μία φορά").to_string() } else { format!("{n} {}", l.t("times", "φορές")) };
    let mut g = Group::new(format!("{} {DAYS} {}", l.t("Last", "Τελευταίες"), l.t("days", "μέρες")));
    let mut apps = Group::new(l.t("Programs that crashed or froze", "Προγράμματα που έκλεισαν ή κόλλησαν"));
    let mut serious = 0;
    for f in &t.list {
        let last = format!("{}, {} {}", times(f.count), l.t("last", "τελευταία"), day(f.last));
        let mut note = |level, title: &str, text: &str| {
            serious += (level >= Level::Look) as u32;
            s.notes.push(Note { level, title: format!("{title}: {}", times(f.count)), text: text.into() });
        };
        match f.kind {
            Kind::BlueScreen => {
                g.row(&format!("{} {}", l.t("Blue screen", "Μπλε οθόνη"), f.what), last);
                note(Level::Look, &format!("{} {}", l.t("Blue screen", "Μπλε οθόνη"), f.what), blue(&f.what, l));
            }
            Kind::PowerLoss => {
                g.row(l.t("Sudden power loss", "Ξαφνική απώλεια ρεύματος"), last);
                note(Level::Look, l.t("The PC went off suddenly", "Ο υπολογιστής έσβησε ξαφνικά"), l.t("A power cut, the switch, the power supply or too much heat.", "Διακοπή ρεύματος, ο διακόπτης, το τροφοδοτικό ή υπερβολική ζέστη."));
            }
            Kind::Button => {
                g.row(l.t("Switched off with the button", "Σβήσιμο με το κουμπί"), last);
                note(Level::Info, l.t("Switched off by holding the button", "Σβήστηκε με παρατεταμένο πάτημα"), l.t("Usually because the PC had frozen.", "Συνήθως επειδή είχε κολλήσει."));
            }
            Kind::DiskFailing | Kind::DiskBad | Kind::DiskSlow if f.what.is_empty() => {
                g.row(l.t("Errors of an unplugged drive", "Σφάλματα αποσυνδεμένου δίσκου"), last);
            }
            Kind::DiskFailing => {
                g.row(&f.what, last);
                note(Level::Bad, &format!("{}: {}", f.what, l.t("Windows expects it to fail", "τα Windows περιμένουν βλάβη")), l.t("Copy your files from it now.", "Αντίγραψε τα αρχεία σου από αυτόν τώρα."));
            }
            Kind::DiskBad => {
                g.row(&f.what, last);
                note(Level::Bad, &format!("{}: {}", f.what, l.t("damaged places", "χαλασμένα σημεία")), l.t("Copy your files from it and plan to replace it.", "Αντίγραψε τα αρχεία σου και προγραμμάτισε αλλαγή."));
            }
            Kind::DiskSlow => {
                g.row(&f.what, last);
                note(Level::Look, &format!("{}: {}", f.what, l.t("did not answer in time", "δεν απάντησε εγκαίρως")), l.t("Check its cable. If it goes on, the drive may be failing.", "Έλεγξε το καλώδιό του. Αν συνεχιστεί, ίσως χαλάει ο δίσκος."));
            }
            Kind::Hardware => {
                g.row(l.t("Hardware errors", "Σφάλματα υλικού"), last);
                note(Level::Look, l.t("Windows noted hardware errors", "Τα Windows κατέγραψαν σφάλματα υλικού"), l.t("Often the processor, the memory or their settings in the BIOS.", "Συχνά ο επεξεργαστής, η μνήμη ή οι ρυθμίσεις τους στο BIOS."));
            }
            Kind::Program => apps.row(&f.what, last),
        }
    }
    if g.rows.is_empty() {
        g.row(l.t("Blue screens, power losses, drive errors", "Μπλε οθόνες, απώλειες ρεύματος, σφάλματα δίσκων"), l.t("None", "Κανένα"));
    }
    s.groups.push(g);
    s.groups.push(apps);
    s.head = if serious == 0 { l.t("Nothing serious", "Τίποτα σοβαρό").into() } else { format!("{serious} {}", if serious == 1 { l.t("thing to look at", "θέμα για έλεγχο") } else { l.t("things to look at", "θέματα για έλεγχο") }) };
    s.sub = format!("{} {DAYS} {}", l.t("The last", "Οι τελευταίες"), l.t("days", "μέρες"));
    if serious == 0 {
        s.notes.insert(0, Note { level: Level::Good, title: l.t("No serious trouble lately", "Κανένα σοβαρό πρόβλημα τελευταία").into(), text: l.t("No blue screens, sudden power losses or drive errors in the last month.", "Χωρίς μπλε οθόνες, απώλειες ρεύματος ή σφάλματα δίσκων τον τελευταίο μήνα.").into() });
    }
}

/// What usually stands behind a blue screen.
fn blue(code: &str, l: Lang) -> &'static str {
    match code {
        "0x124" | "0x9C" => l.t("The hardware itself: heat, power, overclocking or a faulty part.", "Το ίδιο το υλικό: ζέστη, ρεύμα, υπερχρονισμός ή ελαττωματικό κομμάτι."),
        "0x1A" | "0x50" | "0x4E" | "0x12B" => l.t("Often the memory. Windows has a memory test.", "Συχνά η μνήμη. Τα Windows έχουν δοκιμή μνήμης."),
        "0x7A" | "0x77" | "0xF4" | "0xEF" | "0x7B" => l.t("Often the drive or its cable.", "Συχνά ο δίσκος ή το καλώδιό του."),
        "0x116" | "0x117" | "0x119" | "0x113" => l.t("The graphics card or its driver.", "Η κάρτα γραφικών ή ο οδηγός της."),
        "0x9F" | "0xD1" | "0xA" | "0x133" | "0x3B" | "0x7E" | "0x139" | "0xC4" | "0xC5" | "0x1E" => l.t("Usually a driver. Update those of recent devices.", "Συνήθως κάποιος οδηγός. Ενημέρωσε όσους ανήκουν σε πρόσφατες συσκευές."),
        _ => l.t("Search for this code to learn more.", "Αναζήτησε τον κωδικό για περισσότερα."),
    }
}

fn memory(p: &Pc, l: Lang, s: &mut Section) {
    let m = &p.mem;
    let full: Vec<_> = m.sticks.iter().filter(|x| x.mib > 0).collect();
    let size: u64 = full.iter().map(|x| x.mib << 20).sum();
    let kind = full.first().map_or("", |x| x.kind.as_str());
    let now = full.iter().map(|x| x.now).filter(|n| *n > 0).min().unwrap_or(0);
    let rated = full.iter().map(|x| x.rated).filter(|n| *n > 0).min().unwrap_or(0);
    let free = m.sticks.len() - full.len();
    s.head = format!("{} {}{}", bin(if size > 0 { size } else { m.total }, l), kind, if now > 0 { format!("-{now}") } else { String::new() }).trim().to_string();
    s.sub = if m.sticks.is_empty() { String::new() } else { format!("{} {} {} {}", full.len(), l.t("of", "από"), m.sticks.len(), l.t("slots used", "θέσεις γεμάτες")) };
    let mut g = Group::new(l.t("Memory", "Μνήμη"));
    g.row(l.t("Size", "Μέγεθος"), &s.head);
    g.row(l.t("Windows can use", "Διαθέσιμη στα Windows"), format!("{} GB", dec(m.total as f64 / (1u64 << 30) as f64, 1, l)));
    g.row(l.t("Speed now", "Ταχύτητα τώρα"), if now > 0 { format!("{now} MT/s") } else { String::new() });
    g.row(l.t("Speed they can reach", "Ταχύτητα που αντέχουν"), if rated > 0 { format!("{rated} MT/s") } else { String::new() });
    g.row(l.t("Free slots", "Ελεύθερες θέσεις"), if m.sticks.is_empty() { String::new() } else { free.to_string() });
    g.row(l.t("The board allows up to", "Η μητρική δέχεται έως"), if m.max_mib > 0 { bin(m.max_mib << 20, l) } else { String::new() });
    s.groups.push(g);
    for x in &full {
        let mut g = Group::new(if x.slot.is_empty() { l.t("Stick", "Μνήμη").to_string() } else { x.slot.clone() });
        g.row(l.t("Size", "Μέγεθος"), format!("{} {}", bin(x.mib << 20, l), x.kind));
        g.row(l.t("Maker", "Κατασκευαστής"), &x.maker);
        g.row(l.t("Model", "Μοντέλο"), &x.model);
        g.row(l.t("Speed", "Ταχύτητα"), if x.now > 0 { format!("{} MT/s", x.now) } else { String::new() });
        g.row(l.t("Voltage", "Τάση"), if x.mv > 0 { format!("{} V", dec(x.mv as f64 / 1000.0, 2, l)) } else { String::new() });
        g.row(l.t("Serial number", "Σειριακός αριθμός"), &x.serial);
        s.groups.push(g);
    }
    if now > 0 && rated > now + 50 {
        s.notes.push(Note { level: Level::Look, title: l.t("Slower than it could be", "Πιο αργή από όσο μπορεί").into(), text: format!("{} {now} {} {rated}. {}", l.t("It runs at", "Δουλεύει στα"), l.t("but can do", "αλλά αντέχει"), l.t("Look for XMP or EXPO in the BIOS.", "Ψάξε το XMP ή EXPO στο BIOS.")) });
    } else if now > 0 && rated > 0 {
        s.notes.push(Note { level: Level::Good, title: l.t("Running at full speed", "Δουλεύει σε πλήρη ταχύτητα").into(), text: l.t("Many PCs do not. This one does.", "Σε πολλούς υπολογιστές όχι. Σε αυτόν ναι.").into() });
    }
    if full.windows(2).any(|w| (&w[0].model, w[0].mib) != (&w[1].model, w[1].mib)) {
        s.notes.push(Note { level: Level::Info, title: l.t("Different sticks together", "Διαφορετικές μνήμες μαζί").into(), text: l.t("Usually fine. If the PC ever freezes, check this first.", "Συνήθως δεν πειράζει. Αν ο υπολογιστής κολλάει, κοίταξε πρώτα αυτό.").into() });
    }
    if full.len() == 1 && !p.board.laptop {
        s.notes.push(Note { level: Level::Look, title: l.t("Only one stick", "Μόνο μία μνήμη").into(), text: l.t("Two equal sticks are faster than one.", "Δύο ίδιες μνήμες είναι πιο γρήγορες από μία.").into() });
    }
    if free > 0 {
        let n = format!("{free} {}", if free == 1 { l.t("free slot", "ελεύθερη θέση") } else { l.t("free slots", "ελεύθερες θέσεις") });
        s.notes.push(Note { level: Level::Info, title: n, text: l.t("You can add memory without removing any.", "Μπορείς να προσθέσεις μνήμη χωρίς να βγάλεις καμία.").into() });
    }
}

fn board(p: &Pc, l: Lang, s: &mut Section) {
    let b = &p.board;
    s.head = format!("{} {}", maker(&b.maker), b.name).trim().to_string();
    let when = bios_month(&b.bios_date);
    s.sub = format!("BIOS {}{}", b.bios, when.map_or(String::new(), |w| format!(", {}", month(w, l))));
    let mut g = Group::new(l.t("Motherboard", "Μητρική"));
    g.row(l.t("Maker", "Κατασκευαστής"), &b.maker);
    g.row(l.t("Model", "Μοντέλο"), &b.name);
    g.row(l.t("System", "Σύστημα"), &b.system);
    g.row(l.t("Serial number", "Σειριακός αριθμός"), &b.serial);
    g.row(l.t("System serial number", "Σειριακός συστήματος"), &b.system_serial);
    s.groups.push(g);
    let mut g = Group::new("BIOS");
    g.row(l.t("Version", "Έκδοση"), &b.bios);
    g.row(l.t("Date", "Ημερομηνία"), when.map_or(String::new(), |w| month(w, l)));
    g.row(l.t("Maker", "Κατασκευαστής"), &b.bios_maker);
    s.groups.push(g);
    let mut g = Group::new(l.t("Fans", "Ανεμιστήρες"));
    for (i, r) in p.fans.iter().enumerate().filter(|f| *f.1 > 0) {
        g.row(&format!("{} {}", l.t("Fan plug", "Θύρα ανεμιστήρα"), i + 1), format!("{r} rpm"));
    }
    s.groups.push(g);
    if let Some((y, _)) = when {
        let age = date(p.taken).0 - y;
        if age >= 4 {
            s.notes.push(Note { level: Level::Info, title: l.t("The BIOS is old", "Το BIOS είναι παλιό").into(), text: format!("{} {y}. {}", l.t("From", "Από το"), l.t("The maker's page may have a newer one. Update only if something is wrong.", "Ίσως υπάρχει νεότερο στη σελίδα του κατασκευαστή. Άλλαξέ το μόνο αν υπάρχει πρόβλημα.")) });
        }
    }
}

fn graphics(p: &Pc, l: Lang, s: &mut Section) {
    if let Some(g) = p.gpus.first() {
        s.head = plain_gpu(&g.name);
        s.sub = if g.bytes >= 1 << 30 { format!("{} {}", vram(g.bytes, l), l.t("of its own memory", "δική της μνήμη")) } else { l.t("Uses the PC's memory", "Χρησιμοποιεί τη μνήμη του υπολογιστή").into() };
    }
    for g in &p.gpus {
        let mut r = Group::new(plain_gpu(&g.name));
        r.row(l.t("Own memory", "Δική της μνήμη"), if g.bytes > 0 { vram(g.bytes, l) } else { String::new() });
        r.row(l.t("Shared memory, up to", "Κοινή μνήμη, έως"), if g.shared > 0 { bin(g.shared, l) } else { String::new() });
        r.row(l.t("Driver", "Οδηγός"), &g.driver);
        r.row(l.t("Temperature", "Θερμοκρασία"), g.live.temp.map_or(String::new(), |t| format!("{t:.0} °C")));
        r.row(l.t("Fan", "Ανεμιστήρας"), g.live.fan.map(|f| format!("{f}%")).or(g.live.rpm.map(|r| format!("{r} rpm"))).unwrap_or_default());
        r.row(l.t("Power", "Κατανάλωση"), g.live.watts.map_or(String::new(), |w| format!("{} W", dec(w as f64, 0, l))));
        s.groups.push(r);
        if g.live.temp.is_some_and(|t| t >= 88.0) {
            s.notes.push(Note { level: Level::Look, title: l.t("The graphics card is hot", "Η κάρτα γραφικών ζεσταίνεται").into(), text: l.t("Clean the fans and check the air flow.", "Καθάρισε τους ανεμιστήρες και δες αν κυκλοφορεί αέρας.").into() });
        }
    }
    link_group(p, l, true, s);
    for (i, x) in p.screens.iter().enumerate() {
        let mut r = Group::new(format!("{} {}", l.t("Screen", "Οθόνη"), i + 1));
        r.row(l.t("Model", "Μοντέλο"), &x.name);
        r.row(l.t("Resolution", "Ανάλυση"), format!("{} × {}", x.w, x.h));
        r.row(l.t("Refresh rate", "Ανανέωση"), if x.hz > 1 { format!("{} Hz", x.hz) } else { String::new() });
        s.groups.push(r);
    }
}

pub fn disk_kind(d: &Disk, l: Lang) -> String {
    match (d.bus.as_str(), d.hdd) {
        ("USB", _) => "USB".into(),
        (_, true) => l.t("Hard disk", "Σκληρός δίσκος").into(),
        ("NVMe", _) => "NVMe SSD".into(),
        ("SATA", _) => "SATA SSD".into(),
        (b, _) => b.into(),
    }
}

pub fn letters(d: &Disk) -> String {
    d.volumes.iter().map(|v| format!("{}:", v.letter)).collect::<Vec<_>>().join(" ")
}

pub fn disk_notes(d: &Disk, l: Lang) -> Vec<Note> {
    let mut out = Vec::new();
    let mut add = |level, title: String, text: &str| out.push(Note { level, title: format!("{}: {title}", d.name), text: text.into() });
    if d.failing {
        add(Level::Bad, l.t("the drive reports a fault", "ο δίσκος δηλώνει βλάβη").into(), l.t("Copy your files from it now.", "Αντίγραψε τα αρχεία σου από αυτόν τώρα."));
    }
    if d.life.is_some_and(|x| x <= 10) {
        add(Level::Bad, format!("{}% {}", d.life.unwrap_or(0), l.t("of its life left", "ζωής απομένει")), l.t("Plan to replace it, and keep a backup.", "Προγραμμάτισε αλλαγή και κράτα αντίγραφα."));
    }
    if d.bus == "SATA" && d.errors.is_some_and(|x| x > 0) {
        add(Level::Look, l.t("damaged places on the disk", "χαλασμένα σημεία στον δίσκο").into(), l.t("Keep a backup and look at this number again in a week.", "Κράτα αντίγραφα και ξαναδές τον αριθμό σε μια εβδομάδα."));
    }
    if d.temp.is_some_and(|t| t >= d.warn_at.unwrap_or(if d.hdd { 55 } else { 75 })) {
        add(Level::Look, l.t("too hot", "πολύ ζεστός").into(), l.t("Check the air flow in the case.", "Έλεγξε τον αερισμό στο κουτί."));
    }
    if let Some(b) = &d.before {
        if let (Some(a), Some(n)) = (b.errors, d.errors)
            && n > a {
                out.push(Note { level: Level::Bad, title: format!("{}: {} {a} {} {n}", d.name, l.t("errors grew from", "τα σφάλματα αυξήθηκαν από"), l.t("to", "σε")), text: format!("{} {} {}. {}", l.t("In", "Μέσα σε"), b.days, l.t("days", "μέρες"), l.t("It is getting worse: copy your files from it.", "Χειροτερεύει: αντίγραψε τα αρχεία σου από αυτόν.")) });
            }
        if let (Some(a), Some(n)) = (b.life, d.life)
            && a >= n + 3 {
                // At this pace, how long will the rest last?
                let years = n as f32 / (a - n) as f32 * b.days as f32 / 365.0;
                out.push(Note { level: if years < 2.0 { Level::Look } else { Level::Info }, title: format!("{}: {}% {} {} {}", d.name, a - n, l.t("wear in", "φθορά σε"), b.days, l.t("days", "μέρες")), text: format!("{} {} {}.", l.t("At this pace the rest lasts about", "Με αυτόν τον ρυθμό το υπόλοιπο φτάνει για περίπου"), dec(years as f64, 1, l), l.t("years", "χρόνια")) });
            }
    }
    if d.hdd && d.hours.is_some_and(|h| h >= 50_000) {
        let years = d.hours.unwrap_or(0) / 8766;
        out.push(Note { level: Level::Info, title: format!("{}: {years} {}", d.name, l.t("years of work", "χρόνια δουλειάς")), text: l.t("Hard disks wear out with time. Keep a backup of what is on it.", "Οι σκληροί δίσκοι φθείρονται με τα χρόνια. Κράτα αντίγραφο όσων έχει.").into() });
    }
    for v in d.volumes.iter().filter(|v| !d.removable && v.total > 20_000_000_000 && v.free * 10 < v.total) {
        out.push(Note { level: Level::Look, title: format!("{} {}: {}", l.t("Drive", "Ο δίσκος"), v.letter, l.t("is almost full", "είναι σχεδόν γεμάτος")), text: format!("{} {} {}.", drive(v.free, l), l.t("free of", "ελεύθερα από"), drive(v.total, l)) });
    }
    out
}

fn drives(p: &Pc, l: Lang, s: &mut Section) {
    let fixed: Vec<&Disk> = p.disks.iter().filter(|d| !d.removable).collect();
    let total: u64 = fixed.iter().map(|d| d.bytes).sum();
    s.head = format!("{} {}, {}", fixed.len(), if fixed.len() == 1 { l.t("drive", "δίσκος") } else { l.t("drives", "δίσκοι") }, drive(total, l));
    let n = |f: &dyn Fn(&Disk) -> bool| fixed.iter().filter(|d| f(d)).count();
    s.sub = [(n(&|d| d.bus == "NVMe"), "NVMe"), (n(&|d| d.bus != "NVMe" && !d.hdd), "SATA SSD"), (n(&|d| d.hdd), l.t("hard disk", "σκληρός"))].iter().filter(|x| x.0 > 0).map(|x| format!("{} {}", x.0, x.1)).collect::<Vec<_>>().join(", ");
    for d in &p.disks {
        let mut g = Group::new(d.name.clone());
        g.row(l.t("Kind", "Είδος"), disk_kind(d, l));
        g.row(l.t("Size", "Μέγεθος"), drive(d.bytes, l));
        for v in &d.volumes {
            let name = if v.label.is_empty() { format!("{}:", v.letter) } else { format!("{}: {}", v.letter, v.label) };
            g.row(&name, format!("{} {} {}", drive(v.free, l), l.t("free of", "ελεύθερα από"), drive(v.total, l)));
        }
        g.row(l.t("Temperature", "Θερμοκρασία"), d.temp.map_or(String::new(), |t| format!("{t} °C")));
        g.row(l.t("Life left", "Ζωή που απομένει"), d.life.map_or(String::new(), |x| format!("{x}%")));
        g.row(l.t("Written so far", "Γράφτηκαν ως τώρα"), d.written.map_or(String::new(), |b| drive(b, l)));
        if let Some(b) = &d.before {
            if let (Some(a), Some(n)) = (b.life, d.life) {
                g.row(&format!("{} {} {}", l.t("Wear in", "Φθορά σε"), b.days, l.t("days", "μέρες")), format!("{}%", a.saturating_sub(n)));
            }
            if let (Some(a), Some(n)) = (b.written, d.written) {
                g.row(l.t("Written each day, about", "Γράφονται τη μέρα, περίπου"), drive(n.saturating_sub(a) / b.days.max(1), l));
            }
        }
        g.row(l.t("Hours on", "Ώρες λειτουργίας"), d.hours.map_or(String::new(), |h| h.to_string()));
        g.row(l.t("Times switched on", "Φορές που άνοιξε"), d.cycles.map_or(String::new(), |h| h.to_string()));
        g.row(l.t("Errors", "Σφάλματα"), d.errors.map_or(String::new(), |h| h.to_string()));
        g.row(l.t("Firmware", "Υλικολογισμικό"), &d.firmware);
        g.row(l.t("Serial number", "Σειριακός αριθμός"), &d.serial);
        s.groups.push(g);
        s.notes.extend(disk_notes(d, l));
    }
    link_group(p, l, false, s);
    if !p.admin && p.disks.iter().any(|d| d.bus == "SATA") {
        s.notes.push(Note { level: Level::Info, title: l.t("SATA drives: no health yet", "Δίσκοι SATA: χωρίς υγεία για την ώρα").into(), text: l.t("Windows shows it only to administrators.", "Τα Windows τη δείχνουν μόνο σε διαχειριστή.").into() });
    }
}

fn is_card(d: &&Device) -> bool {
    !d.bluetooth
}

fn sound(p: &Pc, l: Lang, s: &mut Section) {
    let cards: Vec<&Device> = p.sounds.iter().filter(is_card).collect();
    // The board's own sound first; screens, webcams and graphics cards bring some too.
    // Windows' general name is translated ("Συσκευή High Definition Audio").
    let own = |d: &&&Device| {
        let n = d.name.to_lowercase();
        ["realtek", "high definition audio", "conexant", "synaptics", "cirrus", "sound blaster"].iter().any(|w| n.contains(w)) && !["nvidia", "amd", "intel(r) display"].iter().any(|w| n.contains(w))
    };
    let main = cards.iter().find(own).or(cards.iter().find(|d| d.name.to_lowercase().contains("audio"))).or(cards.first());
    s.head = main.map_or(l.t("No sound device", "Καμία συσκευή ήχου").into(), |d| d.name.replace("(R)", ""));
    let more = cards.len().saturating_sub(1);
    s.sub = match more {
        0 => String::new(),
        1 => l.t("and 1 more device", "και 1 ακόμη συσκευή").into(),
        n => format!("{} {n} {}", l.t("and", "και"), l.t("more devices", "ακόμη συσκευές")),
    };
    let mut g = Group::new(l.t("In this PC", "Σε αυτόν τον υπολογιστή"));
    cards.iter().for_each(|d| g.row(&d.name, &d.maker));
    s.groups.push(g);
    let mut g = Group::new("Bluetooth");
    p.sounds.iter().filter(|d| d.bluetooth).for_each(|d| g.row(&d.name, l.t("paired", "συζευγμένο")));
    s.groups.push(g);
}

fn network(p: &Pc, l: Lang, s: &mut Section) {
    let n = p.nets.iter().find(|n| n.real && n.up).or(p.nets.iter().find(|n| n.real));
    match n {
        Some(n) => {
            s.head = n.what.replace("(R)", "").replace("(TM)", "").replace(" Family Controller", "");
            s.sub = if n.up { format!("{}, {}", l.t("Connected", "Συνδεδεμένο"), bits(n.bits, l)) } else { l.t("Not connected", "Χωρίς σύνδεση").into() };
        }
        None => s.head = l.t("No network card", "Καμία κάρτα δικτύου").into(),
    }
    for n in &p.nets {
        let mut g = Group::new(if n.name.is_empty() { n.what.clone() } else { n.name.clone() });
        g.row(l.t("Device", "Συσκευή"), &n.what);
        g.row(l.t("Kind", "Είδος"), if !n.real { l.t("Virtual", "Εικονική") } else if n.wifi { "Wi-Fi" } else { l.t("Cable", "Καλώδιο") });
        g.row(l.t("State", "Κατάσταση"), if n.up { l.t("Connected", "Συνδεδεμένο") } else { l.t("Not connected", "Χωρίς σύνδεση") });
        g.row(l.t("Speed", "Ταχύτητα"), if n.bits > 0 { bits(n.bits, l) } else { String::new() });
        g.row(l.t("Address", "Διεύθυνση"), n.ip.iter().find(|a| a.contains('.')).cloned().unwrap_or_default());
        g.row(l.t("Router", "Router"), n.gateway.first().cloned().unwrap_or_default());
        g.row("DNS", n.dns.iter().take(2).cloned().collect::<Vec<_>>().join(", "));
        g.row("MAC", &n.mac);
        s.groups.push(g);
    }
}

fn class(c: &str, l: Lang) -> &str {
    match c {
        "Monitor" => l.t("Screens", "Οθόνες"),
        "Keyboard" => l.t("Keyboards", "Πληκτρολόγια"),
        "Mouse" => l.t("Mice", "Ποντίκια"),
        "Camera" | "Image" => l.t("Cameras and scanners", "Κάμερες και σαρωτές"),
        "PrintQueue" => l.t("Printers", "Εκτυπωτές"),
        "WPD" => l.t("Phones and sticks", "Κινητά και στικάκια"),
        "HIDClass" => l.t("Controllers and buttons", "Χειριστήρια και κουμπιά"),
        "Net" => l.t("Network", "Δίκτυο"),
        "Ports" => l.t("Ports", "Θύρες"),
        "CDROM" => l.t("Optical drives", "Οπτικοί δίσκοι"),
        "Biometric" => l.t("Fingerprint and face", "Δαχτυλικό και πρόσωπο"),
        c => c,
    }
}

fn devices(p: &Pc, l: Lang, s: &mut Section) {
    let bad: Vec<&Device> = p.devices.iter().chain(&p.sounds).filter(|d| d.problem != 0).collect();
    s.head = format!("{} {}", p.devices.len(), l.t("devices", "συσκευές"));
    s.sub = if bad.is_empty() { l.t("No problems", "Κανένα πρόβλημα").into() } else { format!("{} {}", bad.len(), l.t("with a problem", "με πρόβλημα")) };
    for d in &bad {
        s.notes.push(Note { level: Level::Look, title: d.name.clone(), text: format!("{} {}. {}", l.t("Windows reports problem", "Τα Windows αναφέρουν πρόβλημα"), d.problem, if d.problem == 28 { l.t("Its driver is missing.", "Λείπει ο οδηγός της.") } else { "" }).trim().to_string() });
    }
    for k in ["Monitor", "Keyboard", "Mouse", "Camera", "Image", "PrintQueue", "CDROM", "Bluetooth", "WPD", "Biometric", "Ports", "Net", "USB", "HIDClass"] {
        let mut names: Vec<(&String, usize)> = Vec::new();
        for d in p.devices.iter().filter(|d| d.class == k && d.problem == 0) {
            match names.iter_mut().find(|n| n.0 == &d.name) {
                Some(n) => n.1 += 1,
                None => names.push((&d.name, 1)),
            }
        }
        let mut g = Group::new(class(k, l));
        for (n, c) in names {
            let m = p.devices.iter().find(|d| &d.name == n).map_or("", |d| d.maker.as_str());
            g.row(n, if c > 1 { format!("{m} ×{c}") } else if m.is_empty() { "–".into() } else { m.to_string() });
        }
        s.groups.push(g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::*;

    fn stick(model: &str, mib: u64, rated: u32, now: u32) -> Stick {
        Stick { model: model.into(), mib, rated, now, kind: "DDR5".into(), slot: "A".into(), ..Default::default() }
    }
    fn mem(sticks: Vec<Stick>) -> Section {
        section(&Pc { mem: Mem { sticks, ..Default::default() }, ..Default::default() }, Part::Memory, Lang::En)
    }

    #[test]
    fn memory_advice() {
        let s = mem(vec![stick("a", 16384, 6000, 4800), stick("a", 16384, 6000, 4800)]);
        assert_eq!((s.head.as_str(), s.sub.as_str(), s.worst()), ("32 GB DDR5-4800", "2 of 2 slots used", Level::Look));
        assert!(s.notes[0].text.contains("XMP"));
        let s = mem(vec![stick("a", 16384, 6000, 6000), stick("b", 16384, 6000, 6000), stick("", 0, 0, 0)]);
        let t: Vec<&str> = s.notes.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(t, ["Running at full speed", "Different sticks together", "1 free slot"]);
        assert_eq!(mem(vec![stick("a", 8192, 3200, 3200)]).worst(), Level::Look);
    }

    #[test]
    fn drive_advice() {
        let v = |free| Volume { letter: "C".into(), total: 1_000_000_000_000, free, ..Default::default() };
        let d = Disk { name: "X".into(), bus: "NVMe".into(), volumes: vec![v(41_000_000_000)], life: Some(98), temp: Some(49), warn_at: Some(82), ..Default::default() };
        let n = disk_notes(&d, Lang::En);
        assert_eq!((n.len(), n[0].title.as_str(), n[0].text.as_str()), (1, "Drive C: is almost full", "41 GB free of 1 TB."));
        assert!(disk_notes(&Disk { volumes: vec![v(500_000_000_000)], ..d.clone() }, Lang::En).is_empty());
        let old = Disk { hdd: true, hours: Some(119_411), volumes: vec![], ..Disk::default() };
        assert!(disk_notes(&old, Lang::En)[0].title.contains("13 years"));
        let bad = Disk { failing: true, life: Some(3), temp: Some(90), volumes: vec![], ..d };
        assert_eq!(disk_notes(&bad, Lang::El).iter().filter(|n| n.level == Level::Bad).count(), 2);
        assert_eq!(disk_notes(&bad, Lang::El).len(), 3);
    }

    #[test]
    fn processor_advice() {
        let cpu = |family: &str, temp, peak| section(&Pc { cpu: Cpu { family: family.into(), temp, peak, limit: temp.map(|_| 100.0), ..Default::default() }, ..Default::default() }, Part::Cpu, Lang::En);
        let i = "Intel64 Family 6 Model 183 Stepping 1";
        assert!(cpu(i, None, None).notes[0].text.contains("PawnIO"));
        assert!(cpu("AMD64 Family 25", None, None).notes[0].text.contains("PawnIO"));
        assert!(cpu("AMD64 Family 21", None, None).notes[0].text.contains("Ryzen"));
        assert_eq!(cpu(i, Some(60.0), Some(80.0)).worst(), Level::Good);
        assert_eq!(cpu(i, Some(60.0), Some(98.0)).worst(), Level::Look, "the peak counts, not only now");
    }

    #[test]
    fn trouble_and_wear() {
        use crate::hw::events::{Fault, Kind, Trouble};
        let see = |list| section(&Pc { trouble: Trouble { read: true, list, updated: 1 }, ..Default::default() }, Part::Trouble, Lang::En);
        let f = |kind, what: &str| Fault { kind, what: what.into(), count: 2, last: 1_797_010_474 };
        assert_eq!((see(vec![]).worst(), see(vec![]).head.as_str()), (Level::Good, "Nothing serious"));
        assert_eq!(see(vec![f(Kind::DiskSlow, ""), f(Kind::Program, "a.exe")]).worst(), Level::Good, "a drive that is gone is no reason to worry");
        assert_eq!(see(vec![f(Kind::DiskBad, "Samsung")]).worst(), Level::Bad);
        let s = see(vec![f(Kind::BlueScreen, "0x124"), f(Kind::PowerLoss, "")]);
        assert_eq!(s.head, "2 things to look at");
        assert!(s.notes[0].title == "Blue screen 0x124: 2 times" && s.notes[0].text.contains("hardware"));
        let d = |errors, life| Disk { name: "X".into(), errors: Some(errors), life: Some(life), before: Some(Before { days: 100, life: Some(90), errors: Some(1), written: None }), bus: "NVMe".into(), ..Default::default() };
        assert!(disk_notes(&d(1, 89), Lang::En).is_empty());
        assert_eq!(disk_notes(&d(4, 89), Lang::En)[0].level, Level::Bad);
        assert_eq!(disk_notes(&d(1, 60), Lang::En)[0].level, Level::Look, "half a year left at this pace");
    }

    #[test]
    fn numbers() {
        assert_eq!(drive(2_000_398_934_016, Lang::En), "2 TB");
        assert_eq!(drive(1_500_000_000_000, Lang::El), "1,5 TB");
        assert_eq!(drive(999_860_912_128, Lang::En), "1 TB");
        assert_eq!(bin(6_244_270_080, Lang::En), "5.8 GB");
        assert_eq!(vram(6_244_270_080, Lang::En), "6 GB");
        assert_eq!(vram(134_217_728, Lang::En), "128 MB");
        assert_eq!(bin(34_603_008, Lang::En), "33 MB");
        assert_eq!(date(1_798_122_863), (2026, 12, 24));
        assert_eq!(date(951_782_400), (2000, 2, 29));
        assert_eq!(span(86_400, Lang::El), "1 μέρα");
        assert_eq!(bios_month("09/11/2026"), Some((2026, 9)));
        assert_eq!(bios_month("x"), None);
    }

    #[test]
    fn an_unreadable_pc_does_not_panic() {
        for l in [Lang::El, Lang::En] {
            assert_eq!(all(&Pc::default(), l).len(), 10);
        }
    }

    #[test]
    fn private_details_stay_out() {
        let mut p = Pc::default();
        p.os.computer = "SECRET-PC".into();
        p.os.user = "SECRET-USER".into();
        p.board.serial = "SECRET-1".into();
        p.board.system_serial = "SECRET-2".into();
        p.mem.sticks.push(Stick { serial: "SECRET-3".into(), mib: 1, ..Default::default() });
        p.disks.push(Disk { serial: "SECRET-4".into(), volumes: vec![Volume { label: "SECRET-5".into(), ..Default::default() }], ..Default::default() });
        p.nets.push(Net { name: "SECRET-6".into(), ip: vec!["SECRET-7".into()], gateway: vec!["SECRET-8".into()], dns: vec!["SECRET-9".into()], mac: "SECRET-10".into(), ..Default::default() });
        p.sounds.push(Device { name: "SECRET-11".into(), class: "MEDIA".into(), bluetooth: true, ..Default::default() });
        p.devices.push(Device { name: "SECRET-12".into(), class: "WPD".into(), ..Default::default() });
        let text = |p: &Pc| serde_json::to_string(p).unwrap() + &format!("{:?}", all(p, Lang::En));
        assert!(!text(&p.without_private(false, false, false)).contains("SECRET"));
        assert_eq!(text(&p.without_private(true, true, true)), text(&p));
    }
}
