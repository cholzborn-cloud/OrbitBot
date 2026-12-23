//! Fast computer use on the user's Mac (ADR 36). Two parts, both led by the server:
//!
//! - [`batch`]: `botctl mac steps`, several clicks and inputs in one call. Before every step the
//!   server looks at the real element, checks it (`approvals::ui_step`) and stops where it must.
//! - [`operator`]: `botctl mac operate`, a small fast model proposes such steps for a goal. It has
//!   no tools. When it gets stuck the waiting Orbi goes on with its own, bigger model.
//!
//! [`ledger`] keeps what ran, so nothing runs twice; [`seen`] keeps the last look at a window, so
//! single calls (`botctl mac ui`) are judged by the real label too.

pub mod batch;
pub mod ledger;
pub mod model;
pub mod operator;
pub mod seen;

use serde::{Deserialize, Serialize};

/// Which window the steps are for. The Orbi names it, the small model can never change it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// Name of the app as the Mac shows it.
    pub app: String,
    /// Part of the window title; `None` = the app's front window.
    #[serde(default)]
    pub window: Option<String>,
    /// Process and window number of a look: exactly this window and no other, whatever its title
    /// is by now. Only the server sets it.
    #[serde(skip)]
    pub pin: Option<(i64, i64)>,
}

/// One step. The element is named by role and whole name, never by a part of the name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Step {
    Click {
        role: String,
        name: String,
    },
    Type {
        role: String,
        name: String,
        text: String,
        /// Replace what the field holds. Without it a field with other text stops the batch.
        #[serde(default)]
        replace: bool,
    },
    Key {
        key: String,
    },
    Scroll {
        direction: String,
        #[serde(default)]
        amount: Option<u32>,
    },
    /// Until this text is in the window.
    Wait {
        text: String,
        #[serde(default)]
        seconds: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Done,
    /// It surely did not happen.
    Failed,
    /// It may have happened: look before doing it again.
    Unclear,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    /// Number of the step in the batch, from 1.
    pub n: usize,
    pub state: State,
}

/// The answer of a batch.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: String,
    /// Every step ran.
    pub done: bool,
    pub ran: Vec<Ran>,
    /// Numbers of the steps that were not tried.
    pub not_run: Vec<usize>,
    /// Why it stopped (German, for the Orbi).
    pub why: Option<String>,
    /// Stable word for `why`: `risky`, `ambiguous`, `missing`, `window`, `private`, `has_text`,
    /// `unclear`, `stopped`, `busy`, `timeout`, `mac`.
    pub reason: Option<String>,
    /// The window after the last step, cut to what an Orbi needs.
    pub screen: Option<View>,
    /// The same window uncut, for the server itself; empty when `screen` is `None`.
    #[serde(skip)]
    pub full: View,
}

/// One element of a window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    /// The driver's token. Never shown to the small model.
    #[serde(skip_serializing, default)]
    pub token: String,
    pub role: String,
    #[serde(default)]
    pub subrole: String,
    pub name: String,
    /// Every label it has, `name` first. What it does is judged by all of them.
    #[serde(skip)]
    pub names: Vec<String>,
    #[serde(default)]
    pub value: Option<String>,
    /// A password field: its value is never kept.
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub enabled: bool,
}

/// One look at a window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub app: String,
    pub window: String,
    #[serde(skip_serializing, default)]
    pub pid: u64,
    #[serde(skip_serializing, default)]
    pub window_id: u64,
    pub elements: Vec<Element>,
    /// The tree was cut: an element may be missing or not the only one.
    #[serde(default)]
    pub truncated: bool,
}
