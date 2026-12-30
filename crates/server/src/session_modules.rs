//! A module goes into a session once (ADR 50). The server brings the module a message needs along with
//! it; before, the same text went in with every such message (22 times in one chat, *measured*
//! 2026-12-30). Now the next ones only name it, as long as the session surely still holds it: the same
//! session, the same text, a run that ended well and no summary since. In doubt it comes whole.

use super::*;

pub(super) struct Module {
    name: String,
    /// What stands before it, for a wish: how the Orbi fulfils it. Always part of the prompt.
    hint: String,
    text: String,
}

impl Module {
    pub(super) fn new(name: &str, hint: &str, text: &str) -> Module {
        Module {
            name: name.into(),
            hint: hint.into(),
            text: text.trim().into(),
        }
    }

    /// Holds its place in the prompt until the session of the run is known (`put_modules`): a retry can
    /// have another one.
    pub(super) fn place(&self) -> String {
        format!("\u{E000}{}\u{E000}", self.name)
    }

    fn hash(&self) -> String {
        crate::md5::md5_hex(self.text.as_bytes())
    }

    fn whole(&self) -> String {
        format!(
            "\n\n{}Das Modul `{}.md` für diesen Turn (nicht noch einmal öffnen, nicht ankündigen):\n\n{}",
            self.lead(),
            self.name,
            self.text
        )
    }

    fn again(&self, prompts_dir: &str) -> String {
        format!(
            "\n\n{}Für diesen Turn gilt wieder das ganze Modul `{}.md`, unverändert so, wie du es in diesem Gespräch schon bekommen hast. Hast du es nicht mehr vollständig vor dir, lies zuerst {prompts_dir}/modules/{}.md (nicht ankündigen).",
            self.lead(),
            self.name,
            self.name
        )
    }

    fn lead(&self) -> String {
        if self.hint.is_empty() {
            String::new()
        } else {
            format!("{} ", self.hint)
        }
    }
}

pub(super) fn key(bot_id: &str, place: &str) -> String {
    format!("session_modules:{bot_id}:{place}")
}

impl App {
    /// `prompt` with its modules: whole, or by name where `session` holds them already. A program that
    /// sums up without telling gets them whole every time.
    pub(super) fn put_modules(
        &self,
        prompt: &str,
        modules: &[Module],
        harness: &str,
        key: &str,
        session: Option<&str>,
    ) -> String {
        let known = session
            .filter(|_| compaction::sums_up(harness))
            .and_then(|session| self.session_mark(key, session));
        let dir = self.pc.prompts_dir(&self.prompt_library());
        let mut prompt = prompt.to_string();
        for module in modules {
            let same = known
                .as_ref()
                .is_some_and(|known| known[&module.name] == module.hash().as_str());
            let text = if same {
                module.again(&dir)
            } else {
                module.whole()
            };
            prompt = prompt.replace(&module.place(), &text);
        }
        prompt
    }

    /// After a run that ended well: `session` holds the modules of its `prompt` now.
    pub(super) fn modules_told(&self, prompt: &str, modules: &[Module], key: &str, session: &str) {
        let told: Vec<&Module> = modules
            .iter()
            .filter(|m| prompt.contains(&m.place()))
            .collect();
        if told.is_empty() {
            return;
        }
        let mut mark = self
            .session_mark(key, session)
            .unwrap_or_else(|| json!({ "session": session }));
        for module in told {
            mark[&module.name] = json!(module.hash());
        }
        self.db
            .set_meta(key, &mark.to_string())
            .report("remember the modules of a session");
    }

    /// The session was, or is about to be, summed up: nobody knows what of them is left.
    pub(super) fn forget_modules(&self, key: &str) {
        self.db
            .delete_meta(key, None)
            .report("forget the modules of a session");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_comes_whole_until_the_session_surely_holds_it() {
        let app = test_app();
        let key = key("a", "");
        let one = [Module::new(
            "einkaufen",
            "Er will etwas kaufen.",
            "Regel 1\n",
        )];
        let prompt = format!("Kauf Milch{}", one[0].place());
        let put = |m: &[Module], harness: &str, session| {
            app.put_modules(&prompt, m, harness, &key, session)
        };
        let whole = put(&one, "claude", Some("s1"));
        assert_eq!(
            whole,
            "Kauf Milch\n\nEr will etwas kaufen. Das Modul `einkaufen.md` für diesen Turn (nicht noch einmal öffnen, nicht ankündigen):\n\nRegel 1"
        );
        app.modules_told(&prompt, &one, &key, "s1");
        let again = put(&one, "claude", Some("s1"));
        assert!(!again.contains("Regel 1") && again.contains("Er will etwas kaufen."));
        assert!(again.contains("/modules/einkaufen.md"));
        // Another session, none, a program that does not tell of its summaries, a changed text.
        assert_eq!(put(&one, "claude", Some("s2")), whole);
        assert_eq!(put(&one, "claude", None), whole);
        assert_eq!(put(&one, "codex", Some("s1")), whole);
        let newer = [Module::new("einkaufen", "Er will etwas kaufen.", "Regel 2")];
        assert!(put(&newer, "claude", Some("s1")).contains("Regel 2"));
        // A turn without it does not forget it, a summary does.
        app.modules_told("Hallo", &one, &key, "s1");
        assert_eq!(put(&one, "claude", Some("s1")), again);
        app.forget_modules(&key);
        assert_eq!(put(&one, "claude", Some("s1")), whole);
    }
}
