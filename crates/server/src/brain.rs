//! The Orbis' brain. Without a connected folder (`settings.brain` is null) it is what an Orbi
//! already has: its `MEMORY.md` and the shared `USER.md`, searchable and readable, never
//! written through the brain commands. With a folder it is that folder on the Mac, worked on
//! through the bridge's shell. This file holds everything that can be tested without a Mac:
//! path checks, heading sections, memory search and the shell scripts for the folder.

use crate::computer::quote;
use crate::runner::App;
use std::io::Read;
use std::path::Path;

pub const MAX_HITS: usize = 50;
pub const HIT_CHARS: usize = 300;
/// Characters shown before a match that lies further into a long line.
const HIT_LEAD: usize = 80;
/// Bytes of a printed line at which `search_script` cuts it.
const MAC_LINE: usize = 1200;
/// A memory file is read up to this size.
pub const MAX_MEMORY_READ: usize = 200 * 1024;
/// One read from the folder crosses the Mac bridge, which cuts its output at 64 KB. Longer notes
/// are read by heading section.
pub const MAX_FOLDER_READ: usize = 60 * 1024;
/// Filename hits in a folder search; the rest of the hits are lines.
pub const MAX_NAME_HITS: usize = 10;
/// Notes in one folder listing (the settings view); the bridge's 64 KB may cut it earlier.
pub const MAX_LIST: usize = 1000;
/// Printed first by every folder script: the login shell (`zsh -lc`) may print before it.
pub const MARK: &str = "@@orbit-brain@@";
pub const MAX_WRITE: usize = 100 * 1024;
pub const MEMORY_NAMES: [&str; 2] = ["MEMORY.md", "USER.md"];
pub const BACKUP_DIR: &str = "06 Archiv/Orbit-Sicherungen";
/// The folder of `BACKUP_DIR` the search leaves out: old versions would crowd out the notes.
const BACKUP_FOLDER: &str = "Orbit-Sicherungen";
/// What `Vault::mask` shows an Orbi in place of a hidden value.
const HIDDEN: &str = "••••••";
pub const MEMORY_MODE_TEXT: &str =
    "Kein Brain-Ordner verbunden. Halte Wissen wie bisher in deinem Gedächtnis (MEMORY.md) fest.";

// Exit codes of the folder scripts.
pub const EXIT_BAD_FOLDER: i64 = 90;
pub const EXIT_ESCAPES: i64 = 91;
pub const EXIT_MKDIR: i64 = 92;
pub const EXIT_BACKUP: i64 = 93;
pub const EXIT_WRITE: i64 = 94;
pub const EXIT_NOT_FOUND: i64 = 44;
pub const EXIT_EXISTS: i64 = 45;
pub const EXIT_NO_HEADING: i64 = 46;
pub const EXIT_TOO_LARGE: i64 = 95;
pub const EXIT_UNREADABLE: i64 = 96;
pub const EXIT_SEARCH: i64 = 97;
pub const EXIT_HIDDEN: i64 = 98;

/// One search hit. Filename hits have no line and no text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub line: Option<usize>,
    pub text: String,
    /// The Mac cut the line (`MAC_LINE`): only its start is shown, a window further in could end
    /// in half of a secret. Not part of the answer.
    pub cut: bool,
}

impl Hit {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({ "path": self.path, "line": self.line, "text": self.text })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Create,
    Append,
    Replace,
}

impl Mode {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "create" => Some(Self::Create),
            "append" => Some(Self::Append),
            "replace" => Some(Self::Replace),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Append => "append",
            Self::Replace => "replace",
        }
    }
}

/// A note path relative to the brain folder: a `.md` file, no absolute or `~` start, no `.`,
/// `..` or empty segment, no control characters.
pub fn validate_path(path: &str) -> Result<String, &'static str> {
    let bad = Err("path must be a relative .md file inside the brain folder");
    if path.is_empty()
        || path.chars().count() > 512
        || path.starts_with('/')
        || path.starts_with('~')
        || path.contains('\\')
        || path.chars().any(char::is_control)
    {
        return bad;
    }
    if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return bad;
    }
    let name = path.rsplit('/').next().unwrap_or("");
    let stem_ok = name.len() > 3 && name.to_ascii_lowercase().ends_with(".md");
    if stem_ok { Ok(path.to_string()) } else { bad }
}

/// The section under `heading`: its line up to the next heading of the same or a higher level.
/// `heading` may be given with or without `#`; the match ignores case. Lines in code fences
/// are never headings.
pub fn section(text: &str, heading: &str) -> Option<String> {
    let wanted = heading.trim().trim_start_matches('#').trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let mut fenced = false;
    let mut start: Option<(usize, usize)> = None; // (line index, level)
    let lines: Vec<&str> = text.lines().collect();
    let mut end = lines.len();
    for (index, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let Some((level, title)) = heading_of(line) else {
            continue;
        };
        match start {
            None if title.to_lowercase() == wanted => start = Some((index, level)),
            Some((_, from)) if level <= from => {
                end = index;
                break;
            }
            _ => {}
        }
    }
    let (first, _) = start?;
    let mut out = lines[first..end].join("\n");
    out.push('\n');
    Some(out)
}

fn heading_of(line: &str) -> Option<(usize, &str)> {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    let rest = line[hashes..].strip_prefix(' ')?;
    (1..=6)
        .contains(&hashes)
        .then(|| (hashes, rest.trim().trim_end_matches('#').trim()))
}

/// A hit's text as shown: the whole line masked first, then cut to `HIT_CHARS`.
pub fn mask_and_clip(hit: &Hit, query: &str, mask: impl Fn(&str) -> String) -> String {
    let query = if hit.cut { "" } else { query };
    clip_around(&mask(&hit.text), query)
}

/// At most `HIT_CHARS` characters of `text`: its start, or, when the first match of `query`
/// lies beyond that, "…" and the text from a little before it.
fn clip_around(text: &str, query: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let folded: Vec<char> = chars.iter().map(|&c| lower(c)).collect();
    let first = spellings(query)
        .iter()
        .filter_map(|spelling| {
            let needle: Vec<char> = spelling.chars().map(lower).collect();
            let at = (!needle.is_empty())
                .then(|| folded.windows(needle.len()).position(|w| w == needle))??;
            Some((at, at + needle.len()))
        })
        .min();
    match first {
        Some((at, end)) if end > HIT_CHARS => std::iter::once('…')
            .chain(chars[at.saturating_sub(HIT_LEAD)..].iter().copied())
            .take(HIT_CHARS)
            .collect(),
        _ => chars.iter().take(HIT_CHARS).collect(),
    }
}

/// Case-insensitive fixed-string search over `(name, text)` pairs: a hit for the name and one
/// per matching line, at most `MAX_HITS`, and whether there were more.
pub fn search_texts(files: &[(&str, &str)], query: &str) -> (Vec<Hit>, bool) {
    let needle = query.to_lowercase();
    let mut hits = Vec::new();
    for (name, _) in files {
        if name.to_lowercase().contains(&needle) {
            hits.push(Hit {
                path: (*name).into(),
                line: None,
                text: String::new(),
                cut: false,
            });
        }
    }
    for (name, text) in files {
        for (index, line) in text.lines().enumerate() {
            if line.to_lowercase().contains(&needle) {
                hits.push(Hit {
                    path: (*name).into(),
                    line: Some(index + 1),
                    text: clip_around(line, query),
                    cut: false,
                });
            }
        }
    }
    let more = hits.len() > MAX_HITS;
    hits.truncate(MAX_HITS);
    (hits, more)
}

