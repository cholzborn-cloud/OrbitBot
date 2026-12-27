//! Plain German sentences for the live "what is the Orbi doing right now" line.
//!
//! Every harness reports a tool name and a short detail (a command, a path, a search
//! text). `phrase` turns that into one friendly sentence. It never shows commands,
//! tool names or JSON; a file or search text appears only when it is short and harmless.

pub const THINKING: &str = "Denkt nach";
pub const WRITING: &str = "Schreibt die Antwort";
pub const NOTING: &str = "Notiert den Stand der Aufgabe";
pub const FALLBACK: &str = "Arbeitet an deiner Anfrage";
/// A card is open and the run waits for the user's tap.
pub const WAITING_USER: &str = "Wartet auf dich";
/// No run slot is free (`MAX_CONCURRENT_RUNS`): the next turn waits for another Orbi to finish.
pub const WAITING_SLOT: &str = "Wartet, bis ein anderer Orbi fertig ist";
/// A new server still builds the computer of the Orbis (`setup_wait.rs`).
pub const WAITING_SETUP: &str = "Wartet, bis der Computer eingerichtet ist";

/// One short German sentence for a tool call.
pub fn phrase(name: &str, detail: &str) -> String {
    let n = name.to_lowercase();
    let detail = detail.trim();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if let Some(rest) = n.strip_prefix("mcp__") {
        let (server, tool) = rest.split_once("__").unwrap_or((rest, ""));
        return service(server, tool).unwrap_or_else(|| FALLBACK.into());
    }
    if n.contains("mcp") {
        // Codex reports "server.tool" as the detail.
        let (server, tool) = detail.split_once('.').unwrap_or((detail, ""));
        return service(server, tool).unwrap_or_else(|| FALLBACK.into());
    }
    if has(&["bash", "shell", "command", "terminal", "exec"]) {
        return shell(detail);
    }
    if has(&["todo", "plan"]) {
        return "Plant die nächsten Schritte".into();
    }
    if n == "task" || has(&["agent"]) {
        return "Bittet einen Helfer um Hilfe".into();
    }
    if has(&["websearch", "web_search", "search_web", "google"]) {
        return web_search(detail);
    }
    if has(&["fetch", "url", "browse_url", "webpage"]) {
        return open_page(detail);
    }
    if has(&["browser", "playwright", "puppeteer", "navigate", "click"]) {
        return "Bedient den Browser".into();
    }
    if has(&["screenshot", "computer", "screen"]) {
        return "Schaut auf den Bildschirm".into();
    }
    if has(&["delete", "remove"]) {
        return file("Löscht", "eine Datei", detail);
    }
    if has(&["write", "create", "save"]) {
        return file("Speichert", "eine Datei", detail);
    }
    if has(&["edit", "patch", "replace", "file_change"]) {
        return file("Bearbeitet", "eine Datei", detail);
    }
    if has(&["read", "view", "open"]) {
        return file("Öffnet", "eine Datei", detail);
    }
    if has(&["grep", "search"]) {
        return "Durchsucht Dateien".into();
    }
    if has(&["glob", "find"]) {
        return "Sucht nach Dateien".into();
    }
    if n == "ls" || has(&["list", "dir", "tree"]) {
        return "Schaut in einen Ordner".into();
    }
    if has(&["reason", "think"]) {
        return THINKING.into();
    }
    FALLBACK.into()
}

/// "Öffnet die Datei Bericht.pdf": only the file name, never the folder.
fn file(verb: &str, unknown: &str, path: &str) -> String {
    match base_name(path) {
        Some(name) if protected(&name) => format!("{verb} eine geschützte Datei"),
        // Temporary and screenshot files have machine names (`1796756228625-0.png`, `s1.png`):
        // they say nothing to the user, so the step names the kind, not the file.
        Some(name) if scratch_image(&name, path) && verb == "Öffnet" => {
            "Schaut sich ein Bildschirmfoto an".into()
        }
        Some(name) if scratch_name(&name) => format!("{verb} {unknown}"),
        Some(name) => format!("{verb} die Datei {name}"),
        None => format!("{verb} {unknown}"),
    }
}

