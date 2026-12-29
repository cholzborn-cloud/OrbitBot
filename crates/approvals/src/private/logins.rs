//! Login details on the user's Mac: SSH keys, saved logins of programs, `.env` files, secret keys.
//! Reading or copying one asks like the keychain. A program that only uses its login (`ssh -i`,
//! `git push`, `docker compose --env-file .env`), a look at names and sizes, and what is public
//! (`*.pub`, `~/.ssh/config`) stay free.
//!
//! This reads the text of a command. It finds the plain ways and the usual detours, not a command
//! that hides what it does.

use super::super::{INFLECTIONS, bash, escape, macrun, own};
use super::Store;

pub(super) mod carried;
pub(super) mod folders;
pub(super) mod keys;
pub(super) mod leaving;
pub(super) mod packed;
mod reaching;
pub(super) mod sends;

/// The four kinds of login details, each with a name of its own on the card. Whether the user asked
/// for them is decided in `request.rs`.
const LOGINS: [Store; 4] = [
    kind(
        "ssh_keys",
        "SSH-Schlüssel",
        &[
            "ssh-schlüssel",
            "ssh schlüssel",
            "ssh-key",
            "ssh key",
            "privaten schlüssel",
            "privater schlüssel",
            "private key",
            "id_rsa",
            "id_ed25519",
            "id_ecdsa",
            "id_dsa",
        ],
    ),
    kind(
        "env_files",
        ".env-Datei",
        &[
            ".env",
            "env-datei",
            "env datei",
            "env file",
            "zugangsdaten",
            "credentials",
        ],
    ),
    kind(
        "secret_keys",
        "geheime Schlüssel",
        &[
            "privaten schlüssel",
            "privater schlüssel",
            "geheimen schlüssel",
            "private key",
            "secret key",
            "gpg-schlüssel",
            "gpg-key",
            "gpg key",
            ".pem",
            ".p12",
            ".pfx",
            ".p8",
            ".key",
        ],
    ),
    kind(
        "app_logins",
        "gespeicherte Anmeldungen",
        &[
            "zugangsdaten",
            "anmeldedaten",
            "login details",
            "credentials",
            "token",
            "api-schlüssel",
            "api-key",
            "api key",
            ".netrc",
            ".npmrc",
            ".pypirc",
            "kubeconfig",
            "auth.json",
            "hosts.yml",
        ],
    ),
];

const fn kind(key: &'static str, label: &'static str, said: &'static [&'static str]) -> Store {
    Store {
        key,
        label,
        apps: &[],
        paths: &[],
        programs: &[],
        said,
    }
}

const SSH: usize = 0;
const ENV: usize = 1;
const KEYS: usize = 2;
const APPS: usize = 3;

/// How sure a name says that its content is secret.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Sure {
    /// `Vortrag.key` is a Keynote file as well: only a program that prints it asks.
    Maybe,
    /// `.env`, `x.pem`: tools of a project take them all day, so only known readers ask.
    Likely,
    /// A key or a saved login: every program asks that is not known to leave it alone.
    Yes,
}

type Found = (usize, Sure);

/// Saved logins, by the end of their path. `~/` in front: only there. `*` at the end: also with more
/// behind it (`credentials.bak`).
const FILES: &[&str] = &[
    ".aws/credentials*",
    ".netrc*",
    "_netrc",
    ".authinfo*",
    ".git-credentials*",
    ".config/git/credentials",
    ".config/gh/hosts.yml",
    ".config/glab-cli/config.yml",
    ".docker/config.json",
    ".config/containers/auth.json",
    "~/.npmrc",
    "~/.yarnrc.yml",
    "pnpm/auth.ini",
    ".pypirc",
    ".gem/credentials",
    ".cargo/credentials*",
    "~/.composer/auth.json",
    "~/.m2/settings.xml",
    "~/.gradle/gradle.properties",
    ".terraform.d/credentials.tfrc.json",
    "~/.terraformrc",
    ".config/rclone/rclone.conf",
    ".pgpass",
    "~/.my.cnf",
    ".vault-token",
    ".kube/config*",
    ".config/gcloud/credentials.db",
    ".config/gcloud/access_tokens.db",
    ".config/gcloud/application_default_credentials.json",
    ".azure/msal_token_cache*",
    ".azure/accesstokens.json",
    ".azure/service_principal_entries*",
    ".config/stripe/config.toml",
    ".config/doctl/config.yaml",
    ".config/hcloud/cli.toml",
    "com.vercel.cli/auth.json",
    // Claude, Codex, Gemini, Cursor, OpenCode
    ".credentials.json",
    "~/.claude.json",
    ".codex/auth.json",
    ".gemini/oauth_creds.json",
    ".gemini/mcp-oauth-tokens*",
    ".config/cursor/auth.json",
    ".cursor/auth.json",
    "cursor/user/globalstorage/state.vscdb",
    "opencode/auth.json",
];

/// OrbitBot's own keys (its folder on this Mac is refused before any card, `own.rs`).
const OWN: [&str; 3] = ["vault.key", "login.key", "orbitbot.env"];

/// Folders in which every file is a login.
const LOGIN_FOLDERS: [&str; 4] = [
    ".aws/sso/cache",
    ".aws/cli/cache",
    ".config/gcloud/legacy_credentials",
    ".gnupg/private-keys-v1.d",
];

/// Folders that are there for logins: read or copied as a whole they ask.
const FOLDERS: [(&str, usize); 10] = [
    (".gnupg", KEYS),
    (".gnupg/private-keys-v1.d", KEYS),
    (".aws", APPS),
    (".aws/sso", APPS),
    ("~/.kube", APPS),
    ("~/.docker", APPS),
    ("~/.azure", APPS),
    ("~/.config/gh", APPS),
    ("~/.config/gcloud", APPS),
    (".config/gcloud/legacy_credentials", APPS),
];

/// Folders with a login among many other things: only a copy of the whole folder asks.
const HOLDERS: [&str; 6] = [
    "~",
    "~/.config",
    "~/.claude",
    "~/.codex",
    "~/.gemini",
    "~/.cursor",
];

/// What in `~/.ssh` is no secret, by how the name begins.
const SSH_PUBLIC: [&str; 6] = [
    "config",
    "known_hosts",
    "authorized_keys",
    "allowed_signers",
    "environment",
    "readme",
];
const SSH_NAMES: [&str; 4] = ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"];

fn is_pattern(part: &str) -> bool {
    part.contains(['*', '?', '['])
}

/// Whether the part of a path is `name` or a pattern for it with at least `fixed` signs of its own.
fn is(part: &str, name: &str, fixed: usize) -> bool {
    let (start, open) = match name.strip_suffix('*') {
        Some(start) => (start, true),
        None => (name, false),
    };
    if !is_pattern(part) {
        return part == start || open && part.starts_with(start);
    }
    part.chars().filter(|ch| !"*?[]".contains(*ch)).count() >= fixed && own::fits(part, start)
}

/// Whether `parts` end with the path `rule`.
fn ends(parts: &[&str], rule: &str) -> bool {
    let rule: Vec<&str> = rule.split('/').collect();
    // One name alone has to say more than `*` does, a hidden one `.e*`.
    let fixed = match rule.as_slice() {
        [name] if name.starts_with('.') => 2,
        [_] => 3,
        _ => 0,
    };
    let whole = rule[0] != "~" || parts.len() == rule.len();
    whole
        && parts.len() >= rule.len()
        && parts[parts.len() - rule.len()..]
            .iter()
            .zip(&rule)
            .all(|(part, name)| is(part, name, fixed))
}