/// Reads at most `MAX_READ` bytes of a plain file (no link, no FIFO). A missing file is `None`.
fn read_plain(path: &Path) -> Option<String> {
    let file = crate::attachments::open_plain(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_MEMORY_READ as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The memory-mode brain of one Orbi: its `MEMORY.md` and the shared `USER.md`, as far as they
/// exist, vault values masked.
pub fn memory_files(app: &App, bot_id: &str) -> Vec<(&'static str, String)> {
    let paths = [
        ("MEMORY.md", app.bot_dir(bot_id).join("MEMORY.md")),
        ("USER.md", app.cfg.data_dir.join("USER.md")),
    ];
    paths
        .into_iter()
        .filter_map(|(name, path)| Some((name, app.vault.mask(&read_plain(&path)?))))
        .collect()
}

/// Memory mode `read`: `MEMORY.md` or `USER.md` only.
pub fn memory_read(files: &[(&'static str, String)], path: &str) -> Option<String> {
    MEMORY_NAMES.contains(&path).then_some(())?;
    files
        .iter()
        .find(|(name, _)| *name == path)
        .map(|(_, text)| text.clone())
}

/// The text to write: as given, ending in a newline.
pub fn with_newline(text: &str) -> String {
    if text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    }
}

// ---- Shell scripts for the folder on the Mac -------------------------------------------
// POSIX sh (they run under `zsh -lc` on the Mac) with the brain folder as working directory.
// Every value is quoted. Exit codes above tell the handler what went wrong. Every script prints
// `MARK` first; only the output after it counts (`after_mark`).

/// Start of every script: the marker, a readable-folder check and the helper that checks the
/// real location of a (maybe not yet existing) directory.
const START: &str = r#"printf '%s\n' '@@orbit-brain@@'
ls -- . >/dev/null 2>&1 || exit 96
root=$(pwd -P) || exit 90
real_in_root() {
  a=$1
  while [ ! -d "$a" ]; do a=$(dirname -- "$a"); done
  ar=$(cd -- "$a" && pwd -P) || exit 90
  case "$ar/" in "$root/"*) ;; *) exit 91 ;; esac
}
"#;

/// Locates `$d` (the directory) and `$f` (the file) of `p` inside the folder; `make` creates
/// missing directories.
fn locate(path: &str, make: bool) -> String {
    let mut script = format!(
        "p=./{}\nd=$(dirname -- \"$p\")\nreal_in_root \"$d\"\n",
        quote(path)
    );
    if make {
        script.push_str("mkdir -p -- \"$d\" || exit 92\nreal_in_root \"$d\"\n");
    } else {
        script.push_str("[ -d \"$d\" ] || exit 44\n");
    }
    script.push_str("f=\"$ar/$(basename -- \"$p\")\"\n");
    script.push_str("if [ -L \"$f\" ]; then exit 91; fi\n");
    script
}

/// The text after the first marker line; `None` when the marker never came.
pub fn after_mark(stdout: &str) -> Option<&str> {
    let mut offset = 0;
    for row in stdout.split_inclusive('\n') {
        offset += row.len();
        if row.trim_end_matches(['\r', '\n']) == MARK {
            return Some(&stdout[offset..]);
        }
    }
    None
}

/// The heading as the scripts and `section` compare it: no `#`, trimmed. Empty means none.
pub fn heading_key(heading: &str) -> String {
    heading.trim().trim_start_matches('#').trim().to_string()
}

/// Accented letters as one character and as a letter with a combining mark after it:
/// `(mark, letters, the same letters with the mark)`.
const ACCENTS: &[(char, &str, &str)] = &[
    ('\u{300}', "AEIOUaeiou", "ÀÈÌÒÙàèìòù"),
    (
        '\u{301}',
        "AEIOUYaeiouyCcLlNnRrSsZz",
        "ÁÉÍÓÚÝáéíóúýĆćĹĺŃńŔŕŚśŹź",
    ),
    ('\u{302}', "AEIOUaeiou", "ÂÊÎÔÛâêîôû"),
    ('\u{303}', "ANOano", "ÃÑÕãñõ"),
    ('\u{306}', "AaGg", "ĂăĞğ"),
    ('\u{307}', "IZz", "İŻż"),
    ('\u{308}', "AEIOUaeiouyY", "ÄËÏÖÜäëïöüÿŸ"),
    ('\u{30a}', "AaUu", "ÅåŮů"),
    ('\u{30b}', "OoUu", "ŐőŰű"),
    ('\u{30c}', "CcDdEeLlNnRrSsTtZz", "ČčĎďĚěĽľŇňŘřŠšŤťŽž"),
    ('\u{327}', "CcSs", "ÇçŞş"),
    ('\u{328}', "AaEe", "ĄąĘę"),
];

/// `text` in every spelling of its accents. Many Mac programs write the `Ä` of a file name as `A`
/// and a combining mark, a keyboard types it as one character, and `grep` compares bytes.
fn spellings(text: &str) -> Vec<String> {
    let mut one = text.to_string();
    let mut two = text.to_string();
    for (mark, letters, accented) in ACCENTS {
        for (letter, accented) in letters.chars().zip(accented.chars()) {
            let pair = format!("{letter}{mark}");
            one = one.replace(&pair, &accented.to_string());
            two = two.replace(accented, &pair);
        }
    }
    let mut all = vec![text.to_string()];
    for spelling in [one, two] {
        if !all.contains(&spelling) {
            all.push(spelling);
        }
    }
    all
}

/// Search: lines `F:<path>` for file names (the last path component matches, at most
/// `MAX_NAME_HITS`) and `L:<path>:<line>:<text>` for lines. One row more than fits is printed of
/// each, so `search_was_cut` can tell a full answer from a cut one. A search that could not look
/// at anything exits `EXIT_SEARCH`. Only `grep` runs in a UTF-8 locale (it has to know that `ü`
/// is a small `Ü`): `cut` and `sed` would stop at the first line in an old encoding there.
pub fn search_script(query: &str) -> String {
    let words: String = spellings(query)
        .iter()
        .map(|spelling| format!(" -e {}", quote(spelling)))
        .collect();
    format!(
        "{START}export LC_ALL=C\n\
         list=$(find . \\( -name .obsidian -o -name .git -o -name .trash -o -name {BACKUP_FOLDER} \\) -prune -o -type f -iname '*.md' -print 2>/dev/null)\n\
         fr=$?\n\
         if [ \"$fr\" -ne 0 ] && [ -z \"$list\" ]; then exit 97; fi\n\
         if [ -n \"$list\" ]; then\n\
         nums=$(printf '%s\\n' \"$list\" | sed 's|.*/||' | LC_ALL=en_US.UTF-8 grep -inF{words} | cut -d: -f1 | head -n {} | sed 's/$/p/')\n\
         if [ -n \"$nums\" ]; then printf '%s\\n' \"$list\" | sed -n \"$nums\" | sed 's/^\\.\\///;s/^/F:/'; fi\n\
         fi\n\
         g=$(LC_ALL=en_US.UTF-8 grep -rnIiF --include='*.[mM][dD]' --exclude-dir=.obsidian --exclude-dir=.git --exclude-dir=.trash --exclude-dir={BACKUP_FOLDER}{words} . 2>/dev/null)\n\
         gr=$?\n\
         if [ \"$gr\" -ge 2 ] && [ -z \"$g\" ]; then exit 97; fi\n\
         if [ -n \"$g\" ]; then printf '%s\\n' \"$g\" | head -n {} | cut -c1-{MAC_LINE} | sed 's/^\\.\\///;s/^/L:/'; fi\n\
         exit 0\n",
        MAX_NAME_HITS + 1,
        MAX_HITS - MAX_NAME_HITS + 1,
    )
}

/// List: every note of the folder (`.md`, hidden folders skipped, the backups shown), one
/// relative path per line, sorted, at most `MAX_LIST + 1` lines so a longer list shows as cut.
pub fn list_script() -> String {
    format!(
        "{START}find . \\( -name .obsidian -o -name .git -o -name .trash \\) -prune -o -type f -iname '*.md' -print 2>/dev/null \\\n\
         | sed 's/^\\.\\///' | LC_ALL=C sort | head -n {}\n\
         exit 0\n",
        MAX_LIST + 1,
    )
}

/// The notes in the output of `list_script` and whether there are more than it shows: more than
/// `MAX_LIST` lines, or the bridge cut the output (its last line is then dropped).
pub fn parse_list(stdout: &str, truncated: bool) -> (Vec<String>, bool) {
    let mut notes: Vec<String> = whole_rows(stdout, truncated)
        .lines()
        .filter(|path| validate_path(path).is_ok())
        .map(str::to_string)
        .collect();
    let more = truncated || notes.len() > MAX_LIST;
    notes.truncate(MAX_LIST);
    (notes, more)
}

/// The awk program that cuts a section: the same rules as `section`.
const SECTION_AWK: &str = r##"BEGIN { w = tolower(ENVIRON["W"]); fence = 0; on = 0; lvl = 0; found = 0 }
{
  l = $0; sub(/\r$/, "", l); t = l; sub(/^[ \t]+/, "", t)
  if (substr(t, 1, 3) == "```" || substr(t, 1, 3) == "~~~") { fence = !fence; if (on) print $0; next }
  if (!fence) {
    n = 0
    while (substr(l, n + 1, 1) == "#") n++
    if (n >= 1 && n <= 6 && substr(l, n + 1, 1) == " ") {
      title = substr(l, n + 2)
      gsub(/^[ \t]+|[ \t]+$/, "", title); sub(/#+$/, "", title); gsub(/^[ \t]+|[ \t]+$/, "", title)
      if (!on) { if (tolower(title) == w) { on = 1; lvl = n; found = 1 } }
      else if (n <= lvl) exit
    }
  }
  if (on) print $0
}
END { exit found ? 0 : 46 }"##;

/// Read: prints the note (at most `MAX_FOLDER_READ` bytes, else `EXIT_TOO_LARGE`) or, with a
/// heading, only that section (`EXIT_NO_HEADING` when there is none), cut on the Mac.
pub fn read_script(path: &str, heading: Option<&str>) -> String {
    let mut script = String::from(START);
    script.push_str(&locate(path, false));
    script.push_str("[ -f \"$f\" ] || exit 44\n[ -r \"$f\" ] || exit 96\n");
    match heading {
        None => script.push_str(&format!(
            "n=$(wc -c < \"$f\" | tr -d ' ')\n\
             [ \"$n\" -le {MAX_FOLDER_READ} ] || exit 95\n\
             cat -- \"$f\"\n"
        )),
        Some(heading) => script.push_str(&format!(
            "W={} awk {} \"$f\"\nexit $?\n",
            quote(&heading_key(heading)),
            quote(SECTION_AWK)
        )),
    }
    script
}

/// The settings' view of a note: a line `SIZE:<bytes>`, then the first `MAX_FOLDER_READ` bytes,
/// so a longer note shows its start instead of failing (the view has no heading to read by).
pub fn read_start_script(path: &str) -> String {
    let mut script = String::from(START);
    script.push_str(&locate(path, false));
    script.push_str(&format!(
        "[ -f \"$f\" ] || exit 44\n[ -r \"$f\" ] || exit 96\n\
         n=$(wc -c < \"$f\" | tr -d ' ')\n\
         printf 'SIZE:%s\\n' \"$n\"\n\
         head -c {MAX_FOLDER_READ} < \"$f\"\n"
    ));
    script
}

/// The text in the output of `read_start_script` and whether it is only the start of the note.
/// A cut text ends after its last whole line (a cut may split a character); a start without a
/// line break (one long line) stays as it came.
pub fn parse_start(stdout: &str, truncated: bool) -> (String, bool) {
    let (size, text) = stdout.split_once('\n').unwrap_or((stdout, ""));
    let size = size
        .strip_prefix("SIZE:")
        .and_then(|n| n.trim().parse::<usize>().ok());
    let cut = truncated || size.is_some_and(|n| n > MAX_FOLDER_READ);
    if !cut {
        return (text.to_string(), false);
    }
    let whole = whole_rows(text, true);
    (
        if whole.is_empty() { text } else { whole }.to_string(),
        true,
    )
}

/// The part of the note name that goes into a backup file name: `/` as `__`, no `.md`, at most
/// 100 bytes (the end of the path), then a hash of the whole path so cut names stay apart.
pub fn backup_name(path: &str) -> String {
    let flat = if path.to_ascii_lowercase().ends_with(".md") {
        &path[..path.len() - 3]
    } else {
        path
    }
    .replace('/', "__");
    let mut start = flat.len().saturating_sub(100);
    while !flat.is_char_boundary(start) {
        start += 1;
    }
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{}-{:08x}", &flat[start..], hash & 0xffff_ffff)
}

/// Write: `create` (fails with 45 when the note exists), `append` and `replace` (both need
/// the note, 44 otherwise). `replace` first copies the old note into the backup folder and
/// prints `BACKUP:<relative path>`, then writes a temporary file next to the note and moves it
/// over the note, so the note is never half written. `text` is written as is. A `replace` with
/// more hidden values (`HIDDEN`) than the note itself holds is refused with `EXIT_HIDDEN`: the
/// Orbi read the note masked, and its dots would overwrite the real words.
pub fn write_script(path: &str, mode: Mode, text: &str) -> String {
    let mut script = String::from(START);
    script.push_str(&locate(path, mode == Mode::Create));
    script.push_str(&format!("t={}\nl={}\n", quote(text), text.len()));
    // `printf` of zsh reports no write that stopped on a full disk: the length tells.
    script.push_str("size() { echo $(($(wc -c < \"$1\"))); }\n");
    match mode {
        Mode::Create => script.push_str(
            "if [ -e \"$f\" ]; then exit 45; fi\n\
             ( set -C; : > \"$f\" ) 2>/dev/null || { if [ -e \"$f\" ] || [ -L \"$f\" ]; then exit 45; fi; exit 94; }\n\
             printf '%s' \"$t\" >> \"$f\" && [ \"$(size \"$f\")\" -eq \"$l\" ] || { rm -f -- \"$f\"; exit 94; }\n",
        ),
        Mode::Append => script.push_str(
            "[ -f \"$f\" ] || exit 44\n\
             if [ -s \"$f\" ] && [ -n \"$(tail -c 1 -- \"$f\")\" ]; then printf '\\n' >> \"$f\" || exit 94; fi\n\
             n=$(size \"$f\")\n\
             printf '%s' \"$t\" >> \"$f\" && [ \"$(size \"$f\")\" -eq \"$((n + l))\" ] || exit 94\n",
        ),
        Mode::Replace => {
            let name = backup_name(path);
            script.push_str("[ -f \"$f\" ] || exit 44\n");
            let hidden = text.matches(HIDDEN).count();
            if hidden > 0 {
                script.push_str(&format!(
                    "[ \"$(LC_ALL=C grep -aoF -e '{HIDDEN}' -- \"$f\" | wc -l)\" -ge {hidden} ] || exit 98\n"
                ));
            }
            script.push_str(&format!(
                "\
                 nd=$ar\n\
                 bdir={}\n\
                 real_in_root \"$bdir\"\n\
                 mkdir -p -- \"$bdir\" || exit 92\n\
                 real_in_root \"$bdir\"\n\
                 b=\"$bdir/\"{}\"-$(date +%Y%m%d-%H%M%S).md\"\n\
                 if [ -e \"$b\" ]; then b=\"$bdir/\"{}\"-$(date +%Y%m%d-%H%M%S)-$$.md\"; fi\n\
                 cp -p -- \"$f\" \"$b\" || exit 93\n\
                 tmp=$(mktemp \"$nd/.orbit-tmp.XXXXXX\") || {{ printf 'BACKUP:%s\\n' \"$b\"; exit 94; }}\n\
                 if cp -p -- \"$f\" \"$tmp\" && printf '%s' \"$t\" > \"$tmp\" && [ \"$(size \"$tmp\")\" -eq \"$l\" ] && mv -f -- \"$tmp\" \"$f\"; then :; else rm -f -- \"$tmp\"; printf 'BACKUP:%s\\n' \"$b\"; exit 94; fi\n\
                 printf 'BACKUP:%s\\n' \"$b\"\n",
                quote(BACKUP_DIR),
                quote(&name),
                quote(&name),
            ));
        }
    }
    script.push_str("exit 0\n");
    script
}

/// The exit code of `folder_guard_script` when every target was checked and none is a note in
/// the folder. Any other code but 0 (a shell that stopped at an error exits 1) is no answer.
pub const GUARD_ELSEWHERE: i64 = 3;

/// Turns an overwrite check of the approvals crate (a `chk() { … }` line, then one
/// `chk <target> && exit 0` line per path the command writes, then `exit 1`) into a check that
/// exits 0 when one of those paths is a Markdown note (`.md`) in the brain folder `folder`, new
/// notes and folders included, and `GUARD_ELSEWHERE` when none is (also when the folder is
/// missing; a folder that is there but cannot be entered gives no answer). Other files (a PDF, a picture) may still be put there: `botctl brain write` only
/// writes notes. A folder counts like a note: an existing folder, a path that ends in `/`, or a
/// name without an extension (`cp -R ~/Export ~/Brain/` writes `~/Brain/Export`, `rsync` and
/// `ditto` the folder itself), since what lands in it cannot be told. A missing part of a path with
/// `..` in it gives no answer: a folder or link the same command makes first could lead anywhere.
/// A folder on the way that cannot be entered gives no answer either. A target is placed by the real path of its nearest existing folder, so `~`,
/// `$HOME`, relative paths (the check runs in the command's `cwd`) and symlinks all count. The
/// real path of the last folder is kept, so a glob over thousands of notes in one folder starts
/// one process, not one per note. `None` when `check` is not in that form. Appends (`>>`, `tee
/// -a`) are not in the check: they keep the old text, like `botctl brain write --mode append`.
pub fn folder_guard_script(check: &str, folder: &str) -> Option<String> {
    let (head, checks) = check.split_once('\n')?;
    if !head.starts_with("chk() ") {
        return None;
    }
    // A check in another form keeps its `exit 1`: no answer, never a silent "elsewhere".
    let checks = checks.strip_suffix("exit 1\n").unwrap_or(checks);
    // `settings.brain` may be `~/…` (the bridge resolves it as the cwd of `brain_run`).
    let folder = match folder.strip_prefix('~') {
        Some("") => "\"$HOME\"".to_string(),
        Some(rest) if rest.starts_with('/') => format!("\"$HOME\"{}", quote(rest)),
        _ => quote(folder),
    };
    // Any case of a known file ending: `*.[pP][dD][fF]|…`.
    let files = FILE_ENDINGS
        .iter()
        .map(|ending| {
            let any_case: String = ending
                .chars()
                .map(|c| format!("[{}{}]", c, c.to_ascii_uppercase()))
                .collect();
            format!("*.{any_case}")
        })
        .collect::<Vec<_>>()
        .join("|");
    Some(format!(
        "unset CDPATH\n\
         _groot=$(cd -P -- {folder} >/dev/null 2>&1 && pwd -P) || {{ [ -e {folder} ] && exit 1; exit {GUARD_ELSEWHERE}; }}\n\
         _gl=; _gi=1\n\
         chk() {{\n\
         if [ -L \"$1\" ]; then _gt=$(realpath -- \"$1\" 2>/dev/null) || exit 1; set -- \"$_gt\"; fi\n\
         if [ -d \"$1\" ]; then _gd=$1\n\
         else\n\
         case \"$1\" in *.[mM][dD]|*/) ;; *) [ -e \"$1\" ] && return 1; case \"${{1##*/}}\" in {files}) return 1;; esac;; esac\n\
         case \"$1\" in */*) _gd=${{1%/*}}; _gd=${{_gd:-/}};; *) _gd=.;; esac\n\
         while [ ! -d \"$_gd\" ]; do\n\
         case \"/$_gd/\" in */../*) exit 1;; esac\n\
         _gd=$(dirname -- \"$_gd\")\n\
         done\n\
         fi\n\
         if [ \"$_gd\" != \"$_gl\" ]; then\n\
         _gl=$_gd\n\
         _gr=$(cd -P -- \"$_gd\" >/dev/null 2>&1 && pwd -P) || exit 1\n\
         case \"$_gr/\" in \"$_groot\"/*) _gi=0;; *) _gi=1;; esac\n\
         fi\n\
         return $_gi\n\
         }}\n\
         {checks}exit {GUARD_ELSEWHERE}\n"
    ))
}

/// Endings of files that are no note and may go into the brain folder (attachments). A new name
/// with another ending (`Notes.v2`, `Archiv.2024`) may be a folder and is checked like one.
const FILE_ENDINGS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "heic", "gif", "webp", "svg", "tif", "tiff", "bmp", "txt", "rtf",
    "csv", "tsv", "json", "xml", "yaml", "yml", "html", "zip", "mov", "mp4", "m4v", "mp3", "m4a",
    "wav", "aac", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pages", "numbers", "key", "epub",
    "ics", "vcf",
];

/// A word of a command without quotes and backslashes: `\ln`, `l''n` and `"l"n` are `ln`.
fn bare(word: &str) -> String {
    word.chars()
        .filter(|c| !matches!(c, '"' | '\'' | '\\'))
        .collect()
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || ";&|()`$".contains(c))
        .map(bare)
        .filter(|w| !w.is_empty())
        .collect()
}

