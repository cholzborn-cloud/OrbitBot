//! Where recordings and teach artefacts live (step 7, P0-10, ADR 29 D24).
//!
//! `DATA_DIR/recordings/<bot>/`. The sandbox mounts only `DATA_DIR/bots/<bot>/…` into the
//! Orbi's container, so a recording kept here is out of the Orbi's reach: it cannot read, edit
//! or delete what the user taught on the live screen.

use std::path::{Path, PathBuf};

/// The folder of one Orbi's recordings. Not created here.
#[allow(dead_code)] // the teach track (W1-LEARN) writes into it
pub fn recordings_dir(data_dir: &Path, bot_id: &str) -> PathBuf {
    data_dir.join("recordings").join(bot_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordings_dir_outside_mount() {
        let data = Path::new("/var/lib/orbitbot");
        let dir = recordings_dir(data, "a1b2c3d4");
        assert_eq!(dir, data.join("recordings/a1b2c3d4"));
        // Never below the folder the sandbox mounts for any Orbi.
        assert!(!dir.starts_with(data.join("bots")));
        assert!(!dir.starts_with(data.join("bots").join("a1b2c3d4")));
        // The mounted folder of this Orbi is somewhere else.
        let mounted = crate::sandbox::Sandbox::default().bot_dir();
        assert!(!dir.starts_with(mounted));
    }

    #[test]
    fn the_real_app_never_mounts_the_recordings() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let mounted = app.bot_dir(&bot.id);
        let recordings = recordings_dir(&app.cfg.data_dir, &bot.id);
        assert!(
            !recordings.starts_with(&mounted),
            "{recordings:?} in {mounted:?}"
        );
        assert!(!mounted.starts_with(app.cfg.data_dir.join("recordings")));
    }
}