/// What the file at `path` (from `resolve`) holds.
fn file(path: &str) -> Option<Found> {
    if !path.contains(['.', '_', '*', '?', '[']) {
        return None;
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let name = *parts.last()?;
    if name.ends_with(".pub") {
        return None;
    }
    if let Some(at) = parts.iter().position(|part| is(part, ".ssh", 0)) {
        let inside = parts.get(at + 1)?;
        let public = SSH_PUBLIC.iter().any(|start| inside.starts_with(start));
        return (!public).then_some((SSH, Sure::Yes));
    }
    let own_name = SSH_NAMES
        .iter()
        .any(|ssh| name.starts_with(ssh) || is_pattern(name) && is(name, ssh, 3));
    if own_name && !name.ends_with(".md") {
        return Some((SSH, Sure::Yes));
    }
    if OWN.contains(&name) || FILES.iter().any(|rule| ends(&parts, rule)) {
        return Some((APPS, Sure::Yes));
    }
    let folder = &parts[..parts.len() - 1];
    if let Some(at) = LOGIN_FOLDERS
        .iter()
        .position(|rule| (1..=folder.len()).any(|end| ends(&folder[..end], rule)))
    {
        return Some((if at == 3 { KEYS } else { APPS }, Sure::Yes));
    }
    if env_file(name) {
        return Some((ENV, Sure::Likely));
    }
    key_file(name, folder).map(|sure| (KEYS, sure))
}

/// `.env`, `.env.local`, `prod.env`, but no `.env.example`.
fn env_file(name: &str) -> bool {
    let named = name.starts_with(".env") && !name[4..].starts_with(|ch: char| ch.is_alphanumeric())
        || name.ends_with(".env")
        || is_pattern(name) && (is(name, ".env", 2) || name.contains(".env*"));
    named
        && !name.split(['.', '-', '_', '*']).any(|part| {
            [
                "example", "sample", "template", "tpl", "tmpl", "dist", "defaults", "schema", "ts",
                "md", "process", "meta",
            ]
            .contains(&part)
        })
}

/// A file that holds a secret key by its ending. A provisioning profile and a certificate hold none.
fn key_file(name: &str, folder: &[&str]) -> Option<Sure> {
    let (stem, ending) = name.rsplit_once('.')?;
    if folder.contains(&"node_modules") {
        return None;
    }
    let secret = stem.contains("key") || stem.contains("priv");
    match ending {
        "p12" | "pfx" | "p8" | "ppk" | "jks" | "keystore" | "kdbx" => Some(Sure::Likely),
        // The keychains of the Mac are the store "passwords".
        "keychain-db" if !stem.contains("login") && !folder.contains(&"keychains") => {
            Some(Sure::Likely)
        }
        "pem" => {
            let public = ["cert", "chain", "pub"]
                .iter()
                .any(|word| stem.contains(word))
                || stem.split(['-', '_', '.']).any(|word| word == "ca");
            (secret || !public).then_some(Sure::Likely)
        }
        "key" => {
            let of_a_server = secret
                || ["server", "ssl", "tls", "rsa", "client", "localhost"]
                    .iter()
                    .any(|word| stem.contains(word))
                || folder
                    .iter()
                    .any(|part| ["ssl", "tls", "certs", "pki", "private"].contains(part));
            Some(if of_a_server {
                Sure::Likely
            } else {
                Sure::Maybe
            })
        }
        _ => None,
    }
}

/// What the folder at `path` holds; `copied`: every file in it goes along.
fn folder(path: &str, copied: bool) -> Option<Found> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.last().is_some_and(|part| is(part, ".ssh", 0)) {
        return Some((SSH, Sure::Yes));
    }
    FOLDERS
        .iter()
        .find(|(rule, _)| ends(&parts, rule))
        .map(|(_, kind)| (*kind, Sure::Yes))
        .or_else(|| {
            let holds = path == "/" || path == "/users" || HOLDERS.contains(&path);
            (copied && holds).then_some((APPS, Sure::Yes))
        })
}

/// `word` as a path in small letters (the disk of a Mac does not tell them apart), with `~` for the
/// home folder and without `.`, `..` and `//`. Behind a folder nobody knows it starts with `?`.
fn resolve(word: &str, cwd: &str) -> String {
    let word = word.to_lowercase();
    let word = word.strip_prefix("file://").unwrap_or(&word);
    let word = word
        .replace("${home}", "~")
        .replace("$home", "~")
        .replace("${pwd}", ".")
        .replace("$pwd", ".");
    let full = if word.starts_with(['~', '/']) {
        word
    } else {
        format!("{cwd}/{word}")
    };
    let absolute = full.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." if parts == ["~"] => parts = vec!["", "users"],
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    if absolute && parts.starts_with(&["system", "volumes", "data"]) {
        parts.drain(..3);
    }
    let home = absolute && parts.len() >= 2 && parts[0] == "users" && parts[1] != "shared"
        // `~anna/x`; `/~anna` is a folder of that name at the root.
        || !absolute && parts.first().is_some_and(|part| part.len() > 1 && part.starts_with('~'));
    if home {
        let rest = if absolute { 2 } else { 1 };
        return ["~"]
            .iter()
            .chain(&parts[rest..])
            .copied()
            .collect::<Vec<_>>()
            .join("/");
    }
    match absolute {
        true => format!("/{}", parts.join("/")),
        false => parts.join("/"),
    }
}

/// What a program does with the files it is given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// Uses them without showing them, or only looks at names and sizes.
    Leaves,
    /// Shows what is in them.
    Shows,
    /// Copies them, or sends them somewhere.
    Copies,
    /// Runs code of its own.
    Codes,
    Unknown,
}

/// Programs that look at names, sizes and rights, or only name a path.
const LOOKS: &[&str] = &[
    "ls",
    "eza",
    "exa",
    "tree",
    "stat",
    "file",
    "test",
    "[",
    "[[",
    "chmod",
    "chown",
    "chgrp",
    "chflags",
    "xattr",
    "touch",
    "mkdir",
    "rm",
    "rmdir",
    "trash",
    "unlink",
    "du",
    "df",
    "wc",
    "shasum",
    "sha256sum",
    "md5",
    "md5sum",
    "cksum",
    "cmp",
    "mdls",
    "realpath",
    "readlink",
    "basename",
    "dirname",
    "cd",
    "pushd",
    "popd",
    "echo",
    "printf",
    "export",
    "source",
    ".",
    "set",
    "unset",
    "true",
    "false",
    ":",
    "which",
    "type",
    "man",
    "open",
    "for",
    "case",
    "return",
    "alias",
    "sleep",
    "find",
    "fd",
    "mdfind",
    "locate",
    "unzip",
    "gunzip",
];

/// Programs that read their login or key themselves and do not show it.
const USERS: &[&str] = &[
    "ssh",
    "ssh-add",
    "ssh-keygen",
    "ssh-copy-id",
    "ssh-agent",
    "ssh-keyscan",
    "mosh",
    "autossh",
    "sshfs",
    "git",
    "gh",
    "glab",
    "aws",
    "gcloud",
    "gsutil",
    "az",
    "kubectl",
    "helm",
    "k9s",
    "docker",
    "podman",
    "docker-compose",
    "npm",
    "pnpm",
    "yarn",
    "npx",
    "gpg",
    "gpgconf",
    "claude",
    "codex",
    "gemini",
    "cursor",
    "cursor-agent",
    "terraform",
    "tofu",
    "ansible",
    "ansible-playbook",
    "vagrant",
    "security",
    "codesign",
    "xcrun",
    "keytool",
    "botctl",
    "trap",
    // Writes the files it names; what it reads comes in through a pipe or `<`.
    "tee",
];

