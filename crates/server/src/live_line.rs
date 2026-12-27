//! Which sentence the live line under a chat shows, and for how long.
//!
//! Tool calls come several a second and each says little. The line therefore keeps what the
//! Orbi said it is doing (the topic) while the work on it goes on, and changes at most every
//! [`DWELL`] otherwise. Time is passed in, so every rule is testable without waiting.

use std::time::{Duration, Instant};

use crate::status::{self, Weight};

/// A sentence stays at least this long: about the time to read it (some 50 letters) twice.
const DWELL: Duration = Duration::from_secs(4);
/// The first sentences of a run and the Orbi's own words come sooner.
const DWELL_EARLY: Duration = Duration::from_millis(1200);
/// How long a topic holds against later steps. After that the next step shows again, so the
/// line never claims an old topic for new work. A single long step keeps it.
const TOPIC_HOLD: Duration = Duration::from_secs(120);
/// How long a step that says something holds against steps that say nearly nothing.
const STEP_HOLD: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub struct LiveLine {
    shown: String,
    shown_at: Option<Instant>,
    /// Still the start sentence: the first real one may come sooner.
    fresh: bool,
    topic: Option<(String, Instant)>,
    /// The topic read from what is there without a model: the announcement, else the latest
    /// search words. It takes the place of steps that say nearly nothing.
    announced: Option<(String, Instant)>,
    searched: Option<(String, Instant)>,
    /// The run's latest message in the chat, as `key` writes it: the line never repeats it.
    said: Option<String>,
    /// The latest step's sentence.
    step: Option<(String, Instant)>,
    /// The latest step that was not [`Weight::Weak`].
    telling: Option<(String, Instant)>,
    /// A card is open since then; the value is what showed before.
    waiting: Option<(String, Instant)>,
    /// The final answer is in the chat: nothing changes until the Orbi works again.
    closed: bool,
}

impl LiveLine {
    pub fn new(first: &str) -> Self {
        Self {
            shown: first.into(),
            shown_at: None,
            fresh: true,
            topic: None,
            announced: None,
            searched: None,
            said: None,
            step: None,
            telling: None,
            waiting: None,
            closed: false,
        }
    }

    #[cfg(test)]
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The clock starts when the start sentence goes out.
    pub fn start(&mut self, now: Instant) {
        self.shown_at = Some(now);
    }

    /// A step or a state of the run. `Some`: the line shows this now.
    pub fn step(&mut self, sentence: &str, now: Instant) -> Option<String> {
        if sentence == status::WAITING_USER {
            let before = std::mem::replace(&mut self.shown, sentence.into());
            if before == sentence {
                return None;
            }
            self.waiting = Some((before, now));
            self.shown_at = Some(now);
            return Some(self.shown.clone());
        }
        if let Some((before, since)) = self.waiting.take() {
            // The time the user took to answer does not age the topic.
            let waited = now.saturating_duration_since(since);
            for at in [&mut self.topic, &mut self.announced, &mut self.searched]
                .into_iter()
                .flatten()
                .map(|(_, at)| at)
            {
                *at += waited;
            }
            // `done_waiting` hands back what showed before: no new step.
            if sentence != before {
                self.take(sentence, now);
            }
            self.shown_at = None;
            let next = self.wanted(now).unwrap_or(before);
            return self.show(next, now);
        }
        // A message appears in the chat by itself: "Ich schreibe dir" would only flash.
        if sentence == status::SAYING {
            return None;
        }
        self.take(sentence, now);
        self.closed = false;
        self.tick(now)
    }

    /// The Orbi said what it is doing (already checked by `status::own_sentence`). A sentence
    /// that already stands in the chat right above the line is not taken.
    pub fn topic(&mut self, sentence: String, now: Instant) -> Option<String> {
        if self.said.as_deref() == Some(&key(&sentence)) {
            return None;
        }
        self.topic = Some((sentence, now));
        // The Orbi's own words replace what was read from the announcement.
        self.announced = None;
        self.step = None;
        self.telling = None;
        self.closed = false;
        self.tick(now)
    }

    pub fn has_topic(&self, sentence: &str) -> bool {
        self.topic
            .as_ref()
            .is_some_and(|(topic, _)| topic == sentence)
    }

    /// A message of the Orbi is in the chat, such as its announcement. A topic with the same
    /// words goes: the line shows the step instead.
    /// `quotable`: the message holds no vault value, so its topic may be read from it.
    pub fn posted(&mut self, text: &str, quotable: bool, now: Instant) -> Option<String> {
        let said = key(text);
        if quotable && self.announced.is_none() {
            self.announced = status::subject(text).map(|subject| (subject, now));
        }
        if self
            .topic
            .as_ref()
            .is_some_and(|(topic, _)| key(topic) == said)
        {
            self.topic = None;
            // The repeated sentence goes at once.
            self.shown_at = None;
        }
        self.said = Some(said);
        if self.topic.is_none() && self.step.is_none() {
            self.step = Some((status::THINKING.into(), now));
        }
        self.tick(now)
    }