/// `text` (a command) runs `ln` or `link`, which can make a link the rest of the command then
/// writes through.
pub fn makes_link(text: &str) -> bool {
    words(text)
        .iter()
        .any(|word| matches!(word.rsplit('/').next(), Some("ln" | "link")))
}

/// `text` (a command) makes new files without overwriting any, so the overwrite check finds no
/// target in it: `cp -n`, `mv -n`, `rsync --ignore-existing`, `unzip`, `git clone`, `touch`.
pub fn creates_without_overwrite(text: &str) -> bool {
    let words = words(text);
    let program = |names: &[&str]| {
        words
            .iter()
            .any(|w| names.contains(&w.rsplit('/').next().unwrap_or("")))
    };
    let no_clobber = words.iter().any(|w| {
        matches!(w.as_str(), "--ignore-existing" | "--no-clobber")
            || (w.starts_with('-') && !w.starts_with("--") && w.contains('n'))
    });
    program(&["unzip", "touch"])
        || (program(&["git"]) && words.iter().any(|w| w == "clone"))
        || (no_clobber && program(&["cp", "mv", "rsync", "ditto"]))
}

/// `text` (a command or a path) names the brain folder `folder` as a path: its last folder name
/// right after a `/`, or at the start of a word and followed by a `/` (a relative path like
/// `Brain/*.md` after `cd ~`), also quoted (`~/"Second Brain"/`) or with blanks escaped
/// (`Second\ Brain`), and followed by the end, a `/`, a quote, a blank, a glob or a shell sign.
/// Compared without case, like the Mac's file system. For a write whose targets the overwrite
/// check cannot read even with its globs expanded (a variable, a command substitution), this is
/// all the server can tell before it runs.
pub fn names_folder(text: &str, folder: &str) -> bool {
    let name = folder
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    if name.is_empty() || name == "~" {
        return false;
    }
    // Quotes only group a word: `~/"Second Brain"/x` is `~/Second Brain/x`.
    let text: String = text
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '"' | '\''))
        .collect();
    let name = name.to_lowercase();
    let escaped = name.replace(' ', "\\ ");
    [name, escaped].iter().any(|name| {
        text.match_indices(name.as_str()).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + name.len()..].chars().next();
            let ends = after.is_none_or(|c| c.is_whitespace() || "/;)*?&|<>".contains(c));
            match before {
                Some('/') => ends,
                // A relative path: the word starts with the name and goes on into it.
                None => after == Some('/'),
                Some(c) if c.is_whitespace() || "=(;&|<>".contains(c) => after == Some('/'),
                _ => false,
            }
        })
    })
}

/// The complete rows of `stdout`; when the bridge cut the output, the last row is not complete.
pub fn whole_rows(stdout: &str, truncated: bool) -> &str {
    if truncated {
        stdout.rfind('\n').map_or("", |end| &stdout[..=end])
    } else {
        stdout
    }
}

/// Whether the output of `search_script` holds more hits than `parse_search_output` keeps (or the
/// bridge cut it), so a count of the hits is not all there is.
pub fn search_was_cut(stdout: &str, truncated: bool) -> bool {
    let count = |kind: &str| stdout.lines().filter(|row| row.starts_with(kind)).count();
    truncated || count("F:") > MAX_NAME_HITS || count("L:") > MAX_HITS - MAX_NAME_HITS
}

/// The hits in the output of `search_script`: names first, then lines, at most `MAX_HITS`.
pub fn parse_search_output(stdout: &str) -> Vec<Hit> {
    let mut names = Vec::new();
    let mut lines = Vec::new();
    for row in stdout.lines() {
        if let Some(path) = row.strip_prefix("F:") {
            names.push(Hit {
                path: path.into(),
                line: None,
                text: String::new(),
                cut: false,
            });
        } else if let Some(rest) = row.strip_prefix("L:")
            && let Some(mut hit) = split_line_hit(rest)
        {
            hit.cut = row.len() >= MAC_LINE;
            lines.push(hit);
        }
    }
    names.truncate(MAX_NAME_HITS);
    lines.truncate(MAX_HITS - MAX_NAME_HITS);
    names.append(&mut lines);
    names
}