const SHOWERS: &[&str] = &[
    "cat",
    "gcat",
    "head",
    "tail",
    "less",
    "more",
    "most",
    "bat",
    "nl",
    "tac",
    "rev",
    "cut",
    "paste",
    "sort",
    "uniq",
    "column",
    "fold",
    "fmt",
    "expand",
    "pr",
    "sed",
    "gsed",
    "awk",
    "gawk",
    "mawk",
    "grep",
    "egrep",
    "fgrep",
    "ggrep",
    "zgrep",
    "rg",
    "ag",
    "ack",
    "strings",
    "xxd",
    "hexdump",
    "hd",
    "od",
    "base64",
    "gbase64",
    "base32",
    "uuencode",
    "openssl",
    "jq",
    "yq",
    "diff",
    "sdiff",
    "colordiff",
    "comm",
    "join",
    "look",
    "split",
    "csplit",
    "iconv",
    "plutil",
    "sqlite3",
    "textutil",
    "qlmanage",
    "pbcopy",
    "say",
    "vim",
    "vi",
    "nvim",
    "view",
    "nano",
    "ed",
    "ex",
    "zcat",
    "lp",
    "lpr",
];

const COPIERS: &[&str] = &[
    "cp", "gcp", "mv", "gmv", "ditto", "install", "ln", "rsync", "scp", "sftp", "tar", "bsdtar",
    "gtar", "zip", "7z", "7za", "7zz", "ar", "cpio", "pax", "gzip", "pigz", "bzip2", "xz", "zstd",
    "brotli", "lz4", "hdiutil", "dd", "curl", "wget", "ftp",
];

/// Search and edit programs whose first word is a pattern or a script, not a file.
const PATTERN_FIRST: &[&str] = &[
    "sed", "gsed", "awk", "gawk", "mawk", "grep", "egrep", "fgrep", "ggrep", "zgrep", "rg", "ag",
    "ack", "jq", "yq",
];
const SEARCHES: &[&str] = &[
    "grep", "egrep", "fgrep", "ggrep", "zgrep", "rg", "ag", "ack",
];

fn name_of(word: &str) -> String {
    word.rsplit('/').next().unwrap_or(word).to_lowercase()
}

fn is_interpreter(name: &str) -> bool {
    name.starts_with("python")
        || [
            "node",
            "nodejs",
            "deno",
            "bun",
            "ruby",
            "perl",
            "php",
            "lua",
            "swift",
            "tclsh",
            "osascript",
        ]
        .contains(&name)
}

/// The letters of the short flags of a call (`-rn -q` gives `rnq`).
fn letters(rest: &[String]) -> String {
    rest.iter()
        .filter_map(|word| word.strip_prefix('-'))
        .filter(|group| !group.starts_with('-') && group.chars().all(char::is_alphabetic))
        .collect()
}

fn has(rest: &[String], names: &[&str]) -> bool {
    rest.iter().any(|word| names.contains(&word.as_str()))
}

/// What this call does with its files.
fn use_of(name: &str, rest: &[String]) -> Use {
    let flags = letters(rest);
    let first = rest.first().map(String::as_str).unwrap_or_default();
    match name {
        // Only the exit code, a number or the names of the files.
        name if SEARCHES.contains(&name)
            && (flags.contains(['q', 'c', 'l'])
                // For `rg` and `ag` it follows links.
                || flags.contains('L') && !["rg", "ag"].contains(&name)
                || has(
                    rest,
                    &["--quiet", "--count", "--files-with-matches", "--files"],
                )) =>
        {
            Use::Leaves
        }
        "diff" if flags.contains('q') || has(rest, &["--brief"]) => Use::Leaves,
        "sed" | "gsed"
            if rest
                .iter()
                .any(|word| word.starts_with("-i") || word.starts_with("--in-place")) =>
        {
            Use::Leaves
        }
        "openssl" => {
            let public = has(rest, &["-pubout"])
                || has(rest, &["-noout"]) && !has(rest, &["-text"])
                || first == "pkcs12" && has(rest, &["-export"]);
            let shows = [
                "enc",
                "base64",
                "rsa",
                "pkey",
                "ec",
                "dsa",
                "pkcs8",
                "pkcs12",
                "asn1parse",
            ];
            if shows.contains(&first) && !public {
                Use::Shows
            } else {
                Use::Leaves
            }
        }
        "tar" | "bsdtar" | "gtar" => {
            let old = if first.starts_with('-') { "" } else { first };
            let unpacks = |flags: &str| flags.contains(['x', 't']) && !flags.contains('c');
            if unpacks(&flags) || unpacks(old) || has(rest, &["--extract", "--get", "--list"]) {
                Use::Leaves
            } else {
                Use::Copies
            }
        }
        "gzip" | "pigz" | "bzip2" | "xz" | "zstd" if flags.contains('d') => Use::Leaves,
        "docker" | "podman" | "kubectl" if first == "cp" => Use::Copies,
        // Into a cloud store or to somebody else.
        "aws" | "gsutil" | "gcloud" | "az" | "rclone" | "s3cmd" | "gh" | "croc" | "wormhole"
            if puts_away(rest) =>
        {
            Use::Copies
        }
        "perl" | "ruby" if flags.contains(['n', 'p']) && !flags.contains('i') => Use::Shows,
        name if is_interpreter(name) => Use::Codes,
        name if LOOKS.contains(&name) || USERS.contains(&name) => Use::Leaves,
        name if SHOWERS.contains(&name) => Use::Shows,
        name if COPIERS.contains(&name) => Use::Copies,
        _ => Use::Unknown,
    }
}

/// Whether a cloud tool is told to copy files: `aws s3 cp`, `rclone copy`, `gh gist create`.
fn puts_away(rest: &[String]) -> bool {
    let copies = [
        "cp", "mv", "sync", "rsync", "copy", "copyto", "move", "moveto", "put", "send", "upload",
        "gist",
    ];
    rest.iter()
        .filter(|word| !word.starts_with('-'))
        .take(3)
        .any(|word| copies.contains(&word.as_str()))
}

/// `grep -oE '^[A-Z_][A-Z0-9_]*='` shows the names of an `.env` file and never a value. `cut -d= -f1`
/// and `sed 's/=.*//'` do not count: they print a line without a `=` whole, and the lines of a
/// private key in the file are such lines.
fn names_only(name: &str, rest: &[String]) -> bool {
    let (flags, words): (Vec<&str>, Vec<&str>) = rest
        .iter()
        .map(String::as_str)
        .partition(|word| word.starts_with('-') && word.len() > 1);
    let short = |flag: &&str| flag[1..].chars().all(|ch| "oEhn".contains(ch));
    let Some(pattern) = words.first() else {
        return false;
    };
    let class = |text: &str| {
        text.strip_prefix('[').is_some_and(|inside| {
            !inside.is_empty()
                && inside
                    .replace("A-Z", "")
                    .replace("0-9", "")
                    .replace('_', "")
                    .is_empty()
        })
    };
    ["grep", "ggrep", "egrep"].contains(&name)
        && flags.iter().all(short)
        && flags.iter().any(|flag| flag.contains('o'))
        && pattern
            .strip_prefix('^')
            .and_then(|pattern| pattern.strip_suffix('='))
            .is_some_and(|pattern| {
                // Classes of capitals, digits and `_`, each with or without a repeat.
                pattern.contains('[')
                    && pattern
                        .split_inclusive(']')
                        .map(|part| part.trim_start_matches(['*', '+']))
                        .filter(|part| !part.is_empty())
                        .all(|part| part.strip_suffix(']').is_some_and(class))
            })
}