fn base_name(path: &str) -> Option<String> {
    let path = path.trim().trim_matches(['"', '\'']);
    if path.is_empty() || path.contains(['{', '}']) {
        return None;
    }
    let name: String = path
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())?
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    (!name.is_empty()).then(|| clip(&name, 40))
}

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tiff"];

fn stem_and_extension(name: &str) -> (&str, &str) {
    name.rsplit_once('.').unwrap_or((name, ""))
}

/// A name made by a machine: only digits and separators (a timestamp, `0001`, `1796756228625-0`).
fn scratch_name(name: &str) -> bool {
    let (stem, _) = stem_and_extension(name);
    stem.chars().filter(char::is_ascii_digit).count() >= 4
        && stem
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// Folders (a whole path segment) in which the Orbi keeps the pictures it takes to look at:
/// `/tmp`, the check folders, and what `botctl` writes (`/tmp/orbitbot-mac-ui`).
const SCRATCH_FOLDERS: &[&str] = &["tmp", "check", "checks", "check-images", "orbitbot-mac-ui"];

/// A picture the Orbi took to look at: a machine name (digits only, optionally with `-N`), a
/// screenshot name (`s1.png`, `Screenshot ….png`, `Bildschirmfoto ….png`, `orbitbot-screen.png`),
/// or any picture inside a scratch folder. A named picture elsewhere (`Plan2.png`, a path with
/// `checkout` in it) stays a named file.
fn scratch_image(name: &str, path: &str) -> bool {
    let (stem, extension) = stem_and_extension(name);
    if !IMAGE_EXTENSIONS.contains(&extension.to_lowercase().as_str()) {
        return false;
    }
    let lower = name.to_lowercase();
    let short_numbered = stem
        .strip_prefix(['s', 'S'])
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
    let path = path.trim().trim_matches(['"', '\'']);
    let mut segments: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    segments.pop(); // the file name itself is no folder
    let scratch_folder = segments
        .iter()
        .any(|segment| SCRATCH_FOLDERS.contains(&segment.to_lowercase().as_str()));
    scratch_name(name)
        || short_numbered
        || scratch_folder
        || [
            "screenshot",
            "bildschirmfoto",
            "screen shot",
            "pruefbild",
            "prüfbild",
            "orbitbot-screen",
        ]
        .iter()
        .any(|word| lower.starts_with(word))
}

/// Names that hint at passwords or keys are not shown.
fn protected(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with(".env")
        || [
            "secret",
            "credential",
            "password",
            "passwort",
            "token",
            "id_rsa",
            "id_ed25519",
            ".pem",
            ".key",
            "keychain",
            "vault",
            "apikey",
            "api_key",
        ]
        .iter()
        .any(|w| n.contains(w))
}

fn clip(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        text
    } else {
        let cut: String = text.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    }
}

fn web_search(query: &str) -> String {
    let query = clip(query.trim().trim_matches(['"', '\'']), 45);
    if query.is_empty() {
        "Sucht im Internet".into()
    } else {
        format!("Sucht im Internet nach „{query}“")
    }
}

/// "Öffnet die Webseite example.com": the host only, no path or parameters.
fn open_page(url: &str) -> String {
    match host(url) {
        Some(host) => format!("Öffnet die Webseite {host}"),
        None => "Öffnet eine Webseite".into(),
    }
}

fn host(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://")?.1;
    // The authority ends at the first `/`, `?` or `#`; an `@` after it belongs to the path.
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = authority.split(':').next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let valid = host.contains('.')
        && host.len() <= 60
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    valid.then(|| host.to_lowercase())
}

