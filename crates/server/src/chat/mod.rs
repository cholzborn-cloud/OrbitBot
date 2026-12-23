//! What the chat shows of the server's own work (ADR 23).

pub mod budget;
pub mod files;
pub mod finish;
pub mod handoff;
pub mod narration;
pub mod steps;
pub mod voice;
// Held texts, corrections and check images: the say gate reads some of it now; the steering
// marks and the check images use the rest in the next commits of slice 2.
#[allow(dead_code)]
pub mod store;
