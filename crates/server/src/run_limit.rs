//! How many Orbis may work at once (Settings > General, `GET /api/run-limit`): the number that
//! counts, and the one recommended for the computer the Orbis run on.
//!
//! A number chosen in the app (`maxConcurrentRuns` in the settings) wins. Without one the server
//! keeps `MAX_CONCURRENT_RUNS` (default 2), so an update changes nothing on its own.

use crate::computer::Kind;
use crate::runner::App;
use serde_json::{Value, json};
use std::time::Duration;

const GIB: u64 = 1 << 30;
/// What the computer itself needs next to the Orbis: a server or VM, and a Mac somebody works on.
const RESERVE: u64 = GIB;
const RESERVE_MAC: u64 = 4 * GIB;

/// The number that counts: the chosen one, else what the server was started with.
pub fn effective(settings: &Value, start: usize) -> usize {
    settings["maxConcurrentRuns"]
        .as_u64()
        .and_then(|chosen| usize::try_from(chosen).ok())
        .filter(|chosen| *chosen > 0)
        .unwrap_or(start)
}

/// A memory size as Docker writes it (`2g`, `512m`, `1.5g`, bytes without a unit).
fn bytes(text: &str) -> Option<u64> {
    let text = text.trim().to_ascii_lowercase();
    let text = text.strip_suffix('b').unwrap_or(&text);
    let (number, unit) = match text.char_indices().next_back()? {
        (at, 'k') => (&text[..at], 1 << 10),
        (at, 'm') => (&text[..at], 1 << 20),
        (at, 'g') => (&text[..at], GIB),
        _ => (text, 1),
    };
    let number: f64 = number.parse().ok()?;
    (number.is_finite() && number > 0.0).then_some((number * unit as f64) as u64)
}

/// As many Orbis as both the cores and the memory have room for, each with the share a sandbox
/// gets (`SANDBOX_CPUS`, `SANDBOX_MEMORY`), at least one. Memory counts in whole GiB: an "8 GB"
/// computer reports a little less.
fn recommend(cores: u32, memory: u64, cpus_each: f64, memory_each: u64, reserve: u64) -> u64 {
    let memory = (memory.saturating_add(GIB / 2) / GIB) * GIB;
    let by_cpu = (f64::from(cores) / cpus_each) as u64;
    let by_memory = memory.saturating_sub(reserve) / memory_each.max(1);
    by_cpu.min(by_memory).max(1)
}

/// The answer of `GET /api/run-limit`. Blocking: asks the computer of the Orbis, which can be
/// another machine. `recommended` is null while that one does not say what it has.
pub fn state(app: &App) -> Value {
    let found = app.pc.resources(Duration::from_secs(5)).ok();
    let settings = app.settings();
    let recommended = found.map(|(cores, memory)| {
        recommend(
            cores,
            memory,
            app.cfg.sandbox_cpus.parse().unwrap_or(1.0),
            bytes(&app.cfg.sandbox_memory).unwrap_or(2 * GIB),
            if app.pc.kind == Kind::Mac {
                RESERVE_MAC
            } else {
                RESERVE
            },
        )
    });
    json!({
        "limit": effective(&settings, app.cfg.max_concurrent_runs),
        "chosen": settings["maxConcurrentRuns"].as_u64(),
        "serverDefault": app.cfg.max_concurrent_runs,
        "recommended": recommended,
        // Above twice the recommendation the app warns. The number is still saved.
        "warnAbove": recommended.map(|n| n.saturating_mul(2)),
        "cores": found.map(|(cores, _)| cores),
        "memoryGb": found.map(|(_, memory)| memory.saturating_add(GIB / 2) / GIB),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_number_wins_over_the_start_value() {
        assert_eq!(effective(&json!({"maxConcurrentRuns": null}), 4), 4);
        assert_eq!(effective(&json!({}), 4), 4);
        assert_eq!(effective(&json!({"maxConcurrentRuns": 1}), 4), 1);
        assert_eq!(effective(&json!({"maxConcurrentRuns": 500}), 4), 500);
    }

    #[test]
    fn docker_memory_sizes() {
        assert_eq!(bytes("2g"), Some(2 * GIB));
        assert_eq!(bytes("2GB"), Some(2 * GIB));
        assert_eq!(bytes("512m"), Some(512 << 20));
        assert_eq!(bytes("1.5g"), Some(GIB + GIB / 2));
        assert_eq!(bytes("1024"), Some(1024));
        assert_eq!(bytes("g"), None);
        assert_eq!(bytes("0"), None);
        assert_eq!(bytes(""), None);
    }

    #[test]
    fn the_recommendation_follows_the_smaller_of_cores_and_memory() {
        // A small server reports a little less than its 8 GB: 2 cores hold it at 2.
        let small = 7_900_000_000;
        assert_eq!(recommend(2, small, 1.0, 2 * GIB, RESERVE), 2);
        // Half a core each: now the memory holds it, at (8 - 1) / 2.
        assert_eq!(recommend(2, small, 0.5, 2 * GIB, RESERVE), 3);
        // A Mac keeps 4 GB for its user.
        assert_eq!(recommend(10, 16 * GIB, 1.0, 2 * GIB, RESERVE_MAC), 6);
        assert_eq!(recommend(64, 256 * GIB, 1.0, 2 * GIB, RESERVE), 64);
        // Too small for one still gets one.
        assert_eq!(recommend(1, GIB, 2.0, 2 * GIB, RESERVE), 1);
    }
}