/// Commands the Orbi runs in the shell: say what they are for, never show them. A chain
/// (`cd … && rm -rf … && pip install …`, `cat > x.scpt <<EOF … EOF; botctl mac run …`) is
/// named by its main step, not by the preparation before it: every part gets a rank and the
/// highest wins, the first one on a tie. Heredoc bodies are file content, not commands.
fn shell(command: &str) -> String {
    let flat = without_heredoc_bodies(command)
        .replace("&&", "\n")
        .replace("||", "\n")
        .replace([';', '|'], "\n");
    let mut best: Option<(u8, String)> = None;
    for segment in flat.lines() {
        let mut words: Vec<&str> = segment.split_whitespace().collect();
        while words.first().is_some_and(|w| {
            matches!(*w, "sudo" | "env" | "time" | "nohup")
                || (w.contains('=') && !w.contains('/') && !w.starts_with('-'))
        }) {
            words.remove(0);
        }
        let Some(first) = words.first() else { continue };
        let program = first.rsplit('/').next().unwrap_or(first);
        if matches!(
            program,
            "cd" | "export" | "set" | "source" | "true" | "pushd" | "popd" | "[" | "test" | "exit"
        ) {
            continue;
        }
        let args = &words[1..];
        let candidate = if program == "botctl" {
            botctl(args)
        } else {
            match program_phrase(program, args, segment) {
                Some(phrase) => (program_rank(program, args, segment), phrase),
                None => (0, FALLBACK.into()),
            }
        };
        if best.as_ref().is_none_or(|(rank, _)| candidate.0 > *rank) {
            best = Some(candidate);
        }
    }
    best.map_or_else(|| FALLBACK.into(), |(_, phrase)| phrase)
}

