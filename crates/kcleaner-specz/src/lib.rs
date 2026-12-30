//! What is inside the computer and whether it is well: the engine of SpecZ 0.5.2, without its window.
//!
//! Copyright (c) 2026 Nosfer82, https://github.com/Nosfer82/SpecZ. What is different here: `settings.rs` keeps only the
//! language and the folder, and `hw/pawn.rs` marks the driver as KCleaner's, so that SpecZ and KCleaner do not remove
//! each other's.

pub mod cool;
pub mod describe;
pub mod hw;
pub mod report;
pub mod settings;
pub mod stick;
pub mod watch;