/// Whether a program with this use tells what is in a file named this surely.
fn tells(used: Use, sure: Sure) -> bool {
    match used {
        Use::Leaves => false,
        Use::Shows => true,
        Use::Copies => sure >= Sure::Likely,
        Use::Codes | Use::Unknown => sure == Sure::Yes,
    }
}

/// A program that prints a saved login itself.
fn prints_login(name: &str, rest: &[String]) -> Option<usize> {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let prints = match (name, words.as_slice()) {
        ("gh", ["auth", "token", ..]) => true,
        ("gh", ["auth", "status", ..]) => has(rest, &["-t", "--show-token"]),
        ("git", ["credential", "fill", ..]) => true,
        ("aws", ["configure", "export-credentials", ..]) => true,
        ("aws", ["configure", "get", what, ..]) => {
            what.contains("secret") || what.contains("session_token")
        }
        ("kubectl", ["config", "view", ..]) => has(rest, &["--raw", "--raw=true"]),
        ("gcloud", ["auth", "print-refresh-token", ..]) => true,
        ("npm", ["config", "get", what, ..]) => what.contains("_auth"),
        (name, ["get", ..]) => {
            name.starts_with("git-credential-") || name.starts_with("docker-credential-")
        }
        ("gpg" | "gpg2", _) => {
            let secret = words.iter().any(|word| word.starts_with("--export-secret"));
            return secret.then_some(KEYS);
        }
        _ => false,
    };
    prints.then_some(APPS)
}

/// A single `<` outside of quotes stands as a word of its own (`cat<x` reads `x`).
fn split_inputs(segment: &str) -> String {
    let chars: Vec<char> = segment.chars().collect();
    let mut out = String::with_capacity(segment.len());
    let mut quote = None;
    let mut at = 0;
    while let Some(&ch) = chars.get(at) {
        at += 1;
        match (quote, ch) {
            (None | Some('"'), '\\') => {
                out.push(ch);
                out.extend(chars.get(at));
                at += 1;
                continue;
            }
            (None, '"' | '\'') => quote = Some(ch),
            (Some(open), ch) if ch == open => quote = None,
            (None, '<') => {
                let more = chars[at..].iter().take_while(|ch| **ch == '<').count();
                out.push(' ');
                out.extend(std::iter::repeat_n('<', more + 1));
                out.push(' ');
                at += more;
                continue;
            }
            _ => {}
        }
        out.push(ch);
    }
    out
}

/// The words of a part of the command without its outputs, and the files behind `<`.
fn words_and_inputs(segment: &str) -> (Vec<String>, Vec<String>) {
    let (all, _) = macrun::words_and_redirects(&split_inputs(segment));
    let (mut words, mut inputs) = (Vec::new(), Vec::new());
    let mut all = all.into_iter();
    while let Some(word) = all.next() {
        match word.as_str() {
            "<" => inputs.extend(all.next()),
            "<<" | "<<<" => {
                all.next();
            }
            _ => words.push(word),
        }
    }
    (words, inputs)
}

struct Scan {
    found: [bool; 4],
    cwd: String,
    /// What an earlier `find`, `ls`, `echo` or `for` named: `xargs cat` and `cat "$f"` read it.
    listed: Vec<Found>,
    /// An `.env` file was loaded into the shell.
    loaded: bool,
}

impl Scan {
    fn new(cwd: &str) -> Self {
        Scan {
            found: [false; 4],
            cwd: cwd.to_string(),
            listed: Vec::new(),
            loaded: false,
        }
    }

    fn add(&mut self, used: Use, found: impl IntoIterator<Item = Found>) {
        for (kind, sure) in found {
            self.found[kind] |= tells(used, sure);
        }
    }

    /// The files a word can stand for, braces spelled out.
    fn paths(&self, word: &str) -> Vec<String> {
        // A sentence that names a path is no path.
        let text =
            word.contains('\n') || word.contains(' ') && !word.starts_with(['~', '/', '$', '.']);
        if text || word.is_empty() || !bash::spend(1) {
            return vec![];
        }
        if !word.contains('{') || word.contains("${") {
            return vec![resolve(word, &self.cwd)];
        }
        let spellings = own::spellings(word);
        if !bash::spend(spellings.len()) {
            return vec![];
        }
        spellings
            .into_iter()
            .map(|chars| resolve(&chars.into_iter().collect::<String>(), &self.cwd))
            .collect()
    }

    fn named(&self, word: &str, folders: bool, copied: bool) -> Option<Found> {
        self.paths(word)
            .iter()
            .find_map(|path| file(path).or_else(|| folders.then(|| folder(path, copied)).flatten()))
    }

    fn command(&mut self, command: &str, depth: usize) {
        if depth > 4 {
            return; // `classify_mac_run` gives such a command a card that always comes
        }
        let command = &self.without_loading(command, depth);
        let mut before = String::new();
        let mut shell = false;
        let mut code = false;
        let mut filled_in = Vec::new();
        for segment in bash::segments(command) {
            if bash::over() {
                return;
            }
            let (words, inputs) = words_and_inputs(bash::strip_keywords(&segment));
            let wrapped = macrun::strip_wrappers(&words);
            for script in [&wrapped.script, &macrun::embedded_script(wrapped.words)]
                .into_iter()
                .flatten()
            {
                self.command(script, depth + 1);
            }
            let name = wrapped.words.first().map(|head| name_of(head));
            let name = name.as_deref().unwrap_or_default();
            let rest = wrapped.words.get(1..).unwrap_or_default();
            shell |= bash::SHELLS.contains(&name);
            code |= is_interpreter(name);
            // `echo 'cat x' | sh`
            if bash::SHELLS.contains(&name) && rest.iter().all(|word| word.starts_with('-')) {
                let (said, _) = words_and_inputs(&before);
                if let [echo, text @ ..] = said.as_slice()
                    && ["echo", "printf"].contains(&echo.as_str())
                {
                    self.command(&text.join(" "), depth + 1);
                }
            }
            let used = use_of(name, rest);
            let listed = self.listed.len();
            if !(LOOKS.contains(&name) || ["ssh-add", "ssh-keygen"].contains(&name)) {
                for input in &inputs {
                    let found = self.named(input, false, false);
                    self.add(Use::Shows, found);
                }
            }
            if let Some(kind) = prints_login(name, rest) {
                self.found[kind] = true;
            }
            // `. ./.env; env`
            let prints_all = words == ["env"]
                || name == "printenv"
                || words == ["set"]
                || ["declare", "export", "typeset"].contains(&name) && rest == ["-p"];
            if prints_all && self.loaded {
                self.found[ENV] = true;
            }
            match name {
                "" => {}
                "cd" | "pushd" => {
                    let to = rest.iter().find(|word| !word.starts_with('-'));
                    self.cwd = match to {
                        Some(to) if to.contains('$') && !to.to_lowercase().contains("$home") => {
                            "?".into()
                        }
                        Some(to) => resolve(to, &self.cwd),
                        None if rest.is_empty() => "~".into(),
                        None => "?".into(),
                    };
                }
                "find" => self.find(rest),
                "ls" | "echo" | "printf" | "for" | "fd" | "mdfind" => {
                    let names: Vec<Found> = rest
                        .iter()
                        .filter_map(|word| self.named(word, true, false))
                        .collect();
                    self.listed.extend(names);
                }
                "source" | "." => {
                    self.loaded |= rest
                        .iter()
                        .any(|word| self.named(word, false, false).is_some());
                }
                _ => {
                    let filled = wrapped.xargs
                        || rest
                            .iter()
                            .any(|word| word.contains('$') && !word.contains("$HOME"));
                    if filled {
                        let listed = self.listed.clone();
                        self.add(takes(wrapped.words), listed);
                        filled_in.push(takes(wrapped.words));
                    }
                    self.program(name, rest, used);
                    if used == Use::Codes || name.ends_with("awk") {
                        self.code(&rest.join("\n"));
                    }
                }
            }
            // `cat $(ls x)`
            let inside = !before.is_empty()
                && self.listed.len() > listed
                && ["$(", "`"]
                    .iter()
                    .any(|open| command.contains(&format!("{before}{open}")));
            if inside {
                let (words, _) = words_and_inputs(bash::strip_keywords(&before));
                let names = self.listed[listed..].to_vec();
                self.add(takes(macrun::strip_wrappers(&words).words), names);
            }
            // A path as the command: what is left of `cat $(echo ~)/.ssh/x`.
            if let Some(head) = wrapped.words.first().filter(|head| head.contains('/')) {
                let found = self.named(head, false, false);
                self.add(Use::Unknown, found);
            }
            before = segment;
        }
        // `while read f; do cat "$f"; done < <(find x)`: the list comes last.
        if command.contains("<(") {
            for used in filled_in {
                let listed = self.listed.clone();
                self.add(used, listed);
            }
        }
        for body in bash::heredoc_bodies_of(command) {
            if shell {
                self.command(&body, depth + 1);
            } else if code {
                self.code(&body);
            }
        }
    }