    /// The final answer is out: the topic is over and no late change brings the line back.
    pub fn close(&mut self) {
        self.topic = None;
        self.announced = None;
        self.searched = None;
        self.step = None;
        self.telling = None;
        self.closed = true;
    }

    /// A change that had to wait, or a step that aged out.
    pub fn tick(&mut self, now: Instant) -> Option<String> {
        if self.closed || self.waiting.is_some() {
            return None;
        }
        let next = self.wanted(now)?;
        if next == self.shown {
            return None;
        }
        let own = self.topic.as_ref().is_some_and(|(topic, _)| *topic == next);
        let dwell = if self.fresh || own {
            DWELL_EARLY
        } else {
            DWELL
        };
        if self
            .shown_at
            .is_some_and(|at| now.saturating_duration_since(at) < dwell)
        {
            return None;
        }
        self.show(next, now)
    }

    fn take(&mut self, sentence: &str, now: Instant) {
        if let Some(subject) = status::search_subject(sentence) {
            self.searched = Some((subject, now));
        }
        self.step = Some((sentence.into(), now));
        if status::weight(sentence) > Weight::Weak {
            self.telling = Some((sentence.into(), now));
        }
    }

    fn wanted(&mut self, now: Instant) -> Option<String> {
        let age = |at: Instant| now.saturating_duration_since(at);
        if let Some((topic, since)) = &self.topic {
            // Something in the user's name shows over the topic for a moment.
            if let Some((step, at)) = &self.telling
                && status::weight(step) == Weight::Strong
                && age(*at) < STEP_HOLD
            {
                return Some(step.clone());
            }
            let newer = self
                .step
                .as_ref()
                .is_some_and(|(_, at)| at.saturating_duration_since(*since) > TOPIC_HOLD);
            if !newer {
                return Some(topic.clone());
            }
            self.topic = None;
        }
        let step = self.latest_step(now);
        let says_little = step
            .as_ref()
            .is_none_or(|step| status::weight(step) == Weight::Weak);
        // The newer of the two, while it is not old.
        let subject = [&self.announced, &self.searched]
            .into_iter()
            .flatten()
            .filter(|(_, at)| age(*at) < TOPIC_HOLD)
            .max_by_key(|(_, at)| *at)
            .map(|(sentence, _)| sentence);
        match subject {
            Some(subject) if says_little => Some(subject.clone()),
            _ => step,
        }
    }

    fn latest_step(&self, now: Instant) -> Option<String> {
        let age = |at: Instant| now.saturating_duration_since(at);
        match (&self.step, &self.telling) {
            (Some((step, _)), Some((telling, at)))
                if status::weight(step) == Weight::Weak && age(*at) < STEP_HOLD =>
            {
                Some(telling.clone())
            }
            (Some((step, _)), _) => Some(step.clone()),
            _ => None,
        }
    }

    fn show(&mut self, sentence: String, now: Instant) -> Option<String> {
        if sentence == self.shown && self.shown_at.is_some() {
            return None;
        }
        self.shown = sentence;
        self.shown_at = Some(now);
        self.fresh = false;
        Some(self.shown.clone())
    }
}

