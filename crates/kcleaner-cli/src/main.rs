//! KCleaner for the command line and for scheduled tasks.

use kcleaner_core::rules::{Bases, Rule, builtin};
use kcleaner_core::startup::startup_entries;
use kcleaner_core::system::programs;
use kcleaner_core::{clean, history, human, win};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

const HELP: &str = "\
Χρήση:
  kcleaner-cli list                 όλοι οι κανόνες (* = προεπιλογή)
  kcleaner-cli analyze [ID ...]     τι θα σβηνόταν, χωρίς να σβηστεί τίποτα
  kcleaner-cli files ID             τα αρχεία ενός κανόνα
  kcleaner-cli clean ID ... --yes   οριστική διαγραφή
  kcleaner-cli startup              τι ανοίγει μαζί με τα Windows
  kcleaner-cli programs             εγκατεστημένα προγράμματα

Αντί για ID γράψε default για όλες τις προεπιλογές.";

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(mut args: Vec<String>) -> Result<(), String> {
    let confirmed = args.iter().any(|a| a == "--yes");
    args.retain(|a| a != "--yes");
    let command = if args.is_empty() { String::new() } else { args.remove(0) };
    let rules = builtin();
    let chosen = choose(&rules, &args)?;
    let bases = Bases::system().ok_or("Τα Windows δεν έδωσαν τους φακέλους του χρήστη")?;
    let go = AtomicBool::new(false);
    let analyze = |rule: &Rule| clean::analyze(rule, &bases, clean::now(), &go);
    match command.as_str() {
        "list" => rules.iter().for_each(|r| println!("{} {:26} {}", if r.default { '*' } else { ' ' }, r.id, r.name)),
        "analyze" => {
            let all = if chosen.is_empty() { rules.iter().collect() } else { chosen };
            let mut total = 0;
            for rule in all {
                let found = analyze(rule);
                total += found.bytes;
                // Without this, a folder that only an administrator can read looks empty.
                let note = match found.unreadable {
                    0 => String::new(),
                    n => format!("  ({n} φάκελοι δεν διαβάζονται)"),
                };
                println!("{:26} {:>10}  {:>7} αρχεία{note}", rule.id, human(found.bytes), found.count);
            }
            println!("{:26} {:>10}", "Σύνολο", human(total));
        }
        "startup" => {
            for e in startup_entries() {
                let (state, missing) = (if e.enabled { "ναι" } else { "όχι" }, if e.missing { "  (λείπει το αρχείο)" } else { "" });
                println!("{state}  {:?}  {}  [{}]{missing}\n     {}", e.kind, e.name, e.publisher, e.command);
            }
        }
        "programs" => {
            for p in programs() {
                let notes = [(p.is_store(), "Store"), (p.quiet, "σιωπηλά"), (p.broken, "λείπει ο απεγκαταστάτης")];
                let notes: Vec<_> = notes.iter().filter(|n| n.0).map(|n| n.1).collect();
                println!("{:>10}  {}  {}  [{}]", human(p.bytes), p.name, p.version, notes.join(", "));
            }
        }
        "files" if !chosen.is_empty() => {
            for item in chosen.into_iter().flat_map(|r| analyze(r).items) {
                println!("{:>10}  {}", human(item.size), item.path.display());
            }
        }
        "clean" if !chosen.is_empty() => {
            if !confirmed {
                return Err("Η διαγραφή είναι οριστική. Δες πρώτα το analyze και μετά πρόσθεσε --yes.".into());
            }
            for rule in chosen {
                if rule.admin && !win::is_elevated() {
                    println!("{:26} χρειάζεται δικαιώματα διαχειριστή", rule.id);
                    continue;
                }
                let report = clean::clean(rule, &analyze(rule), &go);
                if report.deleted > 0 {
                    history::record(&bases, "Καθαρισμός", report.freed, &format!("{} ({} αρχεία)", rule.name, report.deleted));
                }
                match (&report.blocked_by, &report.error) {
                    (Some(program), _) => println!("{:26} παραλείφθηκε: τρέχει το {program}", rule.id),
                    (_, Some(error)) => println!("{:26} σφάλμα: {error}", rule.id),
                    _ if report.deleted == 0 => println!("{:26} δεν σβήστηκε τίποτα", rule.id),
                    _ => println!(
                        "{:26} {:>10}  σβήστηκαν {}, έμειναν {}",
                        rule.id,
                        human(report.freed),
                        report.deleted,
                        report.in_use + report.denied + report.skipped
                    ),
                }
            }
        }
        _ => println!("{HELP}"),
    }
    Ok(())
}

fn choose<'a>(rules: &'a [Rule], ids: &[String]) -> Result<Vec<&'a Rule>, String> {
    if let Some(unknown) = ids.iter().find(|id| *id != "default" && !rules.iter().any(|r| r.id == **id)) {
        return Err(format!("Άγνωστος κανόνας: {unknown}"));
    }
    let wanted = |r: &&Rule| ids.contains(&r.id) || r.default && ids.iter().any(|i| i == "default");
    Ok(rules.iter().filter(wanted).collect())
}
