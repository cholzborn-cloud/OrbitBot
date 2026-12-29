//! A new sandbox image must never cost the Orbis their computer: the free space is checked
//! before the build (where Docker really stores), OrbitBot's own leftovers go first, and the new
//! image gets the name in use only after it was built and could start.
//! `share/deploy/install-server.sh` does the same for the setup and an update over SSH.

use crate::sandbox::Sandbox;
use std::time::Duration;

/// Room on top of what a build takes, for the Orbis' work meanwhile.
const HEADROOM: u64 = 500_000_000;
/// Without an image to measure.
const UNKNOWN_SIZE: u64 = 8_000_000_000;
/// What must be free after an update; else the image to go back to goes.
const RESERVE: u64 = 1_000_000_000;
/// The programs a new image must have before it replaces the one in use.
const PROBE: &str = "for p in claude codex cursor-agent agy botctl orbitbot-desktop; do \
    command -v \"$p\" >/dev/null || { echo \"$p is missing\" >&2; exit 1; }; done";
/// The first start of a new image unpacks it, which takes minutes on a small server.
const PROBE_LIMIT: Duration = Duration::from_secs(20 * 60);

/// Removing old images and build cache takes minutes on a slow disk, but never for ever.
const CLEAN_LIMIT: Duration = Duration::from_secs(20 * 60);

/// How much build cache stays when there is plenty of room.
const KEEP_CACHE: &str = "6GB";

/// Too little room for a build, in bytes.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Short {
    pub free: u64,
    pub need: u64,
}

/// `repo:latest` → `repo:<tag>`. A colon of a registry port is no tag.
pub fn tagged(image: &str, tag: &str) -> String {
    let repo = match image.rsplit_once(':') {
        Some((repo, old)) if !old.contains('/') => repo,
        _ => image,
    };
    format!("{repo}:{tag}")
}

/// Whether the text of a failed command says that a disk is full.
pub fn says_disk_full(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["no space left on device", "not enough free space", "enospc"]
        .iter()
        .any(|needle| lower.contains(needle))
}