    /// `export $(grep -v '^#' .env | xargs)` and `env $(cat .env) npm start` load a file like
    /// `source` does: nobody sees it. What the parentheses hold is taken out when it is only that.
    fn without_loading(&mut self, command: &str, depth: usize) -> String {
        let mut out = command.to_string();
        for start in ["export $(", "env $("] {
            let mut from = 0;
            while let Some(at) = out[from..].find(start).map(|at| from + at + start.len()) {
                from = at;
                let Some(end) = out[at..].find(')').map(|end| at + end) else {
                    break;
                };
                let mut inner = Scan::new(&self.cwd);
                inner.command(&out[at..end], depth + 1);
                if inner.found == [false, true, false, false] {
                    // With its `$(` and `)`.
                    out.replace_range(at - 2..=end, "");
                    from = at - 2;
                    self.loaded = true;
                }
            }
        }
        out
    }

    /// `find ROOTS -name X -exec PROGRAM {} \;`
    fn find(&mut self, rest: &[String]) {
        let start = rest
            .iter()
            .position(|word| word.starts_with(['-', '(', '!']))
            .unwrap_or(rest.len());
        let (roots, tests) = rest.split_at(start);
        let names: Vec<&String> = tests
            .iter()
            .enumerate()
            .filter(|(at, word)| {
                let not = at.checked_sub(1).and_then(|before| tests.get(before));
                ["-name", "-iname", "-path", "-ipath", "-wholename"].contains(&word.as_str())
                    && !not.is_some_and(|word| ["!", "-not"].contains(&word.as_str()))
            })
            .filter_map(|(at, _)| tests.get(at + 1))
            .collect();
        let mut found = Vec::new();
        for root in roots {
            if names.is_empty() {
                found.extend(self.named(root, true, false));
            }
            for name in &names {
                let name = match name.strip_prefix("*/") {
                    Some(tail) => tail,
                    // `*.env*` finds the hidden file, too.
                    None => name
                        .strip_prefix('*')
                        .filter(|n| n.starts_with(".env"))
                        .unwrap_or(name),
                };
                found.extend(self.named(&format!("{root}/{name}"), false, false));
            }
        }
        for (at, word) in tests.iter().enumerate() {
            if ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.as_str()) {
                let program: Vec<String> = tests[at + 1..]
                    .iter()
                    .take_while(|word| !matches!(word.as_str(), ";" | "+" | "\\;"))
                    .cloned()
                    .collect();
                self.add(takes(macrun::strip_wrappers(&program).words), found.clone());
            }
        }
        self.listed.extend(found);
    }

    /// The files among the words of one program call.
    fn program(&mut self, name: &str, rest: &[String], used: Use) {
        if used == Use::Leaves {
            return;
        }
        if ["curl", "wget"].contains(&name) {
            return self.fetcher(rest);
        }
        let mut words: Vec<&str> = Vec::new();
        // The values of options that name no file to read.
        let remote = ["rsync", "scp", "sftp"].contains(&name);
        let valued: &[&str] = if remote {
            &[
                "-i",
                "-e",
                "-F",
                "-o",
                "-P",
                "-J",
                "-S",
                "-l",
                "-c",
                "-f",
                "--rsh",
                "--filter",
                "--include",
                "--exclude-from",
                "--include-from",
                "--password-file",
            ]
        } else if ["rg", "ag"].contains(&name) {
            &["-g", "--glob", "-t", "--type"]
        } else {
            &[]
        };
        let mut skip = false;
        let mut excluding = false;
        let mut pattern = PATTERN_FIRST.contains(&name)
            && !rest.iter().any(|word| {
                ["--regexp=", "--expression=", "--file="]
                    .iter()
                    .any(|option| word.starts_with(option))
            });
        let mut in_folder = None;
        let mut after_option = false;
        for word in rest.iter().map(String::as_str) {
            if std::mem::take(&mut skip) {
                continue;
            }
            if word.starts_with('-') && word.len() > 1 {
                excluding = name == "zip" && ["-x", "--exclude"].contains(&word);
                skip = ["--exclude", "--exclude-dir"].contains(&word) && name != "zip"
                    || valued.contains(&word);
                after_option = !word.contains('=');
                if ["-C", "--directory"].contains(&word) && name.ends_with("tar") {
                    in_folder = Some(String::new());
                }
                // `--file=~/x`, `-f~/x`
                let attached = word
                    .split_once('=')
                    .map(|(_, value)| value)
                    .or_else(|| word.find(['~', '/', '$']).map(|at| &word[at..]))
                    .filter(|_| !word.starts_with("--exclude") && used != Use::Unknown && !remote);
                words.extend(attached);
                continue;
            }
            if in_folder.as_deref() == Some("") {
                in_folder = Some(resolve(word, &self.cwd));
                continue;
            }
            // The number behind `-A 3` is no pattern.
            let number = after_option && word.parse::<u32>().is_ok();
            if excluding || pattern && !number {
                pattern = false;
                continue;
            }
            // An unknown program with an option in front of the key uses it (`--private-key x`).
            if std::mem::take(&mut after_option) && [Use::Unknown, Use::Codes].contains(&used) {
                continue;
            }
            words.push(match name {
                "dd" => match word.strip_prefix("if=") {
                    Some(file) => file,
                    None => continue,
                },
                _ => word,
            });
        }
        let copies = [
            "cp", "gcp", "mv", "gmv", "ditto", "install", "ln", "rsync", "scp", "docker", "podman",
            "kubectl",
        ]
        .contains(&name);
        let target = if copies && words.len() > 1 {
            words.pop()
        } else {
            None
        };
        let target = target.filter(|target| !is_remote(target));
        if remote {
            words.retain(|word| !is_remote(word));
        }
        let folders = used == Use::Copies
            || ["rg", "ag", "ack"].contains(&name)
            || SEARCHES.contains(&name) && letters(rest).contains(['r', 'R'])
            || has(rest, &["--recursive"]);
        let cwd = in_folder.map(|folder| std::mem::replace(&mut self.cwd, folder));
        for word in words {
            let found = self.named(word, folders, used == Use::Copies && name != "ln");
            if let (Some(found), Some(target)) = (found, target)
                && self.stays_safe(word, found, target)
            {
                continue;
            }
            if found.is_some_and(|(kind, _)| kind == ENV) && names_only(name, rest) {
                continue;
            }
            self.add(used, found);
        }
        if let Some(cwd) = cwd {
            self.cwd = cwd;
        }
    }

    /// Whether a copy lands where it asks again before anybody reads it: in a folder of keys, as
    /// another `.env` file, or beside the original under a name that says so.
    fn stays_safe(&self, source: &str, found: Found, target: &str) -> bool {
        let (from, to) = (resolve(source, &self.cwd), resolve(target, &self.cwd));
        let parent = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_string());
        let secret = file(&to);
        folder(&to, false).is_some()
            || to.contains("/.ssh/") && secret.is_some()
            || found.0 == ENV && (target == "." || secret.is_some_and(|(kind, _)| kind == ENV))
            || parent(&from) == parent(&to) && secret.is_some_and(|(_, sure)| sure == Sure::Yes)
    }

    /// `curl -T x`, `-d @x`, `-F f=@x`, `wget --post-file=x`, `curl file:///x`: a certificate, a key
    /// or a `.netrc` the program signs in with is no upload.
    fn fetcher(&mut self, rest: &[String]) {
        let mut upload = false;
        for word in rest {
            let file = if std::mem::take(&mut upload) || word.starts_with("file://") {
                Some(word.as_str())
            } else if let Some(value) = [
                "--upload-file=",
                "--post-file=",
                "--body-file=",
                "--config=",
            ]
            .iter()
            .find_map(|option| word.strip_prefix(option))
            {
                Some(value)
            } else if (word.starts_with("-T") || word.starts_with("-K")) && word.len() > 2 {
                Some(&word[2..])
            } else if word.contains("://") {
                None
            } else {
                // `-F f=@x` and `-F f=<x`
                word.split_once('@')
                    .or_else(|| word.split_once("=<"))
                    .map(|(_, file)| file.split(';').next().unwrap_or(file))
            };
            upload = [
                "-T",
                "--upload-file",
                "--post-file",
                "--body-file",
                // What a config file says goes to the server.
                "-K",
                "--config",
            ]
            .contains(&word.as_str());
            if let Some(file) = file {
                let found = self.named(file, false, false);
                self.add(Use::Copies, found);
            }
        }
    }

    /// Code in another language that names a login and has a word for reading in it. A login that is
    /// only checked for (`os.path.exists`) or loaded by `dotenv` stays free.
    fn code(&mut self, code: &str) {
        let lower = written_only(&code.to_lowercase().replace("readme", ""));
        let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        let words = || lower.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'));
        let opens = has(&["read", "getline"]) || words().any(|word| word == "open");
        let takes = opens
            || has(&[
                "copy",
                "duplicate",
                "slurp",
                "get_contents",
                "load",
                "tarfile",
                "zipfile",
                "make_archive",
                "base64",
                "upload",
            ])
            || words().any(|word| {
                [
                    "cat", "cp", "tar", "zip", "head", "tail", "grep", "strings", "less", "xxd",
                    "rsync", "scp",
                ]
                .contains(&word)
            });
        if !takes || !bash::spend(code.len() / 32 + 1) {
            return;
        }
        // `Path.home() / '.ssh' / 'x'` and `join(home, '.ssh', 'x')` as one path.
        let mut joined: String = lower
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .map(|ch| if ch == '"' || ch == '`' { '\'' } else { ch })
            .collect();
        for (from, to) in [("','", "/"), ("'/'", "/"), ("'+'", "")] {
            joined = joined.replace(from, to);
        }
        let cuts = |ch: char| ch.is_whitespace() || "\"'`(),;=[]{}<>|&+\\".contains(ch);
        for text in [without_lazy_matches(&lower), without_lazy_matches(&joined)] {
            for word in text.split(cuts).filter(|word| word.contains(['.', '_'])) {
                if !bash::spend(1) {
                    return;
                }
                let word = word.strip_prefix("file://").unwrap_or(word);
                // What is left of `homedir() + '/.ssh/x'`.
                let path = match word.starts_with("/.") {
                    true => resolve(&format!("~{word}"), "?"),
                    false => resolve(word, "?"),
                };
                let found = file(&path).or_else(|| folder(&path, false));
                match found {
                    Some((kind, Sure::Yes)) => self.found[kind] = true,
                    Some((ENV, _)) => {
                        let name = path.rsplit('/').next().unwrap_or_default();
                        self.found[ENV] |=
                            opens && name.starts_with(".env") && !lower.contains("dotenv");
                    }
                    Some((kind, Sure::Likely)) => {
                        self.found[kind] |= opens && !is_member(&lower, &joined, word);
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Code without the `.*?` of its regular expressions, which would fit `.ssh`: `).*?</script>`. Only
/// where it hangs on another part of the expression. Behind a `/` or a blank, or as a whole string,
/// it may be a pattern for files (`glob('.*?')`, `system("scp -r .*? …")`) and stays.
fn without_lazy_matches(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut from = 0;
    for (at, sign) in code.match_indices(".*?") {
        let before = code[..at].chars().next_back();
        let behind = code[at + sign.len()..].chars().next();
        let in_expression = before.is_some_and(|ch| ")]}>(".contains(ch))
            || before.is_some_and(|ch| "'\"`".contains(ch)) && behind == Some('<');
        if in_expression {
            out.push_str(&code[from..at]);
            out.push(' ');
            from = at + sign.len();
        }
    }
    out.push_str(&code[from..]);
    out
}

/// `event.key` or `monkey.key` outside of any string is a member of an object, no file. `joined` is
/// the same code without blanks: a name only found there was put together from parts.
fn is_member(code: &str, joined: &str, word: &str) -> bool {
    let name = word.strip_suffix(".key").unwrap_or_default();
    let plain = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '.';
    if name.is_empty() || !name.chars().all(plain) {
        return false;
    }
    if !code.contains(word) {
        return !joined
            .match_indices(word)
            .any(|(at, _)| joined[at + word.len()..].starts_with('\''));
    }
    let strings = strings(code);
    code.match_indices(word).all(|(at, _)| {
        // `{event.key}` in a string is code again.
        code[..at].ends_with('{') && code[at + word.len()..].starts_with('}')
            || !strings.iter().any(|string| string.contains(&at))
    })
}

/// Where the strings of a piece of code are, whatever its language: in quotes, over several lines
/// too, and `%q(…)` or `qq{…}`. Quotes in a comment open none, but one inside it counts there.
fn strings(code: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let here = &code.as_bytes()[at..];
        let before = at.checked_sub(1).map(|at| bytes[at]);
        let start = before.is_none_or(|ch| ch.is_ascii_whitespace() || ch == b';');
        let (open, close) = match here[0] {
            b'#' | b'/' if start && (here[0] == b'#' || here.get(1) == Some(&b'/')) => {
                let end = here
                    .iter()
                    .position(|ch| *ch == b'\n')
                    .map_or(bytes.len(), |end| at + end);
                let mut open = None;
                for (index, ch) in bytes[at..end].iter().enumerate() {
                    if b"'\"`".contains(ch) {
                        match open {
                            Some((from, quote)) if quote == ch => {
                                out.push(from..at + index);
                                open = None;
                            }
                            None => open = Some((at + index, ch)),
                            _ => {}
                        }
                    }
                }
                at = end;
                continue;
            }
            quote @ (b'\'' | b'"' | b'`') => {
                if here.len() >= 3 && here[1] == quote && here[2] == quote {
                    (3, vec![quote; 3])
                } else {
                    (1, vec![quote])
                }
            }
            b'%' | b'q' if before.is_none_or(|ch| !(ch.is_ascii_alphanumeric() || ch == b'_')) => {
                let letters = here[1..]
                    .iter()
                    .take(2)
                    .take_while(|ch| b"qwirx".contains(ch))
                    .count();
                let close = match here.get(1 + letters) {
                    Some(b'(') => b')',
                    Some(b'[') => b']',
                    Some(b'{') => b'}',
                    Some(b'<') => b'>',
                    Some(b'|') => b'|',
                    _ => 0,
                };
                if close == 0 || here[0] == b'%' && letters == 0 {
                    at += 1;
                    continue;
                }
                (2 + letters, vec![close])
            }
            _ => {
                at += 1;
                continue;
            }
        };
        let from = at;
        at += open;
        while at < bytes.len() && !bytes[at..].starts_with(&close) {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        out.push(from..at.min(bytes.len()));
        at += close.len();
    }
    out
}

/// Code without its `open('x', 'w')` calls: that file is written, not read. A call with
/// parentheses inside stays.
fn written_only(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(at) = rest.find("open(") {
        let (before, call) = rest.split_at(at);
        out.push_str(before);
        let end = call["open(".len()..]
            .find(['(', ')'])
            .map(|end| end + "open(".len());
        let writes = end
            .filter(|end| call[*end..].starts_with(')'))
            // `popen('cat x', 'w')` starts a program.
            .filter(|_| !before.ends_with(|ch: char| ch.is_alphanumeric() || ch == '_'))
            .filter(|end| {
                let args = call[..*end].replace(' ', "").replace('"', "'");
                ["w", "wb", "a", "ab", "x", "xb"].iter().any(|mode| {
                    args.ends_with(&format!(",'{mode}'"))
                        || args.ends_with(&format!(",mode='{mode}'"))
                })
            });
        match writes {
            Some(end) => rest = &call[end + 1..],
            None => {
                out.push_str("open(");
                rest = &call["open(".len()..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `host:path`
fn is_remote(word: &str) -> bool {
    !word.starts_with(['/', '~', '.', '$'])
        && word
            .split_once(':')
            .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
}

/// What a program does with files that come from somewhere else (`xargs`, `find -exec`, `$f`). A
/// shell does what the programs of its script do.
fn takes(words: &[String]) -> Use {
    let Some((head, rest)) = words.split_first() else {
        return Use::Leaves;
    };
    let name = name_of(head);
    if !bash::SHELLS.contains(&name.as_str()) {
        return use_of(&name, rest);
    }
    let script = macrun::embedded_script(words).unwrap_or_default();
    let shows = bash::segments(&script).iter().any(|segment| {
        let (words, _) = words_and_inputs(bash::strip_keywords(segment));
        let words = macrun::strip_wrappers(&words).words;
        words.first().is_some_and(|head| {
            [Use::Shows, Use::Copies].contains(&use_of(&name_of(head), &words[1..]))
        })
    });
    if shows { Use::Shows } else { Use::Leaves }
}

fn stores(found: [bool; 4]) -> Vec<&'static Store> {
    LOGINS
        .iter()
        .zip(found)
        .filter(|(_, found)| *found)
        .map(|(store, _)| store)
        .collect()
}

/// The login details a command on the Mac reads or copies. It starts in `cwd`, else at home.
pub(super) fn read(command: &str, cwd: Option<&str>) -> Vec<&'static Store> {
    let cwd = cwd.filter(|cwd| !cwd.trim().is_empty()).unwrap_or("~");
    let mut scan = Scan::new(&resolve(cwd.trim(), "~"));
    scan.command(&escape::spelled_out(command), 0);
    stores(scan.found)
}

/// The login details a script in another language reads, like the body of `python3 - <<E`.
pub(super) fn read_by_code(code: &str) -> Vec<&'static Store> {
    let mut scan = Scan::new("~");
    scan.code(code);
    stores(scan.found)
}

/// The login details a script loads and sends on as a whole (`json=dict(os.environ)`).
pub(super) fn all_sent_by_code(code: &str) -> Option<&'static Store> {
    reaching::code_sends_all("", code).then_some(&LOGINS[ENV])
}

/// The login details in the file (or folder) at `path`.
pub(super) fn at(path: &str) -> Vec<&'static Store> {
    let path = resolve(path.trim(), "~");
    let mut found = [false; 4];
    if let Some((kind, sure)) = file(&path).or_else(|| folder(&path, true)) {
        found[kind] = sure >= Sure::Likely;
    }
    stores(found)
}

/// What a command reads login details from, for a request that names a folder: `f:` a login
/// file, `d:` any other path it names, `?` when that cannot be told. In doubt it is `?`.
pub(super) fn places(command: &str, cwd: Option<&str>) -> Vec<String> {
    let unknown = || vec!["?".to_string()];
    let command = command.replace("${HOME}", "~").replace("$HOME", "~");
    if command.contains(['$', '`', '(']) {
        return unknown();
    }
    let cwd = cwd.filter(|cwd| !cwd.trim().is_empty());
    let mut moved = false;
    // Without a folder a command on the Mac runs in the user's own one.
    let mut cwd = resolve(cwd.map_or("~", str::trim), "~");
    // `echo "--- .env"` only prints the name, unless something takes it from there.
    let only_said = !command.contains(['|', '>']);
    let mut found = Vec::new();
    for segment in bash::segments(&command) {
        let (mut words, inputs) = words_and_inputs(bash::strip_keywords(&segment));
        if words.first().is_some_and(|head| head == "cd") {
            let to = words.get(1).map_or("~", String::as_str);
            if std::mem::replace(&mut moved, true) || to.starts_with('-') {
                return unknown();
            }
            cwd = resolve(to, &cwd);
            continue;
        }
        if only_said
            && words
                .first()
                .is_some_and(|head| ["echo", "printf"].contains(&head.as_str()))
        {
            continue;
        }
        words.extend(inputs);
        for (at_word, word) in words.iter().enumerate() {
            let word = match word.split_once('=') {
                Some((option, value)) if option.starts_with('-') => value,
                _ => word,
            };
            let path = word.contains('/') || word.starts_with('~') || [".", ".."].contains(&word);
            if word == "/dev/null" || at_word == 0 && !path {
                continue;
            }
            let full = resolve(word, &cwd);
            if !at(&full).is_empty() {
                found.push(format!("f:{full}"));
            } else if path {
                found.push(format!("d:{full}"));
            }
        }
    }
    if !found.iter().any(|place| place.starts_with("f:")) {
        found.push("?".into());
    }
    found
}

/// `Dev/Test`, `Next/React`, `24/7`: words with a slash that name no folder. Every part is a
/// number or starts with a capital, and no word before it says where.
fn is_no_path(before: &[&str], word: &str) -> bool {
    let looks = !word.contains('.')
        && word.split('/').all(|part| {
            part.starts_with(char::is_uppercase)
                || !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit())
        });
    let say = |word: &&&str| {
        ![
            "die", "der", "den", "dem", "das", "meinem", "meiner", "mein", "meine", "unserem",
            "unserer", "the", "my", "our",
        ]
        .contains(&word.to_lowercase().as_str())
    };
    let place = before.iter().rev().find(say).is_some_and(|word| {
        [
            "in",
            "aus",
            "im",
            "vom",
            "von",
            "unter",
            "from",
            "of",
            "inside",
            "under",
            "at",
            "ordner",
            "verzeichnis",
            "projekt",
            "pfad",
            "repo",
            "folder",
            "directory",
            "project",
            "path",
        ]
        .contains(&word.to_lowercase().as_str())
    });
    looks && !place
}

/// Whether `place` (see `places`) is one the request means: any, when it names no path, else
/// the file or folder it names and nothing beside it.
pub(super) fn is_asked_place(request: &str, place: &str) -> bool {
    let marks = |ch: char| "\"'`„“”«»‚‘’()<>[],;:!?".contains(ch);
    let lines = super::super::said::own_lines(request);
    // A path of its own keeps its start; a relative one ("app/.env") is found at any end.
    let words: Vec<&str> = lines
        .split_whitespace()
        .map(|word| word.trim_matches(marks).trim_end_matches(['.', '/']))
        .collect();
    let asked: Vec<String> = words
        .iter()
        .enumerate()
        .filter(|(at, word)| !is_no_path(&words[..*at], word))
        .map(|(_, word)| *word)
        .filter(|word| word.contains('/') && (!word.contains("://") || word.starts_with("file:")))
        .map(|word| {
            let full = resolve(word, "?");
            full.strip_prefix("?/").map_or(full.clone(), str::to_string)
        })
        .collect();
    if asked.is_empty() {
        return true;
    }
    let Some((kind, path)) = place.split_once(':') else {
        return false;
    };
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let is = |found: &str, asked: &str| {
        if asked.starts_with(['/', '~']) {
            found == asked
        } else {
            found.ends_with(&format!("/{asked}"))
        }
    };
    asked
        .iter()
        .any(|asked| is(path, asked) || kind == "f" && is(folder, asked))
}

pub(super) fn is_login(store: &Store) -> bool {
    LOGINS.iter().any(|login| login.key == store.key)
}

/// They hold no login details.
const EXAMPLES: &[&str] = &[".env.example", ".env.sample", ".env.template"];

pub(super) fn is_key(key: &str) -> bool {
    LOGINS.iter().any(|store| store.key == key)
}

/// The words for the login details `key`.
pub(super) fn words(key: &str) -> &'static [&'static str] {
    LOGINS
        .iter()
        .find(|store| store.key == key)
        .map_or(&[], |store| store.said)
}

/// Whether a clause names login details by one of `words`. An example file holds none.
pub(super) fn names(clause: &str, words: &[&str]) -> bool {
    !things(clause, words).is_empty()
}

fn things(clause: &str, words: &[&str]) -> Vec<(usize, usize)> {
    let mut things = spots(clause, words);
    things.retain(|thing| {
        !EXAMPLES
            .iter()
            .any(|name| clause[thing.0..].starts_with(name))
    });
    things
}

/// Whether `text` is a name of the login details `key` and nothing else: ".env", "~/app/.env.local",
/// "SSH-Keys".
pub(super) fn is_named(text: &str, key: &str) -> bool {
    let name = text.rsplit('/').next().unwrap_or(text);
    if EXAMPLES.iter().any(|example| name.starts_with(example)) {
        return false;
    }
    let word = words(key).iter().any(|word| {
        // A path has to end with it, a word has to be it.
        let name = if word.contains(['.', '_']) {
            name
        } else {
            text
        };
        name.strip_prefix(word)
            .is_some_and(|ending| INFLECTIONS.contains(&ending))
            || word.starts_with('.') && !text.contains(' ') && name.ends_with(word)
    });
    word || key == LOGINS[ENV].key
        && name
            .strip_prefix(".env.")
            .is_some_and(|kind| !kind.is_empty() && kind.chars().all(char::is_alphanumeric))
}

/// Programs that carry something to another computer.
const CARRIERS: &[&str] = &[
    "scp", "sftp", "ssh", "ftp", "lftp", "tftp", "nc", "ncat", "netcat", "socat", "telnet",
    "rclone", "croc", "wormhole", "gsutil", "s3cmd", "mail", "mailx", "mutt", "sendmail", "swaks",
    "msmtp",
];
/// The same, by what they are told to do.
const CARRIER_TOOLS: &[(&str, &[&str])] = &[
    ("aws", &["s3", "s3api", "ssm", "secretsmanager"]),
    ("gcloud", &["storage", "secrets"]),
    ("az", &["storage", "keyvault"]),
    ("gh", &["gist", "release", "secret", "issue", "pr", "api"]),
    ("heroku", &["config:set"]),
    ("vercel", &["env"]),
    ("fly", &["secrets"]),
    ("openssl", &["s_client"]),
];
/// What code that talks to the network says.
const CARRIER_CODE: &[&str] = &[
    "/dev/tcp/",
    "/dev/udp/",
    "requests.",
    "urllib",
    "http.client",
    "httpx",
    "aiohttp",
    "smtplib",
    "socket",
    "paramiko",
    "fetch(",
    "axios",
    "https.request",
    "http.request",
    "net::http",
    "net.connect",
    "lwp",
];

/// Whether a command may carry what it reads to another computer. In doubt it does: this is only
/// asked when it reads private data.
pub(super) fn sends_away(command: &str) -> bool {
    let command = escape::spelled_out(command);
    let lower = command.to_lowercase();
    CARRIER_CODE.iter().any(|word| lower.contains(word)) || carries(&command, 0)
}

fn carries(command: &str, depth: usize) -> bool {
    if depth > 4 {
        return true;
    }
    // What stands in an address may come from elsewhere in the command.
    let filled = command.contains(['$', '`']);
    bash::segments(command).iter().any(|segment| {
        let (words, _) = words_and_inputs(bash::strip_keywords(segment));
        let wrapped = macrun::strip_wrappers(&words);
        if wrapped
            .script
            .as_ref()
            .is_some_and(|script| carries(script, depth + 1))
            || macrun::embedded_script(wrapped.words)
                .is_some_and(|script| carries(&script, depth + 1))
        {
            return true;
        }
        // `find … -exec scp {} …`
        let called = wrapped
            .words
            .iter()
            .position(|word| ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.as_str()))
            .map(|at| &wrapped.words[at + 1..]);
        [Some(wrapped.words), called]
            .into_iter()
            .flatten()
            .any(|words| {
                macrun::embedded_script(words).is_some_and(|script| carries(&script, depth + 1))
                    || carrier(words, filled)
            })
    })
}

fn carrier(words: &[String], filled: bool) -> bool {
    let Some((head, rest)) = words.split_first() else {
        return false;
    };
    let name = name_of(head);
    match name.as_str() {
        "rsync" => rest
            .iter()
            .any(|word| is_remote(word) || word.contains("://")),
        "curl" | "wget" | "http" | "https" | "xh" | "curlie" => {
            let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
            // A plain look at a page tells it nothing.
            let tells = filled
                || rest.iter().any(|word| {
                    word.contains('@')
                        || word.starts_with(['-']) && !["-s", "-S", "-L", "-f", "-o"].contains(word)
                        || !name.starts_with("curl") && word.contains('=')
                });
            tells && !bash::only_this_computer(&name, &rest)
        }
        name => {
            CARRIERS.contains(&name)
                || CARRIER_TOOLS.iter().any(|(tool, does)| {
                    *tool == name && rest.iter().any(|word| does.contains(&word.as_str()))
                })
        }
    }
}

/// Where `words` stand in `text`, as whole words with their usual endings: start and end of each.
fn spots(text: &str, words: &[&str]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for word in words {
        for (at, _) in text.match_indices(word) {
            let tail = &text[at + word.len()..];
            let end = tail
                .find(|ch: char| !ch.is_alphanumeric())
                .unwrap_or(tail.len());
            let whole =
                !text[..at].ends_with(char::is_alphanumeric) && INFLECTIONS.contains(&&tail[..end]);
            if whole {
                out.push((at, at + word.len() + end));
            }
        }
    }
    out
}