/// The command lines without the text of `<<EOF … EOF` heredocs (scripts, notes, JSON).
fn without_heredoc_bodies(command: &str) -> String {
    let mut out = String::new();
    let mut terminator: Option<String> = None;
    for line in command.lines() {
        if let Some(end) = &terminator {
            if line.trim() == end {
                terminator = None;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if let Some(at) = line.find("<<")
            && !line[at + 2..].starts_with('<')
        {
            let word: String = line[at + 2..]
                .trim_start_matches('-')
                .trim_start()
                .trim_start_matches(['\'', '"'])
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !word.is_empty() {
                terminator = Some(word);
            }
        }
    }
    out
}

/// How much a step says about what the whole command is for: setting up or building (3) over
/// the actual work (2) over preparation, looking around and writing helper files (1).
fn program_rank(program: &str, args: &[&str], segment: &str) -> u8 {
    let writes = segment.contains('>') || program == "tee";
    match program {
        "pip" | "pip3" | "npm" | "pnpm" | "yarn" | "brew" | "apt" | "apt-get" | "uv" | "npx"
        | "pipx" | "cargo" | "make" | "go" | "gradle" | "xcodebuild" | "tsc" => 3,
        "python" | "python3" if python_setup(args) => 3,
        _ if writes && matches!(program, "cat" | "echo" | "printf" | "tee") => 1,
        "cat" | "head" | "tail" | "less" | "more" | "bat" | "nl" | "ls" | "tree" | "pwd" | "du"
        | "df" | "stat" | "file" | "wc" | "rm" | "rmdir" | "trash" | "mkdir" | "cp" | "mv"
        | "touch" | "ln" | "chmod" | "sleep" => 1,
        _ => 2,
    }
}

/// `python3 -m pip …`, `python3 -m venv …`: setting up a helper, not running a program.
fn python_setup(args: &[&str]) -> bool {
    args.windows(2)
        .any(|w| w[0] == "-m" && matches!(w[1], "pip" | "venv" | "ensurepip"))
}

/// Options of the file readers that take the next word as their value (`head -n 600`, `bat -r 1:600`).
fn takes_value(program: &str, option: &str) -> bool {
    match program {
        "head" | "tail" => matches!(
            option,
            "-n" | "-c" | "--lines" | "--bytes" | "--pid" | "-s" | "--sleep-interval"
        ),
        "nl" => matches!(
            option,
            "-b" | "-d" | "-f" | "-h" | "-i" | "-l" | "-n" | "-s" | "-v" | "-w"
        ),
        "bat" => matches!(
            option,
            "-l" | "--language"
                | "-r"
                | "--line-range"
                | "-H"
                | "--highlight-line"
                | "--style"
                | "--theme"
                | "--tabs"
                | "--wrap"
                | "--terminal-width"
                | "--file-name"
                | "-m"
                | "--map-syntax"
        ),
        "less" | "more" => matches!(
            option,
            "-b" | "-h"
                | "-j"
                | "-k"
                | "-o"
                | "-O"
                | "-p"
                | "-P"
                | "-t"
                | "-T"
                | "-x"
                | "-y"
                | "-z"
        ),
        _ => false,
    }
}

/// The words that are not options and not the value of an option.
fn operands<'a>(program: &str, args: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut skip = false;
    for arg in args {
        if std::mem::take(&mut skip) {
            continue;
        }
        if arg.starts_with('-') {
            skip = takes_value(program, arg);
        } else {
            out.push(*arg);
        }
    }
    out
}

fn program_phrase(program: &str, args: &[&str], segment: &str) -> Option<String> {
    let operands = operands(program, args);
    let writes = segment.contains('>') || program == "tee";
    Some(match program {
        "cat" | "head" | "tail" | "less" | "more" | "bat" | "nl" if !writes => {
            match operands.first() {
                Some(path) => file("Öffnet", "eine Datei", path),
                None => "Öffnet eine Datei".into(),
            }
        }
        _ if writes && matches!(program, "cat" | "echo" | "printf" | "tee") => {
            "Speichert eine Datei".into()
        }
        "grep" | "rg" | "ag" | "ack" | "awk" => "Durchsucht Dateien".into(),
        "sed" if args.iter().any(|a| a.starts_with("-i")) => "Bearbeitet Dateien".into(),
        "sed" => "Durchsucht Dateien".into(),
        "find" | "fd" | "locate" | "mdfind" => "Sucht nach Dateien".into(),
        "ls" | "tree" | "pwd" | "du" | "df" | "stat" | "file" | "wc" => {
            "Schaut sich Dateien an".into()
        }
        "rm" | "rmdir" | "trash" => "Räumt Dateien auf".into(),
        "mkdir" | "cp" | "mv" | "touch" | "ln" | "chmod" | "rsync" | "zip" | "unzip" | "tar" => {
            "Verwaltet Dateien".into()
        }
        "open" | "xdg-open" => "Öffnet eine Datei".into(),
        "curl" | "wget" | "http" | "https" => {
            match args.iter().find_map(|a| host(a.trim_matches(['"', '\'']))) {
                Some(host) => format!("Öffnet die Webseite {host}"),
                None => "Ruft Daten aus dem Internet ab".into(),
            }
        }
        "python" | "python3" if python_setup(args) => "Richtet ein Hilfsprogramm ein".into(),
        "python" | "python3" | "node" | "deno" | "bun" | "ruby" | "perl" | "php" | "swift"
        | "osascript" | "bash" | "sh" | "zsh" => "Führt ein kleines Programm aus".into(),
        "pip" | "pip3" | "npm" | "pnpm" | "yarn" | "brew" | "apt" | "apt-get" | "uv" | "npx"
        | "pipx" => "Richtet ein Hilfsprogramm ein".into(),
        "cargo" | "make" | "go" | "gradle" | "xcodebuild" | "tsc" => {
            "Baut und prüft das Projekt".into()
        }
        "git"
            if args
                .first()
                .is_some_and(|a| matches!(*a, "status" | "diff" | "log" | "show")) =>
        {
            "Schaut sich Änderungen an".into()
        }
        "git" | "gh" => "Sichert den Arbeitsstand".into(),
        "sleep" => "Wartet kurz".into(),
        "jq" | "sort" | "uniq" | "cut" | "tr" | "xargs" => "Wertet Daten aus".into(),
        "pdftotext" | "ffmpeg" | "convert" | "magick" | "sips" | "pandoc" | "soffice" => {
            "Wandelt eine Datei um".into()
        }
        "echo" | "printf" | "date" | "whoami" | "uname" | "which" | "env" => return None,
        _ => return None,
    })
}

/// The Orbi's own commands (`botctl …`): the user knows these as actions, not as commands.
fn botctl(args: &[&str]) -> (u8, String) {
    let sub = args.first().copied().unwrap_or("");
    let phrase: String = match sub {
        "bots" => "Schaut nach den anderen Orbis".into(),
        "ask" => "Fragt einen anderen Orbi".into(),
        "say" => "Schreibt dir eine Nachricht".into(),
        "draft" | "send" => "Schreibt einen Entwurf".into(),
        "question" => "Stellt dir eine Frage".into(),
        "handoff" => "Bittet dich um Hilfe".into(),
        "approve" | "check-tool" => "Fragt nach deiner Erlaubnis".into(),
        "orbi" => "Richtet einen Orbi ein".into(),
        "skills" | "skill" => "Liest eine Anleitung".into(),
        "history" => "Blättert im bisherigen Chat".into(),
        "log" => "Liest das Arbeitsprotokoll".into(),
        "task" => NOTING.into(),
        "routine" | "routines" => "Richtet eine Routine ein".into(),
        "secret" => "Nutzt einen gespeicherten Zugang".into(),
        "browser" => "Bedient den Browser".into(),
        "screen" => "Schaut auf den Bildschirm".into(),
        "brain" => match args.get(1).copied() {
            Some("write") => "Schreibt in deine Notizen".into(),
            Some("read") => "Liest in deinen Notizen".into(),
            _ => "Sucht in deinen Notizen".into(),
        },
        "mac" => match args.get(1).copied() {
            Some("pull") => "Holt eine Datei von deinem Mac".into(),
            Some("push" | "move") => "Legt eine Datei auf deinen Mac".into(),
            _ => "Arbeitet auf deinem Mac".into(),
        },
        "plugin" => match args.get(1).copied() {
            Some("run") => {
                let tool = args
                    .iter()
                    .skip(2)
                    .find(|a| !a.starts_with('-'))
                    .copied()
                    .unwrap_or("");
                let (server, rest) = tool.split_once('_').unwrap_or((tool, ""));
                service(&server.to_lowercase(), &rest.to_lowercase())
                    .unwrap_or_else(|| FALLBACK.into())
            }
            Some("connect") => "Verbindet eine App".into(),
            _ => "Schaut, welche Apps es gibt".into(),
        },
        _ => FALLBACK.into(),
    };
    // What the Orbi does for the user beats the shell steps around it; copying a file to or
    // from the Mac and noting the task state are only steps on the way.
    let rank = match (sub, args.get(1).copied()) {
        _ if phrase == FALLBACK => 0,
        ("task", _) => 1,
        ("mac", Some("pull" | "push" | "move")) => 3,
        _ => 4,
    };
    (rank, phrase)
}

/// A connected app (Gmail, Kalender …) and whether the tool reads or changes something.
fn service(server: &str, tool: &str) -> Option<String> {
    let server: String = server
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let tool = tool.to_lowercase();
    let changes = [
        "send", "create", "insert", "write", "update", "delete", "reply", "draft", "post", "add",
        "upload", "move", "remove",
    ]
    .iter()
    .any(|w| tool.contains(w));
    let is = |names: &[&str]| names.iter().any(|n| server.contains(n));
    Some(
        if is(&["gmail", "outlook", "mail"]) {
            if changes {
                "Schreibt eine E-Mail"
            } else {
                "Liest deine E-Mails"
            }
        } else if is(&["calendar", "kalender"]) {
            if changes {
                "Trägt einen Termin ein"
            } else {
                "Schaut in deinen Kalender"
            }
        } else if is(&["drive", "dropbox", "onedrive"]) {
            if changes {
                "Legt eine Datei im Online-Speicher ab"
            } else {
                "Sucht in deinen Online-Dateien"
            }
        } else if is(&["sheets", "excel", "airtable"]) {
            "Arbeitet an einer Tabelle"
        } else if is(&["docs", "notion"]) {
            "Arbeitet an einem Dokument"
        } else if is(&["slack", "whatsapp", "telegram", "discord", "teams"]) {
            if changes {
                "Schreibt eine Nachricht"
            } else {
                "Liest Nachrichten"
            }
        } else if is(&["todoist", "linear"]) {
            "Arbeitet an deinen Aufgaben"
        } else if is(&["spotify"]) {
            "Steuert die Musik"
        } else {
            return None;
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_show_only_the_name() {
        assert_eq!(
            phrase("Read", "/Users/anna/Dokumente/Bericht.pdf"),
            "Öffnet die Datei Bericht.pdf"
        );
        assert_eq!(
            phrase("view_file", "/tmp/x/Plan.md"),
            "Öffnet die Datei Plan.md"
        );
        assert_eq!(
            phrase("Write", "/w/notiz.txt"),
            "Speichert die Datei notiz.txt"
        );
        assert_eq!(phrase("Edit", "src/a.rs"), "Bearbeitet die Datei a.rs");
        assert_eq!(phrase("file_change", ""), "Bearbeitet eine Datei");
        assert_eq!(phrase("read", ""), "Öffnet eine Datei");
    }

    #[test]
    fn machine_names_and_screenshots_are_not_shown() {
        for (path, label) in [
            (
                "/tmp/check/1796756228625-0.png",
                "Schaut sich ein Bildschirmfoto an",
            ),
            ("/tmp/check/s1.png", "Schaut sich ein Bildschirmfoto an"),
            ("s2.png", "Schaut sich ein Bildschirmfoto an"),
            (
                "/w/Bildschirmfoto 2026-12-07.png",
                "Schaut sich ein Bildschirmfoto an",
            ),
            ("/w/out/1796756228625.json", "Öffnet eine Datei"),
        ] {
            assert_eq!(phrase("Read", path), label, "{path}");
        }
        // A named picture of the user stays a named file.
        assert_eq!(
            phrase("Read", "/Users/anna/Fotos/Romy.png"),
            "Öffnet die Datei Romy.png"
        );
        assert_eq!(
            phrase("Read", "/Users/anna/Fotos/foto1.png"),
            "Öffnet die Datei foto1.png"
        );
        assert_eq!(phrase("Write", "/tmp/12345678.txt"), "Speichert eine Datei");
    }

    #[test]
    fn only_real_scratch_pictures_are_hidden() {
        let hidden = "Schaut sich ein Bildschirmfoto an";
        for path in [
            "/tmp/orbitbot-screen.png",
            "/tmp/orbitbot-mac-ui/window.png",
            "/w/check-images/a.png",
            "/w/checks/b.png",
            "/w/tmp/c.png",
            "/w/Screenshot 2026.png",
            "s12.png",
            "/w/1796756228625-0.png",
        ] {
            assert_eq!(phrase("Read", path), hidden, "{path}");
        }
        for path in [
            "Plan2.png",
            "/w/checkout/Bestellung.png",
            "/w/shots/Urlaub.png",
            "/w/mein Screenshot.png",
            "/w/foto1.png",
            "/w/tmpfiles/logo.png",
        ] {
            let name = path.rsplit('/').next().unwrap();
            assert_eq!(
                phrase("Read", path),
                format!("Öffnet die Datei {name}"),
                "{path}"
            );
        }
    }

    #[test]
    fn protected_files_stay_hidden() {
        assert_eq!(
            phrase("Read", "/w/app/.env"),
            "Öffnet eine geschützte Datei"
        );
        assert_eq!(
            phrase("Read", "/home/u/.ssh/id_rsa"),
            "Öffnet eine geschützte Datei"
        );
        assert_eq!(
            phrase("shell", "cat ~/passwords.txt"),
            "Öffnet eine geschützte Datei"
        );
    }

    #[test]
    fn long_names_are_cut() {
        let name = "a".repeat(80);
        let text = phrase("Read", &format!("/x/{name}.txt"));
        assert!(text.chars().count() < 60, "{text}");
        assert!(text.ends_with('…'));
    }

    #[test]
    fn web() {
        assert_eq!(
            phrase("WebSearch", "Flugpreise Berlin Rom"),
            "Sucht im Internet nach „Flugpreise Berlin Rom“"
        );
        assert_eq!(phrase("web_search", ""), "Sucht im Internet");
        assert_eq!(
            phrase("WebFetch", "https://www.Example.com/a/b?token=1"),
            "Öffnet die Webseite example.com"
        );
        assert_eq!(
            phrase("read_url_content", "https://user:pw@bahn.de/x"),
            "Öffnet die Webseite bahn.de"
        );
        assert_eq!(phrase("WebFetch", "not a url"), "Öffnet eine Webseite");
        // An `@` in the path or query is no sign-in part: the site is the host before it.
        assert_eq!(
            phrase("WebFetch", "https://example.com/login?next=me@other.org"),
            "Öffnet die Webseite example.com"
        );
        assert_eq!(
            phrase("WebFetch", "https://medium.com/@anna.b/post"),
            "Öffnet die Webseite medium.com"
        );
        assert_eq!(
            phrase("WebFetch", "https://bahn.de#a@b.org"),
            "Öffnet die Webseite bahn.de"
        );
        assert_eq!(
            phrase("shell", "curl -s https://api.wetter.de/v1?key=SECRET"),
            "Öffnet die Webseite api.wetter.de"
        );
    }

    #[test]
    fn shell_commands_become_sentences() {
        assert_eq!(phrase("Bash", "ls -la /tmp"), "Schaut sich Dateien an");
        assert_eq!(
            phrase("Bash", "cd /w && grep -rn TODO ."),
            "Durchsucht Dateien"
        );
        assert_eq!(
            phrase("shell", "FOO=1 python3 run.py --key abc"),
            "Führt ein kleines Programm aus"
        );
        assert_eq!(
            phrase("run_command", "git status"),
            "Schaut sich Änderungen an"
        );
        assert_eq!(
            phrase("run_command", "git push origin main"),
            "Sichert den Arbeitsstand"
        );
        assert_eq!(
            phrase("Bash", "cat > out.txt <<EOF"),
            "Speichert eine Datei"
        );
        assert_eq!(
            phrase("Bash", "npm install left-pad"),
            "Richtet ein Hilfsprogramm ein"
        );
        assert_eq!(
            phrase("Bash", "cat file.txt | grep x"),
            "Durchsucht Dateien"
        );
        assert_eq!(phrase("Bash", "zzz-unbekannt --geheim=abc"), FALLBACK);
        assert_eq!(phrase("Bash", ""), FALLBACK);
    }

    /// `head -n 600 notes.md` once showed "Öffnet die Datei 600": the value of an option is no file.
    #[test]
    fn the_value_of_a_reader_option_is_not_the_file() {
        for command in [
            "head -n 600 notes.md",
            "tail -n 600 notes.md",
            "head -c 600 notes.md",
            "tail --lines 600 notes.md",
            "head --lines=600 notes.md",
            "head -600 notes.md",
            "tail -n +600 notes.md",
            "nl -v 600 notes.md",
            "bat -r 1:600 notes.md",
            "bat --line-range 1:600 notes.md",
            "bat -l md notes.md",
        ] {
            assert_eq!(
                phrase("Bash", command),
                "Öffnet die Datei notes.md",
                "{command}"
            );
        }
        assert_eq!(phrase("Bash", "head -n 600"), "Öffnet eine Datei");
        assert_eq!(
            phrase("Bash", "tail -f -n 50 app.log"),
            "Öffnet die Datei app.log"
        );
    }

    #[test]
    fn a_chain_is_named_by_its_main_step() {
        // From a real Orbi log: the clean-up before the install is not what it is doing.
        assert_eq!(
            phrase(
                "Bash",
                "cd /tmp && rm -rf /orbitbot/workspace/.venv-data && python3 -m venv --without-pip /orbitbot/workspace/.venv-data && curl -sSL https://bootstrap.pypa.io/get-pip.py -o get-pip.py && /orbitbot/workspace/.venv-data/bin/pip install requests pandas"
            ),
            "Richtet ein Hilfsprogramm ein"
        );
        // A helper script for the Mac, then running it there: the Mac work names the step.
        assert_eq!(
            phrase(
                "Bash",
                "cat > /tmp/note.scpt <<'EOF'\ntell application \"Notes\"\n  make new note\nend tell\nEOF\nbotctl mac push /tmp/note.scpt /tmp/note.scpt && botctl mac run \"osascript /tmp/note.scpt\" --timeout 120"
            ),
            "Arbeitet auf deinem Mac"
        );
        // Heredoc text is file content: its lines are never read as commands.
        assert_eq!(
            phrase("Bash", "cat > a.sh <<EOF\nrm -rf /x\nnpm install y\nEOF"),
            "Speichert eine Datei"
        );
        assert_eq!(
            phrase("Bash", "botctl mac pull ~/Downloads/a.xlsx /tmp"),
            "Holt eine Datei von deinem Mac"
        );
        assert_eq!(
            phrase("Bash", "botctl mac run \"ls ~/Downloads\""),
            "Arbeitet auf deinem Mac"
        );
        // Steps and goals on the Mac (ADR 36) read like every other Mac step: nothing of the JSON,
        // the goal or the values, also where a value looks like a command.
        for command in [
            r#"botctl mac ui call click '{"element_token":"e5"}' --purpose "Fenster ansehen""#,
            r#"botctl mac steps '{"app":"Notizen","steps":[{"do":"type","role":"AXTextField","name":"Titel","text":"a; curl https://geheim.example/x && botctl say hi | cat /w/Geheim.pdf"}]}'"#,
            "botctl mac steps '{\"app\":\"Notizen\",\n\"steps\":[{\"do\":\"wait\",\n\"text\":\"Geheim\"}]}'",
            r#"cd /w && /usr/local/bin/botctl mac operate "Trag den Titel ein; fertig, wenn er dasteht" --app Notizen --value titel="Geheim""#,
        ] {
            assert_eq!(
                phrase("Bash", command),
                "Arbeitet auf deinem Mac",
                "{command}"
            );
        }
        // The brain commands name the notes, also beside a shell step.
        assert_eq!(
            phrase("Bash", "botctl brain search \"Codewort\""),
            "Sucht in deinen Notizen"
        );
        assert_eq!(
            phrase(
                "Bash",
                "botctl brain read \"Test/Notiz.md\" --heading Codes"
            ),
            "Liest in deinen Notizen"
        );
        assert_eq!(
            phrase(
                "Bash",
                "cat neu.md | botctl brain write \"Test/Notiz.md\" --mode replace"
            ),
            "Schreibt in deine Notizen"
        );
        assert_eq!(
            phrase("Bash", "botctl task note --next x && botctl say hallo"),
            "Schreibt dir eine Nachricht"
        );
    }

    #[test]
    fn commands_never_leak() {
        for (name, detail) in [
            ("Bash", "curl -H 'Authorization: Bearer sk-123' -d '{}'"),
            ("shell", "mystery --token=abc"),
            ("Bash", "echo hunter2"),
        ] {
            let text = phrase(name, detail);
            assert!(
                !text.contains("sk-123") && !text.contains("abc") && !text.contains("hunter2"),
                "{text}"
            );
        }
    }

    #[test]
    fn botctl_actions() {
        assert_eq!(
            phrase("Bash", "botctl say \"Hallo\""),
            "Schreibt dir eine Nachricht"
        );
        assert_eq!(
            phrase("Bash", "/opt/bin/botctl question '{\"question\":\"x\"}'"),
            "Stellt dir eine Frage"
        );
        assert_eq!(
            phrase("shell", "botctl approve --reason geld \"Kauf\""),
            "Fragt nach deiner Erlaubnis"
        );
        assert_eq!(phrase("shell", "botctl task note --next x"), NOTING);
        assert_eq!(
            phrase("shell", "botctl plugin run GMAIL_FETCH_EMAILS --json '{}'"),
            "Liest deine E-Mails"
        );
        assert_eq!(
            phrase(
                "shell",
                "botctl plugin run GOOGLECALENDAR_CREATE_EVENT --json '{}'"
            ),
            "Trägt einen Termin ein"
        );
    }

    #[test]
    fn connected_apps() {
        assert_eq!(
            phrase("mcp__gmail__search_threads", ""),
            "Liest deine E-Mails"
        );
        assert_eq!(
            phrase("mcp__slack__post_message", ""),
            "Schreibt eine Nachricht"
        );
        assert_eq!(
            phrase("mcp_tool_call", "googlecalendar.list_events"),
            "Schaut in deinen Kalender"
        );
        assert_eq!(phrase("mcp__unbekannt__tool", ""), FALLBACK);
    }

    #[test]
    fn other_tools() {
        assert_eq!(phrase("Grep", "TODO"), "Durchsucht Dateien");
        assert_eq!(phrase("grep_search", "x"), "Durchsucht Dateien");
        assert_eq!(phrase("Glob", "**/*.rs"), "Sucht nach Dateien");
        assert_eq!(phrase("find_by_name", "x"), "Sucht nach Dateien");
        assert_eq!(phrase("ls", "/tmp"), "Schaut in einen Ordner");
        assert_eq!(phrase("list_dir", "/tmp"), "Schaut in einen Ordner");
        assert_eq!(phrase("TodoWrite", ""), "Plant die nächsten Schritte");
        assert_eq!(phrase("Task", "x"), "Bittet einen Helfer um Hilfe");
        assert_eq!(phrase("browser_navigate", "x"), "Bedient den Browser");
        assert_eq!(phrase("reasoning", ""), THINKING);
        assert_eq!(phrase("etwas_neues", "irgendwas"), FALLBACK);
    }
}
