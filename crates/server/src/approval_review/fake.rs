//! A reviewer for tests: no test calls a real model.

use super::{ReviewFuture, Reviewer};
use crate::runner::App;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What runs while the reviewer answers.
type Meanwhile = Box<dyn Fn(&App) + Send + Sync>;

/// A fixed answer; `None` = no usable model, `hangs` = never answers.
#[derive(Default)]
pub(crate) struct FakeReviewer {
    pub(crate) answer: Option<String>,
    pub(crate) hangs: bool,
    pub(crate) calls: AtomicUsize,
    pub(crate) prompts: Mutex<Vec<String>>,
    /// Runs while the reviewer answers, for what the user does meanwhile.
    pub(crate) meanwhile: Option<Meanwhile>,
    pub(crate) takes: Duration,
}

impl FakeReviewer {
    pub(crate) fn says(answer: &str) -> Arc<Self> {
        Arc::new(Self {
            answer: Some(answer.into()),
            ..Self::default()
        })
    }

    pub(crate) fn allow() -> Arc<Self> {
        Self::says(r#"{"decision":"allow"}"#)
    }

    pub(crate) fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl Reviewer for FakeReviewer {
    fn answer(&self, app: Arc<App>, prompt: String) -> ReviewFuture {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.prompts.lock().unwrap().push(prompt);
        if let Some(meanwhile) = &self.meanwhile {
            meanwhile(&app);
        }
        let (answer, hangs, takes) = (self.answer.clone(), self.hangs, self.takes);
        Box::pin(async move {
            tokio::time::sleep(takes).await;
            if hangs {
                std::future::pending::<()>().await;
            }
            answer
        })
    }

    fn timeout(&self) -> Duration {
        self.takes + Duration::from_millis(20)
    }
}

pub(crate) fn set(app: &App, reviewer: Arc<FakeReviewer>) {
    *app.reviewer.write().unwrap() = reviewer;
}
