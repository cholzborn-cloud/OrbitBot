//! The time zone of the server. On the user's own Mac it follows the Mac: without `TZ` every clock of
//! this process reads `/etc/localtime`, also after a journey. Elsewhere `TZ` says it.

use crate::db::Report;
use crate::runner::App;
use serde_json::json;
use std::sync::Arc;

/// The zone the server had at its last look (`follow`).
const LAST: &str = "zone";

fn system() -> Option<String> {
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let (_, zone) = link.to_str()?.split_once("zoneinfo/")?;
    Some(zone.to_string())
}

/// Whether the server follows the computer: `set` is the `TZ` it was started with.
fn follows(mac: bool, set: &str, system: Option<&str>) -> bool {
    mac && system.is_some_and(|zone| set.is_empty() || set == zone)
}

/// Settles `TZ`. Only while the process has a single thread.
pub fn at_start(mac: bool) {
    let set = std::env::var("TZ").unwrap_or_default();
    if follows(mac, &set, system().as_deref()) {
        // The app starts its server with the zone of that moment.
        unsafe { std::env::remove_var("TZ") };
    } else if set.is_empty() {
        // Routines and the date in prompts use the server's local time.
        unsafe { std::env::set_var("TZ", "Europe/Berlin") };
    }
}

/// The zone now, for what the server starts and for the app.
pub fn current() -> Option<String> {
    std::env::var("TZ")
        .ok()
        .filter(|zone| !zone.is_empty())
        .or_else(system)
}

/// The computer is in `zone`. When it was in another one before, the schedules without a zone of their
/// own keep that one, as those from the editor do: no routine moves by itself. One-time routines are
/// moments and stay anyway.
pub fn follow(app: &Arc<App>, zone: &str) {
    let last = app.db.meta(LAST);
    if last.as_deref() == Some(zone) {
        return;
    }
    // A schedule in a zone nobody knows would never run.
    let known = last.filter(|last| {
        crate::cron::next_run(&format!("CRON_TZ={last} 0 0 * * *"), &chrono::Local::now()).is_some()
    });
    let Some(kept) = app
        .db
        .change_zone(LAST, known.as_deref(), zone)
        .report("follow the time zone")
    else {
        return; // the next tick tries again
    };
    let Some(last) = known.filter(|_| kept > 0) else {
        return;
    };
    for bot in app.db.bots() {
        app.send(json!({ "type": "routinesChanged", "botId": bot.id }));
    }
    let bots = app.db.bots();
    let Some(bot) = bots.iter().find(|b| b.primary).or(bots.first()) else {
        return;
    };
    let text = if app.language() == "Englisch" {
        format!("Your Mac is now in {zone}. Your routines so far keep the time of {last}.")
    } else {
        format!(
            "Dein Mac ist jetzt in {zone}. Bisherige Routinen laufen weiter nach der Zeit von {last}."
        )
    };
    let title = app.tr("Neue Zeitzone", "New time zone");
    app.add_card(
        &bot.id,
        json!({ "kind": "line", "icon": "clock", "title": title, "text": text }),
    )
    .report("say that the time zone changed");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::RoutinePatch;

    #[test]
    fn the_server_on_the_mac_follows_it_and_no_other_one() {
        let berlin = Some("Europe/Berlin");
        assert!(
            follows(true, "Europe/Berlin", berlin),
            "as the app starts it"
        );
        assert!(follows(true, "", berlin));
        assert!(!follows(true, "Asia/Tokyo", berlin), "somebody chose it");
        assert!(!follows(false, "Europe/Berlin", berlin));
        assert!(!follows(false, "", berlin) && !follows(true, "", None));
    }

    #[test]
    fn a_journey_moves_no_routine() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        let add = |patch| {
            app.db
                .add_routine(&bot.id, &crate::short_id(), "Los", patch)
                .unwrap()
                .id
        };
        let cron = |text: &str| RoutinePatch {
            cron: Some(text.into()),
            ..Default::default()
        };
        let bare = add(cron("0 7 * * *"));
        let own = add(cron("CRON_TZ=Asia/Tokyo 0 7 * * *"));
        let moment = crate::db::now() + 3_600_000;
        let once = add(RoutinePatch {
            once_at: Some(Some(moment)),
            ..Default::default()
        });
        let crons = || [&bare, &own].map(|id| app.db.routine(id).unwrap().cron);
        follow(&app, "Europe/Berlin");
        assert_eq!(crons()[0], "0 7 * * *", "the first look only remembers");
        follow(&app, "America/New_York");
        let kept = [
            "CRON_TZ=Europe/Berlin 0 7 * * *",
            "CRON_TZ=Asia/Tokyo 0 7 * * *",
        ];
        assert_eq!(crons(), kept);
        // What is new there belongs there, and the way home changes nothing of the old ones.
        let new = add(cron("0 9 * * *"));
        follow(&app, "Europe/Berlin");
        assert_eq!(crons(), kept);
        assert_eq!(
            app.db.routine(&new).unwrap().cron,
            "CRON_TZ=America/New_York 0 9 * * *"
        );
        let once = app.db.routine(&once).unwrap();
        assert!(once.once_at == Some(moment) && once.cron.is_empty());
        let lines = app.db.messages_page(&bot.id, None, 50, None);
        assert_eq!(lines.iter().filter(|m| m.card.is_some()).count(), 2);
    }
}