impl Sandbox {
    fn run_docker(&self, args: &[&str]) -> Result<String, String> {
        let out = self
            .docker_within(CLEAN_LIMIT, args)
            .map_err(|e| format!("docker: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    /// Bytes a new build of the image in use may take while it runs: every layer unpacked twice (the
    /// states of the build and the finished image) and, as Docker's newer image store keeps them,
    /// packed once more. Measured on a real server: 7.4 GB for an image of 3.3 GB unpacked and
    /// 1.2 GB packed; this comes to 7.9 GB, plus the headroom.
    pub fn build_need(&self) -> u64 {
        let number = |text: String| {
            text.split_whitespace()
                .map(|n| n.parse::<u64>().ok())
                .sum::<Option<u64>>()
        };
        let size = self
            .run_docker(&["image", "inspect", "--format", "{{.Size}}", &self.image])
            .ok()
            .and_then(number);
        let layers = self
            .run_docker(&[
                "history",
                "--human=false",
                "--format",
                "{{.Size}}",
                &self.image,
            ])
            .ok()
            .and_then(number);
        match (size, layers) {
            (Some(size), Some(layers)) if layers > 0 => {
                2 * layers + size.min(layers / 2) + HEADROOM
            }
            _ => UNKNOWN_SIZE,
        }
    }

    /// Free bytes where Docker stores. Asked from inside a container, so it also holds for Docker
    /// in a virtual machine and for any image store; without an image, the folder Docker names,
    /// when it is on this computer. `None`: unknown, which stops nothing.
    pub fn free_for_images(&self) -> Option<u64> {
        // `docker run` would try to download an image that is not here.
        match self
            .image_id()
            .and_then(|_| self.ask("df -Pk /", PROBE_LIMIT))
        {
            Ok(text) => df_free(&text),
            Err(error) if says_disk_full(&error) => Some(0),
            Err(_) => {
                let root = self
                    .run_docker(&["info", "--format", "{{.DockerRootDir}}"])
                    .ok()?;
                let root = std::path::Path::new(root.trim());
                root.is_dir()
                    .then(|| crate::programs::free_space(root))
                    .flatten()
            }
        }
    }

    /// Whether every image and container of this Docker is OrbitBot's. Only then is the build cache
    /// OrbitBot's own: Docker cannot say who a cached layer belongs to. In doubt it is not.
    fn docker_is_ours(&self) -> bool {
        let ours = |name: &str| name.starts_with("orbitbot-");
        let Ok(labelled) =
            self.run_docker(&["image", "ls", "--quiet", "--filter", "label=orbitbot.image"])
        else {
            return false;
        };
        let Ok(images) = self.run_docker(&["image", "ls", "--format", "{{.Repository}} {{.ID}}"])
        else {
            return false;
        };
        let Ok(containers) = self.run_docker(&["ps", "--all", "--format", "{{.Names}}"]) else {
            return false;
        };
        let labelled: Vec<&str> = labelled.split_whitespace().collect();
        images.lines().all(|line| {
            line.split_once(' ')
                .is_some_and(|(repo, id)| ours(repo) || labelled.contains(&id))
        }) && containers.split_whitespace().all(ours)
    }

    /// Removes what nobody needs: unnamed images with OrbitBot's label and, on a Docker that is
    /// OrbitBot's alone, the build cache (`all`: also today's).
    pub fn tidy_images(&self, all: bool) {
        let pruned = self.run_docker(&[
            "image",
            "prune",
            "--force",
            "--filter",
            "label=orbitbot.image",
        ]);
        if let Err(error) = pruned {
            warn!("image", "Could not remove old sandbox images: {error}");
        }
        if !self.docker_is_ours() {
            return;
        }
        let mut args = vec!["builder", "prune", "--force"];
        if all {
            args.push("--all");
        } else {
            args.extend(["--filter", "until=48h"]);
        }
        if let Err(error) = self.run_docker(&args) {
            warn!("image", "Could not remove the old build cache: {error}");
        }
    }

    /// **The rule for the build cache** (`after_build` in `install-server.sh` follows it). It saves
    /// the next update a download of over 1 GB and much of its time, so after a build that worked it
    /// stays, up to `KEEP_CACHE`, while the next build and the reserve still fit beside it. When they
    /// do not, or the build failed, all of it goes. Like every removal of the cache, only on a Docker
    /// that is OrbitBot's alone.
    pub fn after_build(&self, built: bool) {
        let plenty = built
            && self
                .free_for_images()
                .is_none_or(|free| free >= self.build_need() + RESERVE);
        if !plenty {
            self.tidy_images(true);
            return;
        }
        let pruned = self.run_docker(&[
            "image",
            "prune",
            "--force",
            "--filter",
            "label=orbitbot.image",
        ]);
        if let Err(error) = pruned {
            warn!("image", "Could not remove old sandbox images: {error}");
        }
        if !self.docker_is_ours() {
            return;
        }
        // The option has another name in older versions of Docker; the oldest get what goes by age.
        let cap = |option: &str| {
            self.run_docker(&["builder", "prune", "--force", "--all", option, KEEP_CACHE])
        };
        let capped = cap("--max-used-space")
            .or_else(|_| cap("--keep-storage"))
            .or_else(|_| {
                self.run_docker(&["builder", "prune", "--force", "--filter", "until=48h"])
            });
        if let Err(error) = capped {
            warn!("image", "Could not limit the build cache: {error}");
        }
    }

    /// Makes sure `need` bytes are free: first the leftovers of OrbitBot go, then its whole build
    /// cache, at last the image kept to go back to.
    pub fn make_room(&self, need: u64) -> Result<(), Short> {
        let mut free = self.free_for_images();
        for step in 0..3 {
            if free.is_none_or(|free| free >= need) {
                return Ok(());
            }
            match step {
                0 => self.tidy_images(false),
                1 => self.tidy_images(true),
                _ => {
                    let previous = tagged(&self.image, "previous");
                    if self.run_docker(&["image", "rm", &previous]).is_ok() {
                        self.tidy_images(false);
                    }
                }
            }
            free = self.free_for_images();
        }
        match free {
            Some(free) if free < need => Err(Short { free, need }),
            _ => Ok(()),
        }
    }

    /// Removes the Orbi's stopped computer if it was made from another image than `image_id`, so
    /// that image can go. Nothing of the Orbi is in it (it is read-only, its folders are on the
    /// server); its next start makes a new one.
    pub fn remove_stopped_outdated(&self, bot_id: &str, image_id: &str) -> Result<(), String> {
        let name = crate::sandbox::container_name(bot_id);
        let Ok(seen) = self.run_docker(&[
            "container",
            "inspect",
            "--format",
            "{{.Image}} {{.State.Running}}",
            &name,
        ]) else {
            return Ok(()); // no computer
        };
        match seen.trim().split_once(' ') {
            // Without --force: one that started meanwhile stays.
            Some((image, "false")) if image != image_id => {
                self.run_docker(&["rm", &name]).map(|_| ())
            }
            _ => Ok(()),
        }
    }

    /// After an update: with less than the reserve free, the image to go back to goes.
    pub fn keep_reserve(&self) {
        if self.free_for_images().is_some_and(|free| free < RESERVE) {
            let previous = tagged(&self.image, "previous");
            if self.run_docker(&["image", "rm", &previous]).is_ok() {
                self.tidy_images(true);
            }
        }
    }

    /// The new image `next` takes the name in use, after it has shown that it starts. The one that
    /// was in use stays as `previous`. On an error the one in use stays and `next` is removed.
    pub fn promote(&self, next: &str) -> Result<(), String> {
        let new = Sandbox {
            image: next.to_string(),
            ..self.clone()
        };
        let checked = new.ask(PROBE, PROBE_LIMIT).and_then(|_| {
            if self.image_id().is_ok() {
                let previous = tagged(&self.image, "previous");
                self.run_docker(&["tag", &self.image, &previous])?;
            }
            self.run_docker(&["tag", next, &self.image])
        });
        self.discard(next);
        checked.map(|_| ())
    }

    /// Removes a build that is not (or no longer) needed under this name, and what it left.
    pub fn discard(&self, next: &str) {
        // No such image when the build never got that far.
        let _ = self.run_docker(&["image", "rm", next]);
        let _ = self.run_docker(&[
            "image",
            "prune",
            "--force",
            "--filter",
            "label=orbitbot.image",
        ]);
    }
}

/// The free bytes of `df -Pk`.
fn df_free(text: &str) -> Option<u64> {
    let kib: u64 = text
        .lines()
        .last()?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const GB: u64 = 1_000_000_000;

    /// A stand-in for Docker in `dir`. Files there steer it: `free` (KiB), `free-after-<what>`
    /// (the free space once that was removed), `broken` (a new image does not start), `foreign`
    /// (an image of somebody else), `has-image`.
    fn docker() -> (Sandbox, PathBuf) {
        let dir = crate::runner::test_dir();
        let at = dir.display();
        let script = format!(
            r#"#!/bin/sh
cd '{at}'
echo "$*" >> calls
freed() {{ [ -e "free-after-$1" ] && cp "free-after-$1" free; return 0; }}
case "$*" in
  "run "*"df -Pk /") printf 'Filesystem 1024-blocks Used Available Capacity Mounted\noverlay 1 1 %s 1%% /\n' "$(cat free)" ;;
  "run "*) if [ -e broken ]; then echo 'no space left on device' >&2; exit 1; fi ;;
  "image inspect --format {{{{.Size}}}}"*) [ -e has-image ] || exit 1; echo 1241640253 ;;
  "image inspect --format {{{{.Id}}}}"*) [ -e has-image ] || exit 1; echo sha256:old ;;
  "history "*) [ -e has-image ] || exit 1; printf '3000000000\n328925696\n0\n' ;;
  "image ls --quiet"*) echo aaa ;;
  "image ls --format"*) echo 'orbitbot-sandbox bbb'; echo '<none> aaa'; [ -e foreign ] && echo 'postgres ccc'; true ;;
  "ps "*) echo orbitbot-o1 ;;
  "container inspect "*) cat seen ;;
  "builder prune --force --filter"*) freed cache ;;
  "builder prune --force --all") freed all ;;
  "builder prune --force --all --max-used-space"*) [ ! -e old ] ;;
  "builder prune --force --all --keep-storage"*) [ ! -e ancient ] ;;
  "image rm orbitbot-sandbox:previous") freed previous ;;
