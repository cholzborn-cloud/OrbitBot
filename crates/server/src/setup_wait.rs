//! A new server still builds the computer of the Orbis while the user may already write: the turns wait for
//! it, and a setup that gave up says so. What starts without the user waits elsewhere (`may_start_alone`).

use super::*;
use crate::computer::Kind;

/// How often a waiting queue looks at the setup. A stop or a pause is shown at once, whatever this says.
const LOOK: Duration = Duration::from_secs(1);

/// The chat (Orbi or group) whose user already knows that the computer is still set up.
fn told_key(chat: &str) -> String {
    format!("setupWait:{chat}")
}

impl App {
    /// The progress of the setup while this server never had a computer for the Orbis. `None` on every other
    /// one, also while an update builds the image again: the old image works until the new one is there.
    fn first_setup(&self) -> Option<Value> {
        if self.pc.kind != Kind::Docker {
            return None;
        }
        let setup = self.background_setup()?;
        (!self.computer_built()).then_some(setup)
    }

    /// The setup of a new server gave up: "Nochmal versuchen" starts it again first.
    pub fn first_setup_failed(&self) -> bool {
        self.first_setup().is_some_and(|s| s["state"] == "failed")
    }

    /// Holds the queue of an Orbi while a new server builds its computer. The turns stay queued, so a stop
    /// drops them and a restart finds them again.
    pub(super) async fn wait_for_setup(self: &Arc<Self>, bot_id: &str) {
        if self.first_setup().is_none() {
            return;
        }
        self.programs_ready().await;
        let mut waited = false;
        while !self.closing.load(Ordering::SeqCst)
            && self.first_setup().is_some_and(|s| s["state"] != "failed")
        {
            let waiting: Vec<Message> = match self.state().get(bot_id) {
                Some(state) if !state.held() => state.queue.iter().cloned().collect(),
                _ => Vec::new(),
            };
            if waiting.is_empty() {
                break;
            }
            waited = true;
            self.set_setup_wait(bot_id, true);
            for msg in waiting.iter().filter(|msg| self.steers(msg)) {
                self.say_setup_wait(msg);
            }
            tokio::time::sleep(LOOK).await;
        }
        if !waited {
            return;
        }
        self.set_setup_wait(bot_id, false);
        if self.first_setup().is_none() && self.harness_list().is_empty() {
            // The app offers the sign-in as soon as the server knows its programs.
            let app = self.clone();
            let _ = tokio::task::spawn_blocking(move || app.setup_progress()).await;
            self.send(json!({ "type": "resync" }));
        }
    }

    fn set_setup_wait(&self, bot_id: &str, waiting: bool) {
        let before = self.slot_wait_shown(bot_id);
        if let Some(state) = self.state().get_mut(bot_id) {
            state.setup_wait = waiting;
        }
        self.tell_slot_wait(bot_id, before, self.slot_wait_shown(bot_id));
    }

    /// Once per chat, also after a restart or when several members of a group wait.
    fn say_setup_wait(self: &Arc<Self>, msg: &Message) {
        let group = msg.card.as_ref().and_then(|c| c["groupId"].as_str());
        let chat = group.unwrap_or(&msg.bot_id);
        {
            let _one = lock(&self.notices);
            if self.db.meta(&told_key(chat)).as_deref() == Some("1") {
                return;
            }
            self.db
                .set_meta(&told_key(chat), "1")
                .report("remember the note about the setup");
        }
        let text = self.tr(crate::group::SETUP, crate::group::SETUP_EN);
        self.post(&msg.bot_id, group, text);
    }

    /// Ends a turn whose computer could not be set up: the reason and the button that starts the setup again
    /// in the chat of the Orbi, one line in the group. `None` when the computer is there.
    pub(super) fn end_without_computer(
        self: &Arc<Self>,
        msg: &Message,
        group: Option<&str>,
    ) -> Option<RunEnd> {
        let setup = self.first_setup()?;
        // A newer message of the user takes this one along, so the one error line and its button stand for
        // everything that waited (`after_cut`).
        if (self.state().get(&msg.bot_id)).is_some_and(|state| state.newer_words(msg)) {
            return Some(RunEnd {
                abort: Some(STEERED),
                ..RunEnd::default()
            });
        }
        let full = setup["error"]
            .as_str()
            .is_some_and(|error| error.contains("Speicher des Servers ist voll"));
        let text = if full {
            self.tr(
                "Der Computer, auf dem ich arbeite, konnte nicht eingerichtet werden: Der Speicher des Servers ist voll. Schaff dort Platz und klick dann auf „Nochmal versuchen“. Ist er fertig, antworte ich dir.",
                "The computer I work on could not be set up: the disk of the server is full. Free some space there, then click “Try again”. I answer you once it is ready.",
            )
        } else {
            self.tr(
                "Der Computer, auf dem ich arbeite, konnte nicht eingerichtet werden. Klick auf „Nochmal versuchen“, dann startet die Einrichtung neu. Ist er fertig, antworte ich dir.",
                "The computer I work on could not be set up. Click “Try again” to start the setup again. I answer you once it is ready.",
            )
        };
        self.say_error(&msg.bot_id, text, "retry", msg.id, "");
        if group.is_some() {
            let text = self.tr(crate::group::FAILED, crate::group::FAILED_EN);
            self.post(&msg.bot_id, group, text);
        }
        self.db
            .set_meta(&told_key(group.unwrap_or(&msg.bot_id)), "")
            .report("forget the note about the setup");
        Some(RunEnd {
            errors: vec![text.to_owned()],
            ..RunEnd::default()
        })
    }
}