/// A sentence as compared with another: its letters and digits.
fn key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = "Ich suche im Internet nach „Teekanne“";
    const PROGRAM: &str = "Ich lasse ein kleines Programm laufen";
    const TOPIC: &str = "Ich suche ein Geschenk für deine Mutter …";

    fn line() -> (LiveLine, Instant) {
        let start = Instant::now();
        let mut line = LiveLine::new("Ich lese deine Nachricht");
        line.start(start);
        (line, start)
    }

    fn at(start: Instant, secs: f64) -> Instant {
        start + Duration::from_secs_f64(secs)
    }

    #[test]
    fn quick_steps_change_the_line_once_per_dwell() {
        let (mut line, t) = line();
        assert_eq!(line.step(SEARCH, at(t, 2.0)).as_deref(), Some(SEARCH));
        for (secs, step) in [
            (2.5, "Ich lese deine E-Mails"),
            (3.0, PROGRAM),
            (3.5, SEARCH),
        ] {
            assert_eq!(line.step(step, at(t, secs)), None);
        }
        assert_eq!(line.step("Ich schaue in deinen Kalender", at(t, 4.0)), None);
        assert_eq!(line.tick(at(t, 5.9)), None);
        assert_eq!(
            line.tick(at(t, 6.0)).as_deref(),
            Some("Ich schaue in deinen Kalender")
        );
    }

    #[test]
    fn a_weak_step_does_not_wipe_a_telling_one_at_once() {
        let (mut line, t) = line();
        line.step(SEARCH, at(t, 2.0));
        assert_eq!(line.step(PROGRAM, at(t, 10.0)), None);
        assert_eq!(line.tick(at(t, 31.0)), None);
        // It runs on: the search is no longer what happens, its words stay as the topic.
        assert_eq!(
            line.tick(at(t, 32.0)).as_deref(),
            Some("Ich bin noch bei „Teekanne“ …")
        );
    }

    #[test]
    fn the_topic_stays_over_the_steps_and_ages_out() {
        let (mut line, t) = line();
        assert_eq!(line.topic(TOPIC.into(), at(t, 1.5)).as_deref(), Some(TOPIC));
        for secs in [3.0, 30.0, 60.0, 121.0] {
            assert_eq!(line.step(PROGRAM, at(t, secs)), None);
            assert_eq!(line.step(SEARCH, at(t, secs)), None);
        }
        // One long step keeps it.
        assert_eq!(line.tick(at(t, 600.0)), None);
        // A step long after it: the line says what happens now.
        assert_eq!(line.step(SEARCH, at(t, 601.0)).as_deref(), Some(SEARCH));
    }

    #[test]
    fn writing_in_the_users_name_shows_over_the_topic() {
        let (mut line, t) = line();
        line.topic(TOPIC.into(), at(t, 1.5));
        let mail = "Ich schreibe eine E-Mail";
        assert_eq!(line.step(mail, at(t, 10.0)).as_deref(), Some(mail));
        assert_eq!(line.step(PROGRAM, at(t, 15.0)), None);
        assert_eq!(line.tick(at(t, 41.0)).as_deref(), Some(TOPIC));
    }

    #[test]
    fn a_card_waits_at_once_and_the_topic_comes_back() {
        let (mut line, t) = line();
        line.topic(TOPIC.into(), at(t, 1.5));
        assert_eq!(
            line.step(status::WAITING_USER, at(t, 2.0)).as_deref(),
            Some(status::WAITING_USER)
        );
        assert_eq!(line.tick(at(t, 500.0)), None);
        // `done_waiting` hands back the old sentence, long after.
        assert_eq!(line.step(TOPIC, at(t, 900.0)).as_deref(), Some(TOPIC));
        assert_eq!(line.step(SEARCH, at(t, 910.0)), None);
    }

    #[test]
    fn what_stands_in_the_chat_is_not_repeated_under_it() {
        let announced = "Ich suche Zelte für zwei Personen.";
        let same = status::own_sentence(announced).unwrap();
        // Announced first, then given as the topic: not taken.
        let (mut line, t) = line();
        assert_eq!(line.step(status::SAYING, at(t, 2.0)), None);
        line.posted(announced, true, at(t, 2.1));
        assert_eq!(line.topic(same.clone(), at(t, 4.0)), None);
        assert_ne!(line.shown(), same);
        assert_eq!(line.step(SEARCH, at(t, 7.0)).as_deref(), Some(SEARCH));
        // Given as the topic first, then posted: it leaves the line at once.
        let (mut line, t) = self::line();
        line.topic(same.clone(), at(t, 1.5));
        assert_eq!(line.shown(), same);
        assert_eq!(
            line.posted(announced, true, at(t, 1.6)).as_deref(),
            Some("Ich kümmere mich um Zelte für zwei Personen …")
        );
        // Another topic than the message stays.
        assert_eq!(line.topic(TOPIC.into(), at(t, 3.0)).as_deref(), Some(TOPIC));
        assert_eq!(line.posted(announced, true, at(t, 4.0)), None);
        assert_eq!(line.shown(), TOPIC);
    }

    #[test]
    fn without_a_topic_of_the_orbi_weak_steps_show_the_subject() {
        const OF_THE_SEARCH: &str = "Ich bin noch bei „Teekanne“ …";
        let (mut line, t) = line();
        line.step(SEARCH, at(t, 2.0));
        line.step(PROGRAM, at(t, 3.0));
        assert_eq!(line.tick(at(t, 32.0)).as_deref(), Some(OF_THE_SEARCH));
        assert_eq!(line.step(PROGRAM, at(t, 100.0)), None);
        // The search is old: the step shows again.
        assert_eq!(line.tick(at(t, 123.0)).as_deref(), Some(PROGRAM));
        // The announcement's topic ages too; a value of the vault gives none.
        let announced = "Ich suche eine Teekanne aus Glas.";
        let (mut line, t) = self::line();
        line.posted(announced, false, at(t, 2.0));
        assert_eq!(line.shown(), status::THINKING);
        line.posted(announced, true, at(t, 8.0));
        assert_eq!(line.shown(), "Ich kümmere mich um eine Teekanne aus Glas …");
        assert_eq!(line.step(PROGRAM, at(t, 100.0)), None);
        assert_eq!(line.step(PROGRAM, at(t, 500.0)).as_deref(), Some(PROGRAM));
    }

    #[test]
    fn after_the_final_answer_nothing_comes_back_by_itself() {
        let (mut line, t) = line();
        line.step(SEARCH, at(t, 2.0));
        line.step("Ich lese deine E-Mails", at(t, 3.0));
        line.close();
        assert_eq!(line.tick(at(t, 60.0)), None);
        assert!(line.step(PROGRAM, at(t, 61.0)).is_some());
    }
}