esac
"#
        );
        let program = dir.join("docker");
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("has-image"), "").unwrap();
        let sandbox = Sandbox {
            program: program.display().to_string(),
            ..Sandbox::default()
        };
        (sandbox, dir)
    }

    fn free(dir: &std::path::Path, name: &str, bytes: u64) {
        std::fs::write(dir.join(name), (bytes / 1024).to_string()).unwrap();
    }

    fn calls(dir: &std::path::Path) -> String {
        std::fs::read_to_string(dir.join("calls")).unwrap_or_default()
    }

    #[test]
    fn the_need_comes_from_the_size_of_the_image() {
        let (docker, dir) = docker();
        assert_eq!(
            docker.build_need(),
            2 * 3_328_925_696 + 1_241_640_253 + HEADROOM
        );
        std::fs::remove_file(dir.join("has-image")).unwrap();
        assert_eq!(docker.build_need(), UNKNOWN_SIZE);
    }

    #[test]
    fn enough_room_removes_nothing() {
        let (docker, dir) = docker();
        free(&dir, "free", 8 * GB);
        assert_eq!(docker.make_room(6 * GB), Ok(()));
        assert!(!calls(&dir).contains("prune"));
        assert!(!calls(&dir).contains("image rm"));
    }

    #[test]
    fn too_little_room_removes_own_things_step_by_step() {
        let (docker, dir) = docker();
        free(&dir, "free", GB);
        free(&dir, "free-after-all", 7 * GB);
        assert_eq!(docker.make_room(6 * GB), Ok(()));
        let calls = calls(&dir);
        assert!(calls.contains("builder prune --force --all"));
        assert!(!calls.contains("image rm orbitbot-sandbox:previous"));
    }

    #[test]
    fn the_image_to_go_back_to_goes_last_and_then_the_update_waits() {
        let (docker, dir) = docker();
        free(&dir, "free", GB);
        assert_eq!(
            docker.make_room(6 * GB),
            Err(Short {
                free: GB / 1024 * 1024,
                need: 6 * GB
            })
        );
        let calls = calls(&dir);
        let at = |text: &str| calls.find(text).unwrap();
        assert!(at("builder prune --force --all") < at("image rm orbitbot-sandbox:previous"));
    }

    #[test]
    fn the_cache_of_a_docker_with_other_images_is_not_touched() {
        let (docker, dir) = docker();
        free(&dir, "free", GB);
        std::fs::write(dir.join("foreign"), "").unwrap();
        assert!(docker.make_room(6 * GB).is_err());
        assert!(!calls(&dir).contains("builder prune"));
        assert!(calls(&dir).contains("image prune --force --filter label=orbitbot.image"));
    }

    #[test]
    fn a_new_image_gets_the_name_only_after_it_started() {
        let (docker, dir) = docker();
        docker.promote("orbitbot-sandbox:next").unwrap();
        let calls = calls(&dir);
        let at = |text: &str| calls.find(text).unwrap();
        assert!(at("command -v \"$p\"") < at("tag orbitbot-sandbox:next orbitbot-sandbox:latest"));
        assert!(
            at("tag orbitbot-sandbox:latest orbitbot-sandbox:previous")
                < at("tag orbitbot-sandbox:next orbitbot-sandbox:latest")
        );
        assert!(calls.contains("image rm orbitbot-sandbox:next"));
    }

    #[test]
    fn a_new_image_that_does_not_start_leaves_the_old_one_in_use() {
        let (docker, dir) = docker();
        std::fs::write(dir.join("broken"), "").unwrap();
        let error = docker.promote("orbitbot-sandbox:next").unwrap_err();
        assert!(says_disk_full(&error), "{error}");
        let calls = calls(&dir);
        assert!(!calls.lines().any(|line| line.starts_with("tag ")));
        assert!(calls.contains("image rm orbitbot-sandbox:next"));
    }

    #[test]
    fn without_the_reserve_after_an_update_the_image_to_go_back_to_goes() {
        let (docker, dir) = docker();
        free(&dir, "free", 2 * GB);
        docker.keep_reserve();
        assert!(!calls(&dir).contains("image rm"));
        free(&dir, "free", GB / 2);
        docker.keep_reserve();
        assert!(calls(&dir).contains("image rm orbitbot-sandbox:previous"));
    }

    #[test]
    fn only_a_stopped_computer_of_an_older_image_is_removed() {
        let (docker, dir) = docker();
        for (seen, gone) in [
            ("sha256:old false", true),
            ("sha256:old true", false),
            ("sha256:new false", false),
        ] {
            std::fs::write(dir.join("seen"), seen).unwrap();
            std::fs::write(dir.join("calls"), "").unwrap();
            docker.remove_stopped_outdated("o1", "sha256:new").unwrap();
            let removed = calls(&dir).lines().any(|l| l == "rm orbitbot-o1");
            assert_eq!(removed, gone, "{seen}");
        }
    }

    /// The `builder prune` calls of `after_build` with this much free.
    fn cache_after(built: bool, bytes: u64, docker_is: &str) -> Vec<String> {
        let (docker, dir) = docker();
        free(&dir, "free", bytes);
        for name in docker_is.split_whitespace() {
            std::fs::write(dir.join(name), "").unwrap();
        }
        docker.after_build(built);
        calls(&dir)
            .lines()
            .filter_map(|line| line.strip_prefix("builder prune --force "))
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn with_plenty_of_room_the_build_cache_stays_up_to_a_size() {
        assert_eq!(
            cache_after(true, 40 * GB, ""),
            ["--all --max-used-space 6GB"]
        );
    }

    #[test]
    fn with_little_room_or_after_a_failed_build_the_whole_cache_goes() {
        assert_eq!(cache_after(true, 5 * GB, ""), ["--all"]);
        assert_eq!(cache_after(false, 40 * GB, ""), ["--all"]);
        assert_eq!(cache_after(false, 40 * GB, "foreign"), [""; 0]);
    }

    #[test]
    fn an_older_docker_gets_the_option_it_knows() {
        assert_eq!(
            cache_after(true, 40 * GB, "old"),
            ["--all --max-used-space 6GB", "--all --keep-storage 6GB"]
        );
        assert_eq!(
            cache_after(true, 40 * GB, "old ancient").last().unwrap(),
            "--filter until=48h"
        );
    }

    #[test]
    fn tags_keep_a_registry_port() {
        assert_eq!(
            tagged("orbitbot-sandbox:latest", "next"),
            "orbitbot-sandbox:next"
        );
        assert_eq!(tagged("host:5000/box", "next"), "host:5000/box:next");
    }
}