/// `path:12:text` → hit. The path ends at the first `:<digits>:`.
fn split_line_hit(row: &str) -> Option<Hit> {
    let mut from = 0;
    while let Some(offset) = row[from..].find(':') {
        let colon = from + offset;
        let rest = &row[colon + 1..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && rest[digits..].starts_with(':') {
            return Some(Hit {
                path: row[..colon].into(),
                line: rest[..digits].parse().ok(),
                text: rest[digits + 1..].to_string(),
                cut: false,
            });
        }
        from = colon + 1;
    }
    None
}

/// The backup path of a replace, from its script output.
pub fn parse_backup(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .find_map(|row| row.strip_prefix("BACKUP:"))
        .map(|path| path.trim_start_matches("./").to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_command_names_the_brain_folder_in_every_spelling() {
        use super::names_folder;
        let folder = "/Users/test/Second Brain";
        for text in [
            "sed -i '' 's/a/b/' '/Users/test/Second Brain/'*.md",
            "printf x > '/Users/x/Second Brain/Notiz [alt].md'",
            "sed -i '' 's/a/b/' ~/Second\\ Brain/*.md",
            "cd \"$HOME/second brain\" && sed -i '' s/a/b/ *.md",
            "/Users/test/Second Brain",
        ] {
            assert!(names_folder(text, folder), "{text}");
        }
        assert!(names_folder("sed -i '' 's/a/b/' ~/Brain/*.md", "~/Brain"));
        // Quoted right after the `/`, and relative after `cd ~` (2026-12-17).
        for text in [
            "sed -i '' s/a/b/ ~/\"Second Brain\"/$f",
            "sed -i '' s/a/b/ ~/'Second Brain'/$f",
            "cd ~ && sed -i '' s/a/b/ 'Second Brain'/$f",
        ] {
            assert!(names_folder(text, folder), "{text}");
        }
        assert!(names_folder("cd ~ && sed -i '' s/a/b/ Brain/$f", "~/Brain"));
        assert!(!names_folder(
            "cd ~ && sed -i '' s/a/b/ MyBrain/$f",
            "~/Brain"
        ));
        assert!(names_folder("~/Brain/", "~/Brain/"));
        for text in [
            "sed -i '' 's/a/b/' ~/Downloads/*.md",
            "cp ~/Second Brainstorm/x \"$X\"",
            "echo Second Brain",
        ] {
            assert!(!names_folder(text, folder), "{text}");
        }
        // Reads of the folder never reach this check: they write nothing.
        for read in [
            "cat ~/Brain/*.md",
            "find ~/Brain -name '*.md' | xargs grep foo",
            "grep -rl Hund ~/Brain",
        ] {
            assert_eq!(
                approvals::classify_mac_overwrite(read),
                approvals::MacOverwrite::Nothing,
                "{read}"
            );
        }
        assert!(!names_folder("sed -i x ~/a", "~"));
        assert!(!names_folder("sed -i x /a", ""));
    }

    use super::*;
    use crate::approvals;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::process::Command;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orbitbot-brain-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    /// Runs a script with `shell` in `dir`: (exit code, stdout after the marker).
    fn run_in(shell: &str, dir: &Path, script: &str) -> (i64, String) {
        let out = Command::new(shell)
            .arg("-c")
            .arg(script)
            .current_dir(dir)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        (
            i64::from(out.status.code().unwrap()),
            after_mark(&stdout).unwrap_or("").to_string(),
        )
    }

    thread_local!(static SHELL: std::cell::Cell<&'static str> = const { std::cell::Cell::new("/bin/sh") });

    /// Runs a script with the shell of the running test (see `each_shell`).
    fn sh(dir: &Path, script: &str) -> (i64, String) {
        run_in(SHELL.get(), dir, script)
    }

    /// Runs a test body with `/bin/sh` and, where it exists, with `zsh -c` (the Mac runs the
    /// scripts in `zsh -lc`).
    fn each_shell(body: fn()) {
        for shell in ["/bin/sh", "/bin/zsh"] {
            if Path::new(shell).exists() {
                SHELL.set(shell);
                body();
            }
        }
        SHELL.set("/bin/sh");
    }

    #[test]
    fn paths_are_checked() {
        for good in ["a.md", "Projekte/Orbit Notiz.md", "a/b/c.MD", "ä ö.md"] {
            assert_eq!(validate_path(good).unwrap(), good);
        }
        for bad in [
            "",
            "/x.md",
            "~/x.md",
            "~x.md",
            "../x.md",
            "a/../../x.md",
            "a/./b.md",
            "a//b.md",
            "x.txt",
            "x",
            ".md",
            "a/.md",
            "a\\b.md",
            "a\nb.md",
            "a/",
        ] {
            assert!(validate_path(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn sections_run_to_the_next_heading_of_the_same_or_higher_level() {
        let text = "# Titel\nintro\n## Eins\na\n### Unter\nb\n## Zwei\nc\n```\n## Kein Titel\n```\n# Ende\nz\n";
        assert_eq!(section(text, "Eins").unwrap(), "## Eins\na\n### Unter\nb\n");
        assert_eq!(
            section(text, "## eins").unwrap(),
            "## Eins\na\n### Unter\nb\n"
        );
        assert_eq!(
            section(text, "Zwei").unwrap(),
            "## Zwei\nc\n```\n## Kein Titel\n```\n"
        );
        assert!(section(text, "Kein Titel").is_none());
        assert!(section(text, "Fehlt").is_none());
        assert!(section(text, "  ").is_none());
        assert_eq!(section(text, "Ende").unwrap(), "# Ende\nz\n");
        assert!(section("#nichts\n", "nichts").is_none());
    }

    #[test]
    fn memory_search_hits_both_files_with_lines_and_names() {
        let memory = "Start\nDer Hund heißt Rex\n";
        let user = "Name: Anna\nsie mag HUND und Katze\n";
        let (hits, more) = search_texts(&[("MEMORY.md", memory), ("USER.md", user)], "hund");
        assert!(!more);
        assert_eq!(
            hits,
            vec![
                Hit {
                    path: "MEMORY.md".into(),
                    line: Some(2),
                    text: "Der Hund heißt Rex".into(),
                    cut: false,
                },
                Hit {
                    path: "USER.md".into(),
                    line: Some(2),
                    text: "sie mag HUND und Katze".into(),
                    cut: false,
                },
            ]
        );
        let (by_name, _) = search_texts(&[("MEMORY.md", ""), ("USER.md", "")], "user");
        assert_eq!(by_name.len(), 1);
        assert_eq!((by_name[0].line, by_name[0].text.as_str()), (None, ""));
        let long = format!("treffer {}", "x".repeat(900));
        let hit = &search_texts(&[("MEMORY.md", &long)], "treffer").0[0];
        assert_eq!(hit.text.chars().count(), HIT_CHARS);
        let many = "treffer\n".repeat(80);
        let (hits, more) = search_texts(&[("MEMORY.md", &many)], "treffer");
        assert_eq!((hits.len(), more), (MAX_HITS, true));
    }

    #[test]
    fn a_match_far_into_a_long_line_is_in_the_shown_text() {
        let filler = "Füße und Öl. ".repeat(50);
        for (line, query) in [
            (format!("{filler}Zahnarzt Müller am Montag"), "zahnarzt"),
            (
                format!("{filler}{filler}{filler}Zahnarzt Müller"),
                "Mu\u{308}ller",
            ),
        ] {
            let hit = Hit {
                path: "n.md".into(),
                line: Some(1),
                text: line,
                cut: false,
            };
            let shown = mask_and_clip(&hit, query, str::to_string);
            assert!(
                shown.starts_with('…') && shown.contains("Müller"),
                "{shown}"
            );
            assert!(shown.chars().count() <= HIT_CHARS);
            // Clipping again changes nothing.
            let again = Hit {
                text: shown.clone(),
                ..hit
            };
            assert_eq!(mask_and_clip(&again, query, str::to_string), shown);
        }
        let memory = format!("{filler}Zahnarzt");
        let hit = &search_texts(&[("MEMORY.md", &memory)], "zahnarzt").0[0];
        assert!(hit.text.ends_with("Zahnarzt"), "{}", hit.text);
    }

    #[test]
    fn the_window_around_a_match_shows_no_secret() {
        let filler = "x".repeat(600);
        let hit = Hit {
            path: "n.md".into(),
            line: Some(1),
            text: format!("{filler} geheim123 Zahnarzt"),
            cut: false,
        };
        let shown = mask_and_clip(&hit, "zahnarzt", |t| t.replace("geheim123", "••••••"));
        assert!(shown.contains("•••••• Zahnarzt") && !shown.contains("geheim"));
    }

    /// The Mac cut this line: it keeps showing its start, the edge may hold half of a secret.
    #[test]
    fn a_line_the_mac_cut_shows_its_start() {
        let row = format!("L:a.md:1:{}Zahnarzt{}", "x".repeat(600), "y".repeat(600));
        let hit = &parse_search_output(&row)[0];
        assert!(hit.cut);
        let shown = mask_and_clip(hit, "zahnarzt", str::to_string);
        assert_eq!(shown, "x".repeat(HIT_CHARS));
    }

    #[test]
    fn memory_read_knows_only_its_two_files() {
        let files = vec![("MEMORY.md", "m".to_string()), ("USER.md", "u".to_string())];
        assert_eq!(memory_read(&files, "MEMORY.md").unwrap(), "m");
        assert_eq!(memory_read(&files, "USER.md").unwrap(), "u");
        assert!(memory_read(&files, "other.md").is_none());
        assert!(memory_read(&files, "memory.md").is_none());
    }

    #[test]
    fn folder_search_finds_text_and_names_and_skips_hidden_folders() {
        each_shell(folder_search_finds_text_and_names_and_skips_hidden_folders_body);
    }

    fn folder_search_finds_text_and_names_and_skips_hidden_folders_body() {
        let dir = temp("search");
        fs::create_dir_all(dir.join("Projekte")).unwrap();
        fs::create_dir_all(dir.join(".obsidian")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(
            dir.join("Projekte/Plan.md"),
            "eins\nDer Zebra-Plan: 12:30 Uhr\n",
        )
        .unwrap();
        fs::write(dir.join("Zebra Liste.md"), "nichts\n").unwrap();
        fs::write(dir.join("notiz.txt"), "zebra\n").unwrap();
        fs::write(dir.join(".obsidian/zebra.md"), "zebra\n").unwrap();
        fs::write(dir.join(".git/zebra.md"), "zebra\n").unwrap();
        let (code, out) = sh(&dir, &search_script("zEBRA"));
        assert_eq!(code, 0);
        let hits = parse_search_output(&out);
        assert_eq!(
            hits,
            vec![
                Hit {
                    path: "Zebra Liste.md".into(),
                    line: None,
                    text: String::new(),
                    cut: false,
                },
                Hit {
                    path: "Projekte/Plan.md".into(),
                    line: Some(2),
                    text: "Der Zebra-Plan: 12:30 Uhr".into(),
                    cut: false,
                },
            ]
        );
        // A query with quotes and shell characters is matched literally.
        fs::write(dir.join("q.md"), "it's $(x) `y` * done\n").unwrap();
        let (_, out) = sh(&dir, &search_script("it's $(x) `y` *"));
        assert_eq!(parse_search_output(&out)[0].path, "q.md");
        let (code, out) = sh(&dir, &search_script("gibtesnicht"));
        assert_eq!((code, out.as_str()), (0, ""));
    }

    /// Every `replace` leaves a full copy with the note's name: the copies filled the hits, and
    /// the Orbi answered from an old version.
    #[test]
    fn folder_search_finds_the_note_and_not_its_old_versions() {
        each_shell(|| {
            let dir = temp("search-backups");
            fs::create_dir_all(dir.join("Projekte")).unwrap();
            fs::create_dir_all(dir.join(BACKUP_DIR)).unwrap();
            assert!(BACKUP_DIR.ends_with(&format!("/{BACKUP_FOLDER}")));
            fs::write(dir.join("Projekte/Reise.md"), "Flug nach Lissabon\n").unwrap();
            for n in 0..45 {
                let copy = format!("{BACKUP_DIR}/Projekte__Reise-{n:02}.md");
                fs::write(dir.join(copy), "Flug nach Lissabon im Mai\n").unwrap();
            }
            for query in ["Reise", "Lissabon"] {
                let (code, out) = sh(&dir, &search_script(query));
                let hits = parse_search_output(&out);
                assert_eq!((code, hits.len()), (0, 1), "{query}: {out}");
                assert_eq!(hits[0].path, "Projekte/Reise.md");
                assert!(!search_was_cut(&out, false));
            }
            fs::remove_dir_all(&dir).unwrap();
        });
    }

    /// Runs `script` with no locale at all, like a service or an older macOS, or with `locale`.
    fn sh_locale(dir: &Path, script: &str, locale: Option<&str>) -> (i64, String) {
        let mut command = Command::new(SHELL.get());
        command.arg("-c").arg(script).current_dir(dir);
        for name in ["LANG", "LC_ALL", "LC_CTYPE"] {
            command.env_remove(name);
        }
        if let Some(locale) = locale {
            command.env("LC_ALL", locale);
        }
        let out = command.output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        (
            i64::from(out.status.code().unwrap()),
            after_mark(&stdout).unwrap_or("").to_string(),
        )
    }

    #[test]
    fn folder_search_finds_umlauts_in_every_spelling() {
        assert_eq!(
            spellings("Ärzte"),
            ["Ärzte".to_string(), "A\u{308}rzte".into()]
        );
        assert_eq!(
            spellings("A\u{308}rzte"),
            ["A\u{308}rzte".to_string(), "Ärzte".into()]
        );
        assert_eq!(spellings("Plan"), ["Plan"]);
        for (mark, letters, accented) in ACCENTS {
            assert_eq!(
                letters.chars().count(),
                accented.chars().count(),
                "{mark:?}"
            );
        }
        each_shell(|| {
            let dir = temp("umlauts");
            fs::write(dir.join("A\u{308}rzte.md"), "Die Übung am Montag\n").unwrap();
            fs::write(dir.join("Öl.md"), "Cafe\u{301} am Eck\n").unwrap();
            // Every Mac has the UTF-8 locale that knows `ü` as a small `Ü`; a Linux may not.
            let mut cases = vec![("Ärzte", None), ("A\u{308}rzte", None), ("Café", Some(1))];
            if cfg!(target_os = "macos") {
                cases.extend([("ärzte", None), ("öl", None), ("übung", Some(1))]);
            }
            for locale in [None, Some("en_US.UTF-8")] {
                for (query, line) in &cases {
                    let (code, out) = sh_locale(&dir, &search_script(query), locale);
                    let hits = parse_search_output(&out);
                    assert_eq!((code, hits.len()), (0, 1), "{query} {locale:?}: {out}");
                    assert_eq!(hits[0].line, *line, "{query}");
                }
            }
            fs::remove_dir_all(&dir).unwrap();
        });
    }

    /// One note in an old encoding ended the list of hits in a UTF-8 locale, without a word.
    #[test]
    fn a_note_in_an_old_encoding_does_not_end_the_search() {
        each_shell(|| {
            let dir = temp("latin1");
            for n in 0..6 {
                let text: &[u8] = if n == 2 {
                    b"Zebra f\xfcr alle\n"
                } else {
                    b"Zebra\n"
                };
                fs::write(dir.join(format!("n{n}.md")), text).unwrap();
            }
            for locale in [None, Some("en_US.UTF-8")] {
                let (code, out) = sh_locale(&dir, &search_script("Zebra"), locale);
                let hits = parse_search_output(&out);
                assert_eq!((code, hits.len()), (0, 6), "{locale:?}: {out}");
            }
            fs::remove_dir_all(&dir).unwrap();
        });
    }

    /// The Orbi reads a note with vault values hidden, so its new text holds the dots.
    #[test]
    fn a_replace_never_writes_the_dots_of_a_hidden_value() {
        each_shell(|| {
            let dir = temp("hidden");
            let replace = |text: &str| sh(&dir, &write_script("n.md", Mode::Replace, text)).0;
            let note = || fs::read_to_string(dir.join("n.md")).unwrap();
            fs::write(dir.join("n.md"), "WLAN: geheim-4711\n").unwrap();
            assert_eq!(replace("# WLAN\n••••••\n"), EXIT_HIDDEN);
            assert_eq!(note(), "WLAN: geheim-4711\n");
            assert!(!dir.join(BACKUP_DIR).exists());
            // Dots of the user's own stay, but no further ones come.
            let own = "PIN: ••••••\nWLAN: geheim-4711\n";
            fs::write(dir.join("n.md"), own).unwrap();
            assert_eq!(replace("PIN: ••••••\nWLAN: ••••••\n"), EXIT_HIDDEN);
            assert_eq!(note(), own);
            assert_eq!(replace("PIN: ••••••\n"), 0);
            assert_eq!(note(), "PIN: ••••••\n");
            fs::remove_dir_all(&dir).unwrap();
        });
    }

    /// The settings' view shows the start of a note that is too long to read at once
    /// (2026-12-17: it showed "Lies einen Abschnitt mit einer Überschrift", which it cannot do).
    #[test]
    fn the_view_reads_the_start_of_a_long_note() {
        each_shell(|| {
            let dir = temp("readstart");
            fs::write(dir.join("kurz.md"), "# Kurz\ntext\n").unwrap();
            let line = "Eine Zeile mit Umlauten: äöü.\n";
            let long = line.repeat(MAX_FOLDER_READ / line.len() + 10);
            fs::write(dir.join("lang.md"), &long).unwrap();
            let (code, out) = sh(&dir, &read_start_script("kurz.md"));
            assert_eq!(code, 0);
            assert_eq!(
                parse_start(&out, false),
                ("# Kurz\ntext\n".to_string(), false)
            );
            let (code, out) = sh(&dir, &read_start_script("lang.md"));
            assert_eq!(code, 0);
            let (text, cut) = parse_start(&out, false);
            assert!(cut);
            assert!(text.len() <= MAX_FOLDER_READ && text.len() > MAX_FOLDER_READ - line.len());
            assert!(long.starts_with(&text) && text.ends_with('\n'));
            // One long line (embedded data) still shows its start, not an empty note.
            fs::write(dir.join("zeile.md"), "x".repeat(MAX_FOLDER_READ + 100)).unwrap();
            let (_, out) = sh(&dir, &read_start_script("zeile.md"));
            let (text, cut) = parse_start(&out, false);
            assert!(cut);
            assert_eq!(text.len(), MAX_FOLDER_READ);
            assert_eq!(sh(&dir, &read_start_script("fehlt.md")).0, EXIT_NOT_FOUND);
            fs::remove_dir_all(&dir).unwrap();
        });
    }

    #[test]
    fn folder_read_returns_the_note_and_refuses_escapes() {
        each_shell(folder_read_returns_the_note_and_refuses_escapes_body);
    }

    fn folder_read_returns_the_note_and_refuses_escapes_body() {
        let dir = temp("read");
        let outside = temp("read-outside");
        fs::write(outside.join("geheim.md"), "geheim\n").unwrap();
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::write(dir.join("a/n.md"), "# Hallo\ntext\n").unwrap();
        symlink(&outside, dir.join("link")).unwrap();
        symlink(outside.join("geheim.md"), dir.join("a/datei.md")).unwrap();
        assert_eq!(
            sh(&dir, &read_script("a/n.md", None)),
            (0, "# Hallo\ntext\n".into())
        );
        assert_eq!(sh(&dir, &read_script("a/fehlt.md", None)).0, EXIT_NOT_FOUND);
        assert_eq!(
            sh(&dir, &read_script("nope/fehlt.md", None)).0,
            EXIT_NOT_FOUND
        );
        assert_eq!(
            sh(&dir, &read_script("link/geheim.md", None)).0,
            EXIT_ESCAPES,
            "folder link"
        );
        assert_eq!(
            sh(&dir, &read_script("a/datei.md", None)).0,
            EXIT_ESCAPES,
            "file link"
        );
        // Nothing of the outside file was printed.
        assert!(
            !sh(&dir, &read_script("link/geheim.md", None))
                .1
                .contains("geheim")
        );
        // Odd names stay literal.
        fs::write(dir.join("-x $y.md"), "dash\n").unwrap();
        assert_eq!(
            sh(&dir, &read_script("-x $y.md", None)),
            (0, "dash\n".into())
        );
    }

    #[test]
    fn folder_write_creates_appends_and_replaces_with_a_backup() {
        each_shell(folder_write_creates_appends_and_replaces_with_a_backup_body);
    }

    fn folder_write_creates_appends_and_replaces_with_a_backup_body() {
        let dir = temp("write");
        let text = "Zeile 1\nEr sagte: 'hi' $HOME `x`\n";
        // create, also in new folders
        let (code, _) = sh(&dir, &write_script("neu/tief/n.md", Mode::Create, text));
        assert_eq!(code, 0);
        assert_eq!(fs::read_to_string(dir.join("neu/tief/n.md")).unwrap(), text);
        // create on an existing note
        let (code, _) = sh(&dir, &write_script("neu/tief/n.md", Mode::Create, "x\n"));
        assert_eq!(code, EXIT_EXISTS);
        assert_eq!(fs::read_to_string(dir.join("neu/tief/n.md")).unwrap(), text);
        // append: joins a missing final newline and needs the note
        fs::write(dir.join("a.md"), "ohne Ende").unwrap();
        assert_eq!(sh(&dir, &write_script("a.md", Mode::Append, "mehr\n")).0, 0);
        assert_eq!(
            fs::read_to_string(dir.join("a.md")).unwrap(),
            "ohne Ende\nmehr\n"
        );
        assert_eq!(sh(&dir, &write_script("a.md", Mode::Append, "noch\n")).0, 0);
        assert_eq!(
            fs::read_to_string(dir.join("a.md")).unwrap(),
            "ohne Ende\nmehr\nnoch\n"
        );
        assert_eq!(
            sh(&dir, &write_script("fehlt.md", Mode::Append, "x\n")).0,
            EXIT_NOT_FOUND
        );
        assert!(!dir.join("fehlt.md").exists());
        // replace: backup first
        fs::create_dir_all(dir.join("Projekte")).unwrap();
        fs::write(dir.join("Projekte/Alt.md"), "alt\n").unwrap();
        let (code, out) = sh(
            &dir,
            &write_script("Projekte/Alt.md", Mode::Replace, "neu\n"),
        );
        assert_eq!(code, 0);
        assert_eq!(
            fs::read_to_string(dir.join("Projekte/Alt.md")).unwrap(),
            "neu\n"
        );
        let backup = parse_backup(&out).expect("backup path");
        assert!(
            backup.starts_with("06 Archiv/Orbit-Sicherungen/Projekte__Alt-")
                && backup.ends_with(".md"),
            "{backup}"
        );
        assert_eq!(fs::read_to_string(dir.join(&backup)).unwrap(), "alt\n");
        assert_eq!(
            sh(&dir, &write_script("fehlt.md", Mode::Replace, "x\n")).0,
            EXIT_NOT_FOUND
        );
        assert!(!dir.join("06 Archiv/Orbit-Sicherungen/fehlt.md").exists());
    }

    #[test]
    fn folder_write_refuses_links_out_of_the_folder() {
        each_shell(folder_write_refuses_links_out_of_the_folder_body);
    }

    fn folder_write_refuses_links_out_of_the_folder_body() {
        let dir = temp("write-escape");
        let outside = temp("write-outside");
        fs::write(outside.join("ziel.md"), "orig\n").unwrap();
        symlink(&outside, dir.join("link")).unwrap();
        symlink(outside.join("ziel.md"), dir.join("datei.md")).unwrap();
        symlink(&outside, dir.join("06 Archiv")).unwrap();
        fs::write(dir.join("echt.md"), "echt\n").unwrap();
        for (path, mode) in [
            ("link/neu.md", Mode::Create),
            ("link/tief/neu.md", Mode::Create),
            ("link/ziel.md", Mode::Append),
            ("datei.md", Mode::Append),
            ("datei.md", Mode::Replace),
            ("datei.md", Mode::Create),
        ] {
            let (code, _) = sh(&dir, &write_script(path, mode, "böse\n"));
            assert_eq!(code, EXIT_ESCAPES, "{path} {mode:?}");
        }
        // The backup folder is a link out: replace refuses and the note stays as it was.
        let (code, _) = sh(&dir, &write_script("echt.md", Mode::Replace, "neu\n"));
        assert_eq!(code, EXIT_ESCAPES);
        assert_eq!(fs::read_to_string(dir.join("echt.md")).unwrap(), "echt\n");
        assert_eq!(
            fs::read_to_string(outside.join("ziel.md")).unwrap(),
            "orig\n"
        );
        assert_eq!(
            fs::read_dir(&outside).unwrap().count(),
            1,
            "nothing created outside"
        );
        // A file in the place of a folder cannot be a parent.
        assert_eq!(
            sh(&dir, &write_script("echt.md/x.md", Mode::Create, "x\n")).0,
            EXIT_MKDIR
        );
    }

    #[test]
    fn output_parsing_and_text_helpers() {
        assert_eq!(
            parse_backup("noise\nBACKUP:06 Archiv/x.md\n").unwrap(),
            "06 Archiv/x.md"
        );
        assert!(parse_backup("").is_none());
        let hit = split_line_hit("a:b/c d.md:7:zeit 12:30: ok").unwrap();
        assert_eq!((hit.path.as_str(), hit.line), ("a:b/c d.md", Some(7)));
        assert_eq!(hit.text, "zeit 12:30: ok");
        assert!(split_line_hit("ohne zahl").is_none());
        assert_eq!(with_newline("a"), "a\n");
        assert_eq!(with_newline("a\n"), "a\n");
        assert_eq!(Mode::parse("replace"), Some(Mode::Replace));
        assert_eq!(Mode::parse("delete"), None);
    }
    #[test]
    fn folder_list_names_every_note_and_skips_hidden_folders() {
        each_shell(folder_list_body);
    }

    fn folder_list_body() {
        let dir = temp("list");
        fs::create_dir_all(dir.join("Projekte/Alt")).unwrap();
        fs::create_dir_all(dir.join(".obsidian")).unwrap();
        fs::create_dir_all(dir.join(".trash")).unwrap();
        fs::write(dir.join("Projekte/Alt/Plan.MD"), "x\n").unwrap();
        fs::write(dir.join("Zebra Liste.md"), "x\n").unwrap();
        fs::write(dir.join("Ärger.md"), "x\n").unwrap();
        fs::write(dir.join("notiz.txt"), "x\n").unwrap();
        fs::write(dir.join(".obsidian/app.md"), "x\n").unwrap();
        fs::write(dir.join(".trash/alt.md"), "x\n").unwrap();
        let (code, out) = sh(&dir, &list_script());
        assert_eq!(code, 0);
        let (notes, more) = parse_list(&out, false);
        assert_eq!(
            notes,
            vec!["Projekte/Alt/Plan.MD", "Zebra Liste.md", "Ärger.md"]
        );
        assert!(!more);
        // An empty folder lists nothing.
        let empty = temp("list-empty");
        let (code, out) = sh(&empty, &list_script());
        assert_eq!((code, parse_list(&out, false)), (0, (vec![], false)));
    }

    #[test]
    fn a_long_or_cut_list_says_there_are_more() {
        let many: String = (0..=MAX_LIST).map(|n| format!("n{n:04}.md\n")).collect();
        let (notes, more) = parse_list(&many, false);
        assert_eq!((notes.len(), more), (MAX_LIST, true));
        // The bridge cut the output: the half line is dropped.
        let (notes, more) = parse_list("a.md\nb.md\nhal", true);
        assert_eq!(
            (notes, more),
            (vec!["a.md".to_string(), "b.md".into()], true)
        );
        // Lines that are no note path (a newline inside a name) are skipped.
        assert_eq!(parse_list("a.md\nkaputt\n", false).0, vec!["a.md"]);
    }

    #[test]
    fn login_noise_before_the_marker_is_ignored() {
        let dir = temp("noise");
        fs::write(dir.join("n.md"), "# Hallo\ntext\n").unwrap();
        let script = format!(
            "echo 'Last login: x'\necho 'F:evil.md'\n{}",
            read_script("n.md", None)
        );
        assert_eq!(sh(&dir, &script), (0, "# Hallo\ntext\n".into()));
        let script = format!("echo 'F:evil.md'\n{}", search_script("hallo"));
        let (_, out) = sh(&dir, &script);
        let hits = parse_search_output(&out);
        assert_eq!(hits.len(), 1, "{out}");
        assert_eq!(hits[0].path, "n.md");
        assert_eq!(
            after_mark("a\n@@orbit-brain@@\nb\n@@orbit-brain@@\n"),
            Some("b\n@@orbit-brain@@\n")
        );
        assert_eq!(after_mark("a\nb\n"), None);
        assert_eq!(whole_rows("a\nb\nc", true), "a\nb\n");
        assert_eq!(whole_rows("a\nb\nc", false), "a\nb\nc");
        assert_eq!(whole_rows("ab", true), "");
    }

    fn big_note() -> String {
        let mut text = String::from("# Groß\n");
        for index in 0..400 {
            text.push_str(&format!("## Teil {index}\n{}\n", "x".repeat(250)));
        }
        text.push_str("## Ziele\nA\n### Unter\nB\n```\n## Kein Titel\n```\nC\n## Ende #\nZ\n");
        text
    }

    #[test]
    fn big_notes_are_read_by_section_on_the_mac() {
        each_shell(big_note_body);
    }

    fn big_note_body() {
        let dir = temp("big");
        let text = big_note();
        assert!(text.len() > 100 * 1024);
        fs::write(dir.join("gross.md"), &text).unwrap();
        // The whole note does not fit one read.
        assert_eq!(
            sh(&dir, &read_script("gross.md", None)),
            (EXIT_TOO_LARGE, String::new())
        );
        // A section crosses alone and is the one `section` finds.
        for heading in ["Ziele", "## ziele", "Teil 7", "Ende", "Unter"] {
            let (code, out) = sh(&dir, &read_script("gross.md", Some(heading)));
            assert_eq!(code, 0, "{heading}");
            assert_eq!(Some(out), section(&text, heading), "{heading}");
        }
        for heading in ["Gibtsnicht", "Kein Titel", "#", "Teil 7000"] {
            assert_eq!(
                sh(&dir, &read_script("gross.md", Some(heading))).0,
                EXIT_NO_HEADING,
                "{heading}"
            );
        }
        // A small note is read whole, with or without a heading.
        fs::write(dir.join("k.md"), "# A\nx\n## B\ny\n").unwrap();
        assert_eq!(
            sh(&dir, &read_script("k.md", None)),
            (0, "# A\nx\n## B\ny\n".into())
        );
        assert_eq!(
            sh(&dir, &read_script("k.md", Some("B"))),
            (0, "## B\ny\n".into())
        );
        // Escapes stay refused with a heading too.
        let outside = temp("big-outside");
        fs::write(outside.join("g.md"), "# G\n").unwrap();
        symlink(outside.join("g.md"), dir.join("l.md")).unwrap();
        assert_eq!(sh(&dir, &read_script("l.md", Some("G"))).0, EXIT_ESCAPES);
    }

    #[test]
    fn folder_search_caps_name_hits_and_matches_only_the_file_name() {
        each_shell(search_caps_body);
    }

    fn search_caps_body() {
        let dir = temp("caps");
        fs::create_dir_all(dir.join("zebra-ordner")).unwrap();
        fs::create_dir_all(dir.join(".trash")).unwrap();
        for index in 0..30 {
            fs::write(dir.join(format!("zebra-{index}.md")), "nichts\n").unwrap();
        }
        // The folder name matches, the file name does not.
        fs::write(dir.join("zebra-ordner/andere.md"), "nichts\n").unwrap();
        fs::write(dir.join(".trash/zebra-weg.md"), "zebra im müll\n").unwrap();
        let mut lines = String::new();
        for index in 0..60 {
            lines.push_str(&format!("zebra zeile {index}\n"));
        }
        fs::write(dir.join("text.md"), lines).unwrap();
        let (code, out) = sh(&dir, &search_script("ZEBRA"));
        assert_eq!(code, 0);
        // More hits than fit: the view says "the first …" (2026-12-17: it showed the cut count
        // as if it were all).
        assert!(search_was_cut(&out, false));
        let hits = parse_search_output(&out);
        assert_eq!(hits.len(), MAX_HITS);
        let names: Vec<&Hit> = hits.iter().filter(|hit| hit.line.is_none()).collect();
        assert_eq!(names.len(), MAX_NAME_HITS);
        assert!(
            names
                .iter()
                .all(|hit| hit.path.starts_with("zebra-") && hit.path != "zebra-ordner/andere.md")
        );
        assert_eq!(
            hits.iter().filter(|hit| hit.line.is_some()).count(),
            MAX_HITS - MAX_NAME_HITS
        );
        assert!(hits.iter().all(|hit| !hit.path.contains(".trash")));
        // Exactly as many as fit is no cut answer.
        for index in 0..MAX_NAME_HITS {
            fs::write(dir.join(format!("gnu-{index}.md")), "nichts\n").unwrap();
        }
        let (_, out) = sh(&dir, &search_script("gnu"));
        assert_eq!(parse_search_output(&out).len(), MAX_NAME_HITS);
        assert!(!search_was_cut(&out, false), "{out}");
        assert!(search_was_cut(&out, true));
        let (_, out) = sh(&dir, &search_script("ordner"));
        assert!(
            parse_search_output(&out).is_empty(),
            "folder names are not hits"
        );
    }

    #[test]
    fn an_unreadable_folder_is_told_apart() {
        each_shell(unreadable_body);
    }

    fn unreadable_body() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("locked");
        fs::write(dir.join("n.md"), "zebra\n").unwrap();
        let locked = |code: i64| {
            let mut mode = fs::metadata(&dir).unwrap().permissions();
            mode.set_mode(code as u32);
            fs::set_permissions(&dir, mode).unwrap();
        };
        let outer = dir.parent().unwrap().to_path_buf();
        locked(0o000);
        // Running as root nothing is locked; skip then.
        let seen = fs::read_dir(&dir).is_ok();
        let results = (!seen).then(|| {
            // The script runs in a sibling folder and enters the locked one via `cd`.
            let go = |script: String| {
                sh(
                    &outer,
                    &format!(
                        "cd {} 2>/dev/null || exit 96\n{script}",
                        quote(dir.to_str().unwrap())
                    ),
                )
            };
            (
                go(search_script("zebra")).0,
                go(read_script("n.md", None)).0,
                go(write_script("m.md", Mode::Create, "x\n")).0,
            )
        });
        locked(0o755);
        if let Some(codes) = results {
            assert_eq!(codes, (EXIT_UNREADABLE, EXIT_UNREADABLE, EXIT_UNREADABLE));
        }
    }

    #[test]
    fn a_replace_that_cannot_write_names_its_backup_and_leaves_the_note() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("ro");
        fs::create_dir_all(dir.join("ro")).unwrap();
        fs::write(dir.join("ro/n.md"), "alt\n").unwrap();
        let mut mode = fs::metadata(dir.join("ro")).unwrap().permissions();
        mode.set_mode(0o555);
        fs::set_permissions(dir.join("ro"), mode).unwrap();
        let (code, out) = sh(&dir, &write_script("ro/n.md", Mode::Replace, "neu\n"));
        let mut mode = fs::metadata(dir.join("ro")).unwrap().permissions();
        mode.set_mode(0o755);
        fs::set_permissions(dir.join("ro"), mode).unwrap();
        if fs::write(dir.join("ro/probe"), "").is_ok() {
            fs::remove_file(dir.join("ro/probe")).unwrap();
            let _ = (code, out);
            return; // root ignores permissions
        }
        assert_eq!(code, EXIT_WRITE);
        let backup = parse_backup(&out).expect("the backup is named");
        assert_eq!(fs::read_to_string(dir.join(backup)).unwrap(), "alt\n");
        assert_eq!(fs::read_to_string(dir.join("ro/n.md")).unwrap(), "alt\n");
    }

    #[test]
    fn replace_leaves_no_temporary_file_and_keeps_the_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("tmpfile");
        fs::write(dir.join("n.md"), "alt\n").unwrap();
        fs::set_permissions(dir.join("n.md"), fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(sh(&dir, &write_script("n.md", Mode::Replace, "neu\n")).0, 0);
        assert_eq!(fs::read_to_string(dir.join("n.md")).unwrap(), "neu\n");
        assert_eq!(
            fs::metadata(dir.join("n.md")).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".orbit-tmp"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn backup_names_are_short_distinct_and_strip_md_in_any_case() {
        assert!(backup_name("Projekte/Alt.md").starts_with("Projekte__Alt-"));
        assert!(backup_name("A/B.MD").starts_with("A__B-"));
        assert!(backup_name("A/B.Md").starts_with("A__B-"));
        let long_a = format!("{}/x.md", "ä".repeat(200));
        let long_b = format!("{}/y.md", "ä".repeat(200));
        let name = backup_name(&long_a);
        assert!(name.len() <= 100 + 9, "{}", name.len());
        assert_ne!(name, backup_name(&long_b));
        assert_eq!(name, backup_name(&long_a));
    }

    /// The guard for `botctl mac run|push` finds a write into the brain folder, however the path
    /// is spelled, and lets every write elsewhere through (W3: a note changed with `sed -i`).
    #[test]
    fn writes_into_the_brain_folder_are_found() {
        each_shell(|| {
            let root = temp("guard");
            let brain = root.join("Second Brain");
            let outside = root.join("Anderes");
            fs::create_dir_all(brain.join("Notizen")).unwrap();
            fs::create_dir_all(&outside).unwrap();
            symlink(&brain, root.join("link")).unwrap();
            fs::write(brain.join("Notizen/a.md"), "alt").unwrap();
            let folder = brain.to_str().unwrap();
            let check = |command: &str, cwd: &Path| -> i64 {
                let approvals::MacOverwrite::Check(check) =
                    approvals::classify_mac_overwrite(command)
                else {
                    panic!("no write found in {command}");
                };
                let script = folder_guard_script(&check, folder).expect("a check script");
                let home = format!("HOME={}\n", quote(root.to_str().unwrap()));
                sh(cwd, &format!("{home}{script}")).0
            };
            let b = brain.display();
            let o = outside.display();
            let r = root.display();
            // In the folder: an existing note, a new note in a new subfolder, a copy into the
            // folder, `~`, a relative path from inside, a symlink to the folder.
            for (command, cwd) in [
                (
                    format!("sed -i '' 's/alt/neu/' \"{b}/Notizen/a.md\""),
                    &root,
                ),
                (format!("printf x > \"{b}/Neu/Ordner/x.md\""), &root),
                (format!("cp /tmp/x.md \"{b}/Notizen\""), &root),
                (
                    "printf x > \"$HOME/Second Brain/x.md\"".to_string(),
                    &outside,
                ),
                ("printf x > ~/'Second Brain'/x.md".to_string(), &outside),
                ("printf x > Notizen/a.md".to_string(), &brain),
                ("cd 'Second Brain' && printf x > b.md".to_string(), &root),
                (format!("mv /tmp/x.md \"{r}/link/x.md\""), &root),
            ] {
                assert_eq!(check(&command, cwd), 0, "missed: {command}");
            }
            // Elsewhere, also next to the folder with a similar name, and files in the folder
            // that are no notes.
            for (command, cwd) in [
                (format!("cp /tmp/bild.png \"{b}/Notizen\""), &root),
                (format!("printf x > \"{b}/Anhang.pdf\""), &root),
                (format!("printf x > \"{o}/x.md\""), &root),
                (format!("printf x > \"{r}/Second Brain alt.md\""), &root),
                ("printf x > x.md".to_string(), &outside),
                ("sed -i '' 's/a/b/' ~/Anderes/y.md".to_string(), &root),
            ] {
                assert_eq!(check(&command, cwd), GUARD_ELSEWHERE, "refused: {command}");
            }
            // `mac push` checks its target path the same way: a note no, an attachment yes.
            for (name, code) in [("Neu.md", 0), ("Anhang.pdf", GUARD_ELSEWHERE)] {
                let check =
                    approvals::mac_path_exists_script(&format!("{b}/Notizen/{name}")).unwrap();
                let script = folder_guard_script(&check, folder).unwrap();
                assert_eq!(sh(&root, &script).0, code, "push {name}");
            }
            // The folder as `settings.brain` may hold it: `~/…`.
            let approvals::MacOverwrite::Check(tilde) =
                approvals::classify_mac_overwrite(&format!("printf x > \"{b}/x.md\""))
            else {
                panic!()
            };
            let script = folder_guard_script(&tilde, "~/Second Brain").unwrap();
            let home = format!("HOME={}\n", quote(root.to_str().unwrap()));
            assert_eq!(sh(&outside, &format!("{home}{script}")).0, 0);
            // A missing brain folder refuses nothing.
            let approvals::MacOverwrite::Check(check) =
                approvals::classify_mac_overwrite("printf x > /tmp/x.md")
            else {
                panic!()
            };
            let gone = root.join("weg");
            let script = folder_guard_script(&check, gone.to_str().unwrap()).unwrap();
            assert_eq!(sh(&root, &script).0, GUARD_ELSEWHERE);
            // Appending keeps the old text and is no overwrite: no check at all.
            assert_eq!(
                approvals::classify_mac_overwrite(&format!("printf x >> \"{b}/Notizen/a.md\"")),
                approvals::MacOverwrite::Nothing
            );
            assert!(folder_guard_script("echo hi\nchk x && exit 0\n", folder).is_none());
            fs::remove_dir_all(&root).unwrap();
        });
    }

    /// A whole folder copied into the brain, and a path that only a folder or link made by the
    /// same command leads into it (2026-12-17 review: `cp -R`, `rsync`, `..`).
    #[test]
    fn folders_and_paths_made_on_the_way_are_no_way_around_the_guard() {
        each_shell(|| {
            let root = temp("guard-folders");
            let brain = root.join("Brain");
            let export = root.join("Export");
            fs::create_dir_all(brain.join("Alt")).unwrap();
            fs::create_dir_all(&export).unwrap();
            fs::write(export.join("n.md"), "x").unwrap();
            let folder = brain.to_str().unwrap();
            let check = |command: &str| -> i64 {
                let check = match approvals::classify_mac_overwrite(command) {
                    approvals::MacOverwrite::Check(check) => check,
                    approvals::MacOverwrite::Unknown => {
                        approvals::mac_write_check(command).expect("a write check")
                    }
                    approvals::MacOverwrite::Nothing => panic!("no write found in {command}"),
                };
                let script = folder_guard_script(&check, folder).expect("a check script");
                let home = format!("HOME={}\n", quote(root.to_str().unwrap()));
                sh(&root, &format!("{home}{script}")).0
            };
            let b = brain.display();
            let e = export.display();
            for command in [
                format!("cp -R \"{e}\" \"{b}/\""),
                format!("cp -R \"{e}\" \"{b}/Alt\""),
                format!("rsync -a \"{e}/\" \"{b}/\""),
                format!("ditto \"{e}\" \"{b}\""),
            ] {
                assert_eq!(check(&command), 0, "missed: {command}");
            }
            // A folder with a dot in its name, `..` behind an existing link, a target that is a
            // link to a note (2026-12-17 review).
            fs::create_dir_all(root.join("Notes.v2")).unwrap();
            symlink(brain.join("Alt"), root.join("s")).unwrap();
            fs::write(brain.join("n.md"), "alt").unwrap();
            symlink(brain.join("n.md"), root.join("n.txt")).unwrap();
            let r = root.display();
            for command in [
                format!("cp -R \"{r}/Notes.v2\" \"{b}/\""),
                format!("mv \"{r}/Notes.v2\" \"{b}/\""),
                format!("printf x > \"{r}/s/../n.md\""),
                format!("printf neu > \"{r}/n.txt\""),
            ] {
                assert_eq!(check(&command), 0, "missed: {command}");
            }
            // An existing file without an ending is no note.
            fs::write(brain.join("README"), "x").unwrap();
            assert_eq!(
                check(&format!("printf x > \"{b}/README\"")),
                GUARD_ELSEWHERE
            );
            // `..` after a folder that is not there yet: no answer, the server judges the text.
            let made = "mkdir -p ~/x && printf x > ~/x/../Brain/a.md";
            assert_eq!(check(made), 1, "{made}");
            // Copies elsewhere and files that are no notes stay allowed.
            for command in [
                format!("cp -R \"{b}/Alt\" \"{e}/\""),
                format!("cp /tmp/bild.png \"{b}/Alt\""),
                format!("rsync -a \"{b}/\" \"{e}/\""),
            ] {
                assert_eq!(check(&command), GUARD_ELSEWHERE, "refused: {command}");
            }
            fs::remove_dir_all(&root).unwrap();
        });
        assert!(makes_link("\\ln -s ~/Brain ~/b"));
        assert!(makes_link("l''n -s ~/Brain ~/b"));
        assert!(makes_link("link ~/Brain/n.md ~/n.txt"));
        assert!(creates_without_overwrite("cp -n ~/x/*.md ~/Brain/"));
        assert!(creates_without_overwrite("unzip a.zip -d ~/Brain"));
        assert!(creates_without_overwrite(
            "git clone https://example.com/r ~/Brain/r"
        ));
        assert!(!creates_without_overwrite("cat ~/Brain/a.md"));
        assert!(makes_link("ln -s ~/Brain ~/b && printf x > ~/b/n.md"));
        assert!(makes_link("cd ~ && /bin/ln -sf Brain b"));
        assert!(!makes_link("printf lnx > ~/x.md; echo kiln"));
    }

    /// A glob is expanded on the Mac, so only what a command writes counts (2026-12-17: `cp
    /// ~/Brain/*.md ~/Export/` was refused, because the folder showed up in the command at all,
    /// and `cd ~ && sed -i … Brain/*.md` got through because the folder had no `/` in front).
    #[test]
    fn globs_are_judged_by_what_they_write() {
        each_shell(|| {
            let root = temp("globguard");
            let brain = root.join("Second Brain");
            fs::create_dir_all(brain.join("Anhänge")).unwrap();
            fs::create_dir_all(root.join("Downloads/Export")).unwrap();
            fs::create_dir_all(root.join("Projekte/app/notes")).unwrap();
            fs::write(brain.join("a.md"), "alt").unwrap();
            fs::write(root.join("Downloads/x.pdf"), "pdf").unwrap();
            fs::write(root.join("Downloads/y.md"), "md").unwrap();
            fs::write(root.join("Projekte/app/notes/n.txt"), "txt").unwrap();
            let folder = brain.to_str().unwrap();
            let check = |command: &str, cwd: &Path| -> i64 {
                assert_eq!(
                    approvals::classify_mac_overwrite(command),
                    approvals::MacOverwrite::Unknown,
                    "{command}"
                );
                let check = approvals::mac_write_check(command).expect("a glob check");
                let script = folder_guard_script(&check, folder).expect("a check script");
                let home = format!("HOME={}\n", quote(root.to_str().unwrap()));
                sh(cwd, &format!("{home}{script}")).0
            };
            let brain_cwd = brain.as_path();
            // Into the folder: quoted after the `/`, relative after `cd ~` or from `--cwd ~`,
            // a note copied in, and a glob that matches nothing before a real note.
            for (command, cwd) in [
                ("sed -i '' s/a/b/ ~/\"Second Brain\"/*.md", root.as_path()),
                ("sed -i '' s/a/b/ ~/'Second Brain'/*.md", &root),
                ("cd ~ && sed -i '' s/a/b/ 'Second Brain'/*.md", &root),
                ("sed -i '' s/a/b/ Second\\ Brain/*.md", &root),
                ("cp ~/Downloads/*.md ~/'Second Brain'/", &root),
                ("sed -i '' s/a/b/ *.md", brain_cwd),
                (
                    "sed -i '' s/x/y/ ~/Downloads/*.txt; printf x > ~/'Second Brain'/a.md",
                    &root,
                ),
                // An unbalanced `[` is a bad pattern that ends a zsh script (2026-12-17): in a
                // note name, and in an earlier target before a note.
                ("printf x > ~/'Second Brain/Idee [v2.md'", &root),
                (
                    "printf x > ~/Downloads/'a[b.txt'; sed -i '' s/a/b/ ~/'Second Brain'/*.md",
                    &root,
                ),
            ] {
                assert_eq!(check(command, cwd), 0, "missed: {command}");
            }
            // Reads of the folder, a PDF into it, and a folder elsewhere with a similar name.
            for (command, cwd) in [
                (
                    "cp ~/'Second Brain'/*.md ~/Downloads/Export/",
                    root.as_path(),
                ),
                ("cd ~/'Second Brain' && cp *.md ~/Downloads/", &root),
                ("cp *.md ~/Downloads/Export/", brain_cwd),
                ("cp ~/Downloads/*.pdf ~/'Second Brain'/Anhänge/", &root),
                ("sed -i '' s/a/b/ ~/Projekte/app/notes/*.txt", &root),
            ] {
                assert_eq!(check(command, cwd), GUARD_ELSEWHERE, "refused: {command}");
            }
            // Still unreadable (a variable): only the text can tell.
            assert!(approvals::mac_write_check("cp \"$X\" ~/Brain/").is_none());
            fs::remove_dir_all(&root).unwrap();
        });
    }

    /// `setopt cshnullglob` (or `nullglob`) in the user's `~/.zshenv` turned a glob that matches
    /// nothing into a fatal "no match" (exit 1) before a later note in the folder was checked,
    /// and that exit 1 read as "not in the folder" (2026-12-17).
    #[test]
    fn a_null_glob_option_of_the_user_does_not_hide_a_note() {
        if !Path::new("/bin/zsh").exists() {
            return;
        }
        let root = temp("nullglob");
        fs::create_dir_all(root.join("Second Brain")).unwrap();
        fs::create_dir_all(root.join("Downloads")).unwrap();
        fs::write(root.join("Second Brain/a.md"), "alt").unwrap();
        let folder = root.join("Second Brain");
        let command = "sed -i '' s/x/y/ ~/Downloads/*.txt; printf x > ~/'Second Brain'/a.md";
        let check = approvals::mac_write_check(command).expect("a glob check");
        let script = folder_guard_script(&check, folder.to_str().unwrap()).unwrap();
        for option in ["cshnullglob", "nullglob"] {
            let zdot = root.join(format!("zdot-{option}"));
            fs::create_dir_all(&zdot).unwrap();
            fs::write(zdot.join(".zshenv"), format!("setopt {option}\n")).unwrap();
            let out = Command::new("/bin/zsh")
                .arg("-c")
                .arg(&script)
                .current_dir(&root)
                .env("HOME", &root)
                .env("ZDOTDIR", &zdot)
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(0), "{option}: {out:?}");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    /// Copying thousands of notes out of the folder (`cp ~/Brain/*.md ~/Export/`) is checked
    /// within the guard's 10 s on the Mac: no process per note (2026-12-17: three per note took
    /// about 25 s for 3000 notes and refused the copy as "not sure").
    #[test]
    fn a_glob_over_thousands_of_notes_is_checked_quickly() {
        each_shell(|| {
            let root = temp("manynotes");
            let brain = root.join("Second Brain");
            fs::create_dir_all(&brain).unwrap();
            fs::create_dir_all(root.join("Export")).unwrap();
            for n in 0..3000 {
                fs::write(brain.join(format!("Notiz {n}.md")), "").unwrap();
            }
            // Every `dirname` or `basename` the guard starts leaves a line in `log`.
            let shims = root.join("shims");
            fs::create_dir_all(&shims).unwrap();
            let log = root.join("log");
            for tool in ["dirname", "basename"] {
                let shim = shims.join(tool);
                fs::write(
                    &shim,
                    format!(
                        "#!/bin/sh\necho {tool} >> {}\nexec /usr/bin/{tool} \"$@\"\n",
                        quote(log.to_str().unwrap())
                    ),
                )
                .unwrap();
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
            }
            let check = approvals::mac_write_check("cp ~/'Second Brain'/*.md ~/Export/")
                .expect("a glob check");
            let script = folder_guard_script(&check, brain.to_str().unwrap()).unwrap();
            let path = format!("{}:{}", shims.display(), std::env::var("PATH").unwrap());
            let started = std::time::Instant::now();
            let out = Command::new(SHELL.get())
                .arg("-c")
                .arg(&script)
                .current_dir(&root)
                .env("HOME", &root)
                .env("PATH", &path)
                .output()
                .unwrap();
            let took = started.elapsed();
            assert_eq!(
                out.status.code().map(i64::from),
                Some(GUARD_ELSEWHERE),
                "{out:?}"
            );
            let started_tools = fs::read_to_string(&log).unwrap_or_default().lines().count();
            assert_eq!(started_tools, 0, "processes per note");
            assert!(took < std::time::Duration::from_secs(5), "{took:?}");
            fs::remove_dir_all(&root).unwrap();
        });
    }

    /// A note that does not fit on the disk is no note that is there already.
    #[test]
    fn a_new_note_that_cannot_be_written_whole_leaves_nothing_behind() {
        each_shell(|| {
            let dir = temp("voll");
            let script = write_script("neu.md", Mode::Create, &"Zeile\n".repeat(2000));
            // A file may grow to one block only, like on a full disk.
            let (code, _) = sh(&dir, &format!("trap '' XFSZ\nulimit -f 1\n{script}"));
            assert_eq!(code, EXIT_WRITE);
            assert!(!dir.join("neu.md").exists());
            assert_eq!(sh(&dir, &script).0, 0);
            assert_eq!(sh(&dir, &script).0, 45);
            // zsh says nothing of a write that stopped: neither may count as done.
            for mode in [Mode::Append, Mode::Replace] {
                fs::write(dir.join("alt.md"), "alt\n").unwrap();
                let script = write_script("alt.md", mode, &"Zeile\n".repeat(2000));
                let (code, _) = sh(&dir, &format!("trap '' XFSZ\nulimit -f 1\n{script}"));
                assert_eq!(code, EXIT_WRITE);
                if mode == Mode::Replace {
                    assert_eq!(fs::read_to_string(dir.join("alt.md")).unwrap(), "alt\n");
                }
                assert_eq!(sh(&dir, &script).0, 0);
            }
            fs::remove_dir_all(&dir).unwrap();
        });
    }
}
