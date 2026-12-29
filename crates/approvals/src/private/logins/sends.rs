//! What a command really hands to another computer: data or a file that goes along with a call.
//! Loading a page, a search pattern, a link in a text that is only written down and a comment send
//! nothing. Each call is judged by itself; what cannot be told counts as sending.

use super::super::super::{bash, escape, macrun};
use super::leaving::{self, substitutions};
use super::reaching;
use super::*;

/// The card's word for a computer the command does not name in plain text.
const SOMEWHERE: &str = "einen anderen Rechner";

/// Programs that send mail.
const MAILERS: &[&str] = &["mail", "mailx", "mutt", "sendmail", "msmtp", "swaks"];

/// Programs that hand over what comes in on their input.
const PIPES: &[&str] = &[
    "nc", "ncat", "netcat", "telnet", "socat", "openssl", "websocat",
];

/// Words and options with which a program nobody knows hands something over.
const GIVES: &[&str] = &[
    "send",
    "post",
    "push",
    "upload",
    "publish",
    "put",
    "sync",
    "--upload",
    "--upload-file",
    "--data",
    "--file",
    "-d",
    "-F",
    "-f",
    "-m",
    "--message",
];

/// Clients of a service: naming a computer, they hand it what they are told.
const CLIENTS: &[&str] = &[
    "mosquitto_pub",
    "mqtt",
    "mqttx",
    "redis-cli",
    "psql",
    "mysql",
    "mariadb",
    "mongo",
    "mongosh",
    "sqlcmd",
    "clickhouse-client",
    "influx",
    "kafkacat",
    "kcat",
    "ntfy",
    "logger",
    "ldapadd",
    "ldapmodify",
    "snmpset",
    "snmptrap",
    "snmpinform",
    "cqlsh",
    "etcdctl",
    "nats",
    "amqp-publish",
];

/// What a command line tool of a service does without handing anything over.
const ONLY_READS: &[&str] = &[
    "list",
    "ls",
    "view",
    "show",
    "status",
    "logs",
    "log",
    "pull",
    "download",
    "inspect",
    "get",
    "describe",
    "search",
    "clone",
    "checkout",
    "diff",
    "watch",
    "help",
    "--help",
    "--version",
    "whoami",
];

/// The addresses `text` writes out: the `HOST` of `nc "$HOST" 4000` is none.
fn written(text: &str) -> Vec<String> {
    let mut to = leaving::addresses(text);
    to.retain(|to| !text.contains(&format!("${to}")) && !text.contains(&format!("${{{to}}}")));
    to
}

/// The computers and people `command` hands something to. Empty: it sends nothing, or only to
/// this computer.
pub(in crate::private) fn hands_out(command: &str) -> Vec<String> {
    let _session = bash::Session::start();
    let mut found = Found::default();
    found.command(command, 0);
    if bash::over() {
        found.unknown = true;
    }
    if found.unknown && found.to.is_empty() {
        let all = written(&bash::strip_data_heredocs(command));
        match all.is_empty() {
            true => found.add(SOMEWHERE),
            false => all.iter().for_each(|to| found.add(to)),
        }
    }
    found.to
}

/// What a plain load of `command` takes along in the address or the request, and where to: such a
/// load sends nothing by itself, but written-out private data would go with it.
pub(in crate::private) fn takes_along(command: &str) -> Vec<(String, &'static str)> {
    let _session = bash::Session::start();
    let mut found = Found::default();
    found.command(command, 0);
    found.along
}

#[derive(Default)]
struct Found {
    to: Vec<String>,
    /// Something is sent to a computer the call does not name.
    unknown: bool,
    /// What a plain load takes along (`takes_along`).
    along: Vec<(String, &'static str)>,
}

/// What a call gets from the command around it.
#[derive(Clone, Copy)]
struct Around<'a> {
    command: &'a str,
    /// A pipe, a `<` or a here-document feeds it.
    fed: bool,
}

impl Found {
    fn add(&mut self, to: &str) {
        if !self.to.iter().any(|known| known == to) {
            self.to.push(to.to_string());
        }
    }

    /// Something goes out with the call `segment`.
    fn sends(&mut self, segment: &str) {
        let to = written(segment);
        if !to.is_empty() {
            to.iter().for_each(|to| self.add(to));
        } else if !only_here(segment) {
            self.unknown = true;
        }
    }

    fn command(&mut self, command: &str, depth: usize) {
        if depth > 4 || !bash::spend(command.len() / 16 + 1) {
            self.unknown = true;
            return;
        }
        // A script the command writes and starts, or gives to a program on its input.
        for script in bash::started_scripts(command) {
            match script.reader {
                bash::Reader::Shell => self.command(&script.text, depth + 1),
                bash::Reader::Code => self.code("", &script.text, depth),
                bash::Reader::AppleScript => self.code("osascript", &script.text, depth),
            }
        }
        for (head, body) in fed_code(command) {
            match bash::SHELLS.contains(&head.as_str()) {
                true => self.command(&body, depth + 1),
                false => self.code(&head, &body, depth),
            }
        }
        // The text of a here-document that is only written down is no call, a comment neither.
        let text = without_comments(&bash::strip_data_heredocs(command));
        // `$(…)` and backticks are calls of their own; where they stand, a `$` stays. The shell
        // splits there, which would cut an address from what is put into it.
        let (text, inside) = substitutions(&counted(&text));
        for (_, inner) in inside {
            self.command(&inner, depth + 1);
        }
        let spelled = escape::spelled_out(&text);
        let around = Around {
            command: &spelled,
            fed: false,
        };
        for segment in bash::segments(&spelled) {
            self.call(&segment, around, depth);
        }
        // What a pipe feeds: `cat notes | ssh host`.
        for (segment, piped) in bash::piped_segments(&spelled) {
            if piped {
                self.call(
                    &segment,
                    Around {
                        fed: true,
                        ..around
                    },
                    depth,
                );
            }
        }
    }

    /// One part of a command.
    fn call(&mut self, segment: &str, around: Around, depth: usize) {
        if !bash::spend(segment.len() / 64 + 1) {
            self.unknown = true;
            return;
        }
        let bare = bash::strip_keywords(segment);
        if ["/dev/tcp/", "/dev/udp/"]
            .iter()
            .any(|net| bare.contains(net))
            && bare.contains(['<', '>'])
        {
            self.sends(bare);
        }
        let (words, inputs) = words_and_inputs(bare);
        let fed = around.fed || !inputs.is_empty() || bare.contains("<<");
        let around = Around { fed, ..around };
        self.words(&words, segment, around, depth);
        // `find … -exec curl -F f=@{} …`
        if let Some(at) = words
            .iter()
            .position(|word| ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.as_str()))
        {
            self.words(&words[at + 1..], segment, around, depth);
        }
        // `docker run … curlimages/curl -d …`
        if words
            .first()
            .is_some_and(|head| ["docker", "podman"].contains(&name_of(head).as_str()))
            && let Some(at) = words.iter().position(|word| name_of(word) == "curl")
        {
            self.words(&words[at..], segment, around, depth);
        }
    }

    fn words(&mut self, words: &[String], segment: &str, around: Around, depth: usize) {
        let wrapped = macrun::strip_wrappers(words);
        if let Some(script) = wrapped
            .script
            .clone()
            .or_else(|| macrun::embedded_script(wrapped.words))
            && script.len() < segment.len()
        {
            self.command(&script, depth + 1);
            return;
        }
        let call = reaching::call(words);
        let Some((_, rest)) = call.words.split_first() else {
            return;
        };
        let name = reaching::program(&call);
        let fed = around.fed || call.fed;
        // Words that come from a list (`xargs`, `parallel`).
        let listed = call.fed.then(|| replaced_by(words));
        if is_interpreter(&name) || ["tsx", "ts-node"].contains(&name.as_str()) {
            let inline = rest
                .windows(2)
                .find(|pair| ["-c", "-e", "--eval", "-r"].contains(&pair[0].as_str()))
                .map(|pair| pair[1].as_str());
            match inline {
                Some(code) => self.code(&name, code, depth),
                // A script file with an address and something to hand over.
                None if other_sends(&name, call.words, fed) => self.sends(segment),
                None => {
                    for word in rest.iter().filter(|word| word.contains("://")) {
                        self.address(word);
                    }
                }
            }
            return;
        }
        let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
        // `sed 's#^#https://…?q=#' notes | xargs curl`: the address is made of a list.
        if ["sed", "awk", "gawk", "printf"].contains(&name.as_str())
            && ["curl", "wget"]
                .iter()
                .any(|load| around.command.contains(load))
        {
            for word in &rest {
                let open = ["=#", "=|", "=%s", "=/"]
                    .iter()
                    .any(|end| word.contains(end))
                    || word.ends_with(['=', '?']);
                if open && word.contains("://") && !written(word).is_empty() {
                    self.sends(word);
                }
            }
        }
        let sends = match name.as_str() {
            "curl" | "curlie" => curl_sends(&rest, around.command, listed.as_deref()),
            "wget" => wget_sends(&rest, around.command, listed.as_deref()),
            "http" | "https" | "xh" => httpie_sends(&rest, around.command, fed),
            "scp" | "rsync" => copies_away(&rest),
            "sftp" | "ftp" | "lftp" | "smbclient" | "tftp" => {
                fed || rest.iter().any(|word| {
                    ["put ", "mput ", "mirror -R", "mirror --reverse"]
                        .iter()
                        .any(|does| word.contains(does))
                        || ["-b", "put"].contains(word)
                })
            }
            "ssh" | "mosh" | "autossh" => ssh_sends(&rest, fed),
            "openssl" if !rest.contains(&"s_client") => false,
            name if PIPES.contains(&name) => {
                fed || rest
                    .iter()
                    .any(|word| word.contains("OPEN:") || word.contains("FILE:"))
            }
            name if MAILERS.contains(&name) => true,
            "git" => has_word(&rest, &["push", "send-email"]),
            "gh" | "glab" => forge_sends(&rest),
            "rclone" | "gsutil" | "s3cmd" | "aws" => uploads(&name, &rest, fed),
            "botctl" => false,
            name if ["echo", "printf", "open", "xdg-open"].contains(&name) => {
                name.ends_with("open") && rest.iter().any(|word| filled(word, around.command))
            }
            name if [LOOKS, SHOWERS, PATTERN_FIRST, COPIERS, bash::SHELLS]
                .iter()
                .any(|list| list.contains(&name)) =>
            {
                name.ends_with("awk") && awk_sends(&rest)
            }
            name if ["ping", "ping6", "dig", "nslookup", "host", "drill"].contains(&name) => {
                rest.iter().any(|word| filled(word, around.command))
            }
            _ => other_sends(&name, call.words, fed),
        };
        // Data for this computer leaves nobody, whatever address stands in it.
        // Not so through a proxy or another route: that computer gets it.
        let elsewhere = |word: &&str| {
            let long = [
                "--proxy",
                "--preproxy",
                "--socks",
                "--connect-to",
                "--resolve",
                "--config",
            ];
            long.iter().any(|option| word.starts_with(option))
                || word.starts_with('-') && !word.starts_with("--") && word.contains(['x', 'K'])
        };
        if ["curl", "curlie", "wget"].contains(&name.as_str())
            && bash::only_this_computer(&name, &rest)
            && !rest.iter().any(elsewhere)
            && !segment.contains(['$', '`'])
        {
            return;
        }
        if !sends && ["ssh", "mosh", "autossh"].contains(&name.as_str()) {
            // A sentence written into the remote command goes along.
            let sentence = rest.iter().any(|word| {
                word.split(['\'', '"'])
                    .skip(1)
                    .step_by(2)
                    .any(|quoted| quoted.split_whitespace().count() >= 3)
            });
            if let Some(host) = rest.iter().find(|word| word.contains('.'))
                && sentence
            {
                let host = host.rsplit('@').next().unwrap_or(host).to_string();
                self.take(&host, "einen Text im Befehl");
            }
        }
        if !sends {
            let shows = ["echo", "printf"].contains(&name.as_str())
                || [LOOKS, SHOWERS, PATTERN_FIRST]
                    .iter()
                    .any(|list| list.contains(&name.as_str()));
            if !shows && !["git", "gh", "glab"].contains(&name.as_str()) {
                self.loads(&name, &rest, around.command);
            }
            return;
        }
        match name.as_str() {
            "gh" => self.add("GitHub"),
            // A remote or an image by its name (`git push origin`) goes where it was set up to go.
            "git" | "docker" | "podman" => written(segment).iter().for_each(|to| self.add(to)),
            _ => self.sends(segment),
        }
    }

    /// A call that only loads: what stands written out in its addresses and headers.
    fn loads(&mut self, name: &str, rest: &[&str], command: &str) {
        let curl = ["curl", "curlie"].contains(&name);
        let mut addresses: Vec<String> = match curl || name == "wget" {
            true => bash::http_targets(name, rest)
                .into_iter()
                .map(str::to_string)
                .collect(),
            false => rest.iter().map(|word| word.to_string()).collect(),
        };
        addresses.retain(|word| word.contains("://") || curl && word.contains(['/', '?', '.']));
        let mut headers = Vec::new();
        let mut data = Vec::new();
        // Sign-ins: a value the command reads itself may be anything.
        let mut signs = Vec::new();
        for (at, word) in rest.iter().enumerate() {
            let next = rest.get(at + 1).copied();
            let short = word.len() > 1 && !word.starts_with("--") && word.starts_with('-');
            if [
                "--user",
                "--oauth2-bearer",
                "--proxy-header",
                "-H",
                "--header",
            ]
            .contains(word)
                || curl && short && word.ends_with(['u', 'U'])
            {
                signs.extend(next);
            } else {
                let glued = ["--user=", "--password=", "--http-password=", "--header="];
                signs.extend(glued.iter().find_map(|option| word.strip_prefix(option)));
            }
        }
        let signs = signs.iter().any(|value| read_here(value, command));
        let mut words = rest.iter();
        while let Some(word) = words.next() {
            if ["-H", "--header"].contains(word) {
                headers.extend(words.next().map(|value| value.to_string()));
            } else if let Some(value) = word.strip_prefix("--header=") {
                headers.push(value.to_string());
            } else if curl
                && ["-A", "-e", "-b", "--user-agent", "--referer", "--cookie"].contains(word)
            {
                headers.extend(words.next().map(|value| format!("cookie: {value}")));
            } else if curl && ["-d", "--data", "--data-urlencode", "--data-raw"].contains(word) {
                data.extend(words.next().map(|value| value.to_string()));
            }
        }
        // `curl -G -d q=x URL`: the fields stand in the address.
        if !data.is_empty()
            && let Some(first) = addresses.first_mut()
        {
            let joint = if first.contains('?') { '&' } else { '?' };
            *first = format!("{first}{joint}{}", data.join("&"));
        }
        for address in &addresses {
            self.address(address);
        }
        let Some(host) = addresses.first().and_then(|address| host_of(address)) else {
            return;
        };
        if signs {
            self.take(
                &host,
                "eine Anmeldung oder Kopfzeile mit einem gelesenen Wert",
            );
        }
        for header in headers {
            if let Some(what) = telltale_header(&header) {
                self.take(&host, what);
            }
        }
    }

    fn take(&mut self, host: &str, what: &'static str) {
        let one = (host.to_string(), what);
        if !self.along.contains(&one) {
            self.along.push(one);
        }
    }

    fn address(&mut self, address: &str) {
        if let Some(host) = host_of(address)
            && let Some(what) = telltale_address(address)
        {
            self.take(&host, what);
        }
    }

    /// Code in another language: a plain look at a page sends nothing.
    fn code(&mut self, name: &str, code: &str, depth: usize) {
        if !bash::spend(code.len() / 64 + 1) {
            self.unknown = true;
            return;
        }
        let lower = code.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        // Code that starts a shell command: `os.system("curl -d @x …")`.
        if has(&[
            "system(",
            "subprocess",
            "exec(",
            "execsync",
            "popen",
            "do shell script",
        ]) {
            for literal in literals(code) {
                if literal.contains(' ') && literal.len() < code.len() {
                    self.command(&literal, depth + 1);
                }
            }
            if has(&["'curl'", "\"curl\"", "'scp'", "\"scp\"", "'nc'", "\"nc\""]) {
                self.sends(code);
            }
        }
        if name == "osascript" {
            if has(&["send"]) && has(&["mail", "messages", "nachrichten"])
                || has(&["open location"]) && code.contains('&')
            {
                self.sends(code);
            }
            return;
        }
        if !leaving::says_carrier(code) && !reaching::code_reaches(name, code) {
            return;
        }
        // An argument of a call, not a variable that happens to be called `data` or `body`.
        let tight: String = lower.split_whitespace().collect();
        let argument = |name: &str| {
            ["(", ","]
                .iter()
                .any(|before| tight.contains(&format!("{before}{name}=")))
        };
        let gives = ["data", "json", "files", "body", "params"]
            .iter()
            .any(|name| argument(name))
            || has(&[
                "post(",
                "'post'",
                "\"post\"",
                "put(",
                "'put'",
                "\"put\"",
                "patch(",
                "'patch'",
                "body:",
                ".send",
                "send(",
                "sendall",
                "sendmail",
                "send_message",
                "upload",
                "smtp",
                "socket",
                "ftplib",
                "paho",
                "('net')",
                "('tls')",
                "('dns')",
            ]);
        // An address put together from values.
        let built = literals(code).iter().any(|literal| {
            literal.contains("://")
                && (["{", "%s"].iter().any(|part| literal.contains(part))
                    || code.split_once(literal.as_str()).is_some_and(|(_, after)| {
                        let after = after.trim_start_matches(['"', '\'', '`', ' ']);
                        ["+", "%", ".format", ".concat"]
                            .iter()
                            .any(|part| after.starts_with(part))
                    }))
        });
        // What is read from a file or the environment, put into the call or its headers.
        let reads = lower.lines().any(|line| {
            let has = |words: &[&str]| words.iter().any(|word| line.contains(word));
            has(&["get(", "urlopen(", "request(", "fetch(", "headers"])
                && (has(&["+", "headers"]) && has(&["open(", "read", "environ", "argv"]))
        });
        // Read on one line, loaded on another: the address or the headers are no written text.
        let reading = has(&[
            "open(",
            ".read",
            "environ",
            "argv",
            "subprocess",
            "input(",
            "stdin",
        ]);
        let loose = reading && loads_loosely(&lower, &tight);
        if gives || built || reads || loose {
            self.sends(code);
        } else {
            for literal in literals(code) {
                if literal.contains("://") {
                    self.address(&literal);
                }
            }
        }
    }
}

/// A call that loads whose address, or whose headers, are not written out. The next one of a list
/// that is gone through (`for u in …: get(u)`) is only where to look, headers written as a plain
/// table are too.
fn loads_loosely(lower: &str, tight: &str) -> bool {
    let calls = [
        "requests.get(",
        "httpx.get(",
        "session.get(",
        "client.get(",
        "axios.get(",
        "http.get(",
        "https.get(",
        "urlopen(",
        "request(",
        "fetch(",
    ];
    let word = |ch: char| !(ch.is_ascii_alphanumeric() || ch == '_');
    let listed: Vec<&str> = lower
        .split("for ")
        .skip(1)
        .filter_map(|after| after.split_once(" in "))
        .map(|(name, _)| name.trim())
        .collect();
    let address = calls.iter().any(|call| {
        tight.match_indices(call).any(|(at, _)| {
            let argument = &tight[at + call.len()..];
            let (name, after) = argument.split_at(argument.find(word).unwrap_or(argument.len()));
            let after = after.strip_prefix(".strip()").unwrap_or(after);
            !argument.is_empty()
                && !argument.starts_with(['\'', '"', '`', ')'])
                && !(listed.contains(&name) && after.starts_with([')', ',']))
        })
    });
    address
        || tight.match_indices("headers=").any(|(at, _)| {
            let value = &tight[at + "headers=".len()..];
            let name = &value[..value.find(word).unwrap_or(value.len())];
            let table = match name.is_empty() {
                true => value,
                false => match tight.split_once(&format!("{name}={{")) {
                    Some((_, table)) => table,
                    None => return true,
                },
            };
            let table = table.split('}').next().unwrap_or_default();
            ["open(", "read", "environ", "argv"]
                .iter()
                .any(|reads| table.contains(reads))
        })
}

/// Whether a value holds what the command itself reads: a `$(…)` (a `$` without a name here), or a
/// variable the command fills.
fn read_here(value: &str, command: &str) -> bool {
    value.contains('`')
        || value.match_indices('$').any(|(at, _)| {
            let name: String = value[at + 1..]
                .trim_start_matches('{')
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect();
            name.is_empty()
                || command.contains(&format!("{name}="))
                || command.contains(&format!("read {name}"))
                || command.contains(&format!("read -r {name}"))
        })
}

/// Words of a script that reach another computer, also without a web address (`https://`) in it. Not the
/// ones that are plain words, too (`mail`, `requests`).
const CARRIES: &[&str] = &[
    "curl",
    "wget",
    "scp",
    "sftp",
    "rsync",
    "ssh",
    "nc",
    "ncat",
    "netcat",
    "telnet",
    "socat",
    "websocat",
    "s_client",
    "smtplib",
    "ftplib",
    "paramiko",
    "HTTPConnection",
    "HTTPSConnection",
    "create_connection",
    "SOCK_STREAM",
    "SOCK_DGRAM",
    "TCPSocket",
    "fsockopen",
    "mutt",
    "sendmail",
    "msmtp",
    "swaks",
];

/// Whether the text of a script goes to another computer.
pub(in crate::private) fn online(text: &str) -> bool {
    text.match_indices("://").any(|(at, _)| {
        let rest = &text[at + 3..];
        let host = rest
            .split(|ch: char| ch.is_whitespace() || "/?#'\"`\\,;<>|&()".contains(ch))
            .next()
            .unwrap_or_default();
        !host.is_empty() && !bash::local_host(host)
    }) || text.lines().any(|line| {
        // Only this line: another one that names this computer says nothing about it.
        !["localhost", "127.0.0.1", "[::1]"]
            .iter()
            .any(|here| line.contains(here))
            && (line.contains("/dev/tcp/")
                || line
                    .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                    .any(|word| CARRIES.contains(&word)))
    })
}

/// The computer of a web address, this computer left out.
fn host_of(address: &str) -> Option<String> {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    (host.contains('.') && !host.contains(['$', '`', ' ']) && !bash::local_host(host))
        .then(|| host.to_string())
}

const MAIL: &str = "eine E-Mail-Adresse";
const PHONE: &str = "eine Telefonnummer";
const CODED: &str = "einen langen oder kodierten Wert";

/// An e-mail address, a phone number or a coded value anywhere in `text`.
fn telltale(text: &str) -> Option<&'static str> {
    let text = text
        .replace("%40", "@")
        .replace("%2B", "+")
        .replace("%20", " ");
    let mail = text.match_indices('@').any(|(at, _)| {
        let named = text[..at].ends_with(|ch: char| ch.is_ascii_alphanumeric());
        let domain: String = text[at + 1..]
            .chars()
            .take_while(|ch| ch.is_alphanumeric() || ".-".contains(*ch))
            .collect();
        let end = domain
            .trim_end_matches('.')
            .rsplit_once('.')
            .map(|(_, end)| end);
        named && end.is_some_and(|end| end.len() > 1 && end.chars().all(char::is_alphabetic))
    });
    if mail {
        return Some(MAIL);
    }
    let phone = text
        .split(|ch: char| !(ch.is_ascii_digit() || " +-()/".contains(ch)))
        .any(|run| {
            let run = run.trim_matches([' ', '-', '/', '(', ')']);
            let digits = run.chars().filter(char::is_ascii_digit).count();
            (run.starts_with('+') || run.starts_with('0')) && (9..=15).contains(&digits)
        });
    if phone {
        return Some(PHONE);
    }
    let coded = text
        .split(['/', '?', '&', '=', ' ', ':', ',', ';'])
        .any(|part| {
            let part = part.trim_end_matches('=');
            let has = |test: fn(&char) -> bool| part.chars().any(|ch| test(&ch));
            part.len() >= 32
                && (part.chars().all(|ch| ch.is_ascii_hexdigit())
                    || part
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || "+-_".contains(ch))
                        && has(char::is_ascii_uppercase)
                        && has(char::is_ascii_lowercase)
                        && has(char::is_ascii_digit))
        });
    coded.then_some(CODED)
}

/// Parameters that steer a page and say nothing about anybody.
const TECHNICAL: &[&str] = &[
    "lang", "hl", "gl", "sort", "order", "format", "type", "fields", "units", "timezone",
    "current", "daily", "hourly", "ref", "page", "limit", "offset", "per_page", "id", "v",
    "locale", "region", "country", "safe", "source", "client", "action", "output", "version",
    "key", "apikey", "api_key", "token", "appid", "category", "view", "tab", "filter",
];

/// Parameters of a search, also of a shop.
const SEARCH: &[&str] = &[
    "q",
    "query",
    "search",
    "k",
    "s",
    "term",
    "suche",
    "suchbegriff",
    "keyword",
    "keywords",
    "searchterm",
];

fn telltale_address(address: &str) -> Option<&'static str> {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.split('#').next().unwrap_or(rest);
    let start = rest.find(['/', '?'])?;
    let tail = &rest[start..];
    if let Some(what) = telltale(tail) {
        return Some(what);
    }
    let (path, query) = tail.split_once('?')?;
    let pairs: Vec<(&str, &str)> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    if pairs.iter().any(|(_, value)| value.len() >= 80) {
        return Some(CODED);
    }
    let sentence = pairs.iter().any(|(name, value)| {
        !SEARCH.contains(&name.to_lowercase().as_str())
            && value
                .replace("%20", "+")
                .split('+')
                .filter(|word| word.chars().any(char::is_alphabetic))
                .count()
                >= 3
    });
    if sentence {
        return Some("einen ganzen Satz");
    }
    let host = rest[..start].to_lowercase();
    let search = ["google.", "bing.", "duckduckgo.", "ecosia.", "startpage."]
        .iter()
        .any(|engine| host.contains(engine))
        || ["search", "suche"]
            .iter()
            .any(|word| path.to_lowercase().contains(word))
        || pairs
            .iter()
            .any(|(name, _)| SEARCH.contains(&name.to_lowercase().as_str()));
    let said = pairs
        .iter()
        .filter(|(name, value)| {
            let name = name.to_lowercase();
            !TECHNICAL.contains(&name.as_str())
                && !name.starts_with("utm_")
                && value.chars().count() > 3
                && value.chars().any(char::is_alphabetic)
                && !["true", "false", "json"].contains(value)
        })
        .count();
    (!search && said >= 2).then_some("mehrere Angaben")
}

/// Headers every page load may carry.
const USUAL_HEADERS: &[&str] = &[
    "accept",
    "accept-language",
    "accept-encoding",
    "user-agent",
    "content-type",
    "referer",
    "cache-control",
    "connection",
    "origin",
    "pragma",
    "dnt",
    "range",
    "cookie",
    "upgrade-insecure-requests",
    "x-requested-with",
];

fn telltale_header(header: &str) -> Option<&'static str> {
    let (name, value) = header.split_once(':')?;
    let (name, value) = (name.trim().to_lowercase(), value.trim());
    if let Some(what) = telltale(value).filter(|what| *what != CODED) {
        return Some(what);
    }
    let usual = USUAL_HEADERS.contains(&name.as_str())
        || name.starts_with("sec-")
        || name.starts_with("if-")
        || ["authorization", "key", "token", "auth"]
            .iter()
            .any(|end| name.ends_with(end));
    (!usual && !value.contains('$') && (value.contains(' ') || value.len() >= 16))
        .then_some("eine eigene Kopfzeile mit Text")
}

/// `$((n+1))`, `$(seq 1 5)` and `$(date …)` bring in nothing: each stands as a number.
fn counted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("$(") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let inner = &from[2..];
        let end = ["(", "seq ", "date "]
            .iter()
            .any(|start| inner.starts_with(start))
            .then(|| behind_first_value(from).map(|after| from.len() - after.len()))
            .flatten()
            .filter(|end| !from[2..*end].contains("$(") && !from[..*end].contains('`'));
        match end {
            Some(end) => {
                out.push('0');
                rest = &from[end..];
            }
            None => {
                out.push_str("$(");
                rest = inner;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The command without `# …` comments, quotes kept in mind.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('\'') => {}
            _ if ch == '\\' => {
                out.push(ch);
                out.extend(chars.next());
                continue;
            }
            Some(_) => {}
            None if matches!(ch, '\'' | '"') => quote = Some(ch),
            None if ch == '#' && (out.is_empty() || out.ends_with([' ', '\t', '\n', ';'])) => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            }
            None => {}
        }
        out.push(ch);
    }
    out
}

/// Whether every address the call names is one of this computer.
fn only_here(segment: &str) -> bool {
    let mut hosts = segment.match_indices("://").map(|(at, _)| {
        let ends = |ch: char| ch.is_whitespace() || "/?#'\"`\\,;<>|&()$".contains(ch);
        bash::local_host(segment[at + 3..].split(ends).next().unwrap_or_default())
    });
    let words = words_and_inputs(bash::strip_keywords(segment)).0;
    let bare = words
        .iter()
        .any(|word| word.starts_with("localhost") || word.starts_with("127.0.0.1"));
    match hosts.next() {
        Some(first) => first && hosts.all(|here| here),
        None => bare,
    }
}

/// The here-documents a program reads as its code: `python3 - <<'EOF'`, `bash <<EOF`.
fn fed_code(command: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if !command.contains("<<") {
        return out;
    }
    let bodies = bash::heredoc_bodies_of(command);
    let openers = command.lines().filter(|line| {
        line.match_indices("<<")
            .any(|(at, _)| !line[at..].starts_with("<<<") && !line[..at].ends_with('<'))
    });
    for (line, body) in openers.zip(bodies) {
        let before = line.split("<<").next().unwrap_or_default();
        let Some((segment, _)) = bash::piped_segments(before).pop() else {
            continue;
        };
        let words = bash::tokenize(bash::strip_keywords(&segment));
        let words = macrun::strip_wrappers(&words).words;
        let words = bash::behind_runner(words);
        if let Some(head) = words.first() {
            let name = name_of(head);
            if is_interpreter(&name) || bash::SHELLS.contains(&name.as_str()) {
                out.push((name, body));
            }
        }
    }
    out
}

/// The strings written in code.
fn literals(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = code.chars();
    while let Some(ch) = chars.next() {
        if !matches!(ch, '\'' | '"' | '`') {
            continue;
        }
        let mut literal = String::new();
        while let Some(next) = chars.next() {
            match next {
                '\\' => literal.extend(chars.next()),
                next if next == ch => break,
                next => literal.push(next),
            }
        }
        out.push(literal);
    }
    out
}

/// What `xargs -I{}` or `parallel` puts the words of its list in place of.
fn replaced_by(words: &[String]) -> String {
    words
        .iter()
        .enumerate()
        .find_map(|(at, word)| match word.strip_prefix("-I") {
            Some("") => words.get(at + 1).cloned(),
            Some(glued) => Some(glued.to_string()),
            None => None,
        })
        .unwrap_or_else(|| "{}".to_string())
}

/// Whether a value of the call takes in something from elsewhere in the command: a `$(…)` or a
/// variable inside a text. A word that is one variable or one `$(…)` and at most a plain path is
/// only where to look.
fn filled(word: &str, command: &str) -> bool {
    if !word.contains(['$', '`']) {
        return false;
    }
    if let Some(after) = behind_first_value(word) {
        return !(after.is_empty() || after.starts_with('/')) || takes_in(after, command);
    }
    takes_in(word, command)
}

/// What stands behind the variable or `$(…)` a word starts with.
fn behind_first_value(word: &str) -> Option<&str> {
    if let Some(inner) = word.strip_prefix("$(") {
        let mut open = 1;
        for (at, ch) in inner.char_indices() {
            open += i32::from(ch == '(') - i32::from(ch == ')');
            if open == 0 {
                return Some(&inner[at + 1..]);
            }
        }
        return Some("");
    }
    if let Some(inner) = word.strip_prefix('`') {
        return Some(inner.split_once('`').map_or("", |(_, after)| after));
    }
    let name = word.strip_prefix('$')?;
    if let Some(braced) = name.strip_prefix('{') {
        return braced.split_once('}').map(|(_, after)| after);
    }
    let end = name
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .unwrap_or(name.len());
    Some(&name[end..])
}

/// Whether a `$` in `text` brings in more than a counter: not `$((…))`, `$(seq …)`, `$(date …)` or
/// the variable of a loop over words that are written out.
fn takes_in(text: &str, command: &str) -> bool {
    if text.contains('`') {
        return true;
    }
    text.match_indices('$').any(|(at, _)| {
        let rest = &text[at + 1..];
        if rest.starts_with("((") || rest.starts_with("(seq ") || rest.starts_with("(date ") {
            return false;
        }
        let name: String = rest
            .trim_start_matches('{')
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        name.is_empty() || !counts_only(&name, command)
    })
}

/// `for i in 1 2 3`, `for i in {1..5}`, `for i in $(seq 1 5)`.
fn counts_only(name: &str, command: &str) -> bool {
    let start = format!("for {name} in ");
    let mut loops = command.match_indices(&start).peekable();
    loops.peek().is_some()
        && loops.all(|(at, _)| {
            let list = command[at + start.len()..]
                .split([';', '\n'])
                .next()
                .unwrap_or_default()
                .trim();
            list.starts_with("$(seq ") || !list.contains(['$', '`', '*', '?'])
        })
}

/// A header that signs in with a variable: `-H "Authorization: Bearer $KEY"`.
fn signs_in_header(value: &str) -> bool {
    !value.contains("$(")
        && !value.contains('`')
        && value.split_once(':').is_some_and(|(name, _)| {
            let name = name.trim().to_lowercase();
            ["authorization", "key", "token", "auth"]
                .iter()
                .any(|end| name.ends_with(end))
        })
}

fn writing_method(method: &str) -> bool {
    ["post", "put", "patch", "delete"].contains(&method.to_lowercase().as_str())
}

/// Whether a `curl` call hands something over.
fn curl_sends(rest: &[&str], command: &str, listed: Option<&str>) -> bool {
    const VALUED: &str = "AbcCdDeEFHKmoPQrtTuUwxXyYz";
    let get = rest.iter().any(|word| {
        *word == "--get"
            || word.len() > 1 && !word.starts_with("--") && word.starts_with('-') && {
                let group = &word[1..];
                group
                    .find(|ch| VALUED.contains(ch))
                    .map_or(group, |at| &group[..at])
                    .contains('G')
            }
    });
    // `curl -G -d q=x`: written out, it is a search like any address.
    let plain: Vec<&str>;
    let rest = match get {
        true => {
            let mut kept = Vec::new();
            let mut words = rest.iter().copied();
            while let Some(word) = words.next() {
                if ["-d", "--data", "--data-urlencode", "--data-raw"].contains(&word) {
                    let value = words.next().unwrap_or_default();
                    if value.contains(['@', '$', '`']) && filled_or_file(value, command) {
                        return true;
                    }
                    continue;
                }
                kept.push(word);
            }
            plain = kept;
            &plain[..]
        }
        false => rest,
    };
    let mut words = rest.iter().copied();
    while let Some(word) = words.next() {
        let (option, value) = if let Some(long) = word.strip_prefix("--") {
            let (long, glued) = match long.split_once('=') {
                Some((long, value)) => (long, Some(value)),
                None => (long, None),
            };
            if long.starts_with("data")
                || long.starts_with("form") && long != "form-escape"
                || ["json", "upload-file", "url-query", "config"].contains(&long)
            {
                return true;
            }
            let option = match long {
                "header" | "proxy-header" => 'H',
                "user-agent" => 'A',
                "referer" => 'e',
                "cookie" => 'b',
                "request" => 'X',
                "url" => ' ',
                _ => continue,
            };
            (option, glued.or_else(|| words.next()).unwrap_or_default())
        } else if let Some(group) = word.strip_prefix('-').filter(|group| !group.is_empty()) {
            let Some(at) = group.find(|ch| VALUED.contains(ch)) else {
                continue;
            };
            let option = group[at..].chars().next().unwrap_or_default();
            if "dFTK".contains(option) {
                return true;
            }
            let value = match &group[at + 1..] {
                "" => words.next().unwrap_or_default(),
                glued => glued,
            };
            (option, value)
        } else {
            (' ', word)
        };
        let goes = match option {
            'X' => writing_method(value),
            'H' => value.starts_with('@') || filled_text(value, command) && !signs_in_header(value),
            'A' | 'e' | 'b' => filled_text(value, command),
            ' ' => {
                !value.starts_with(['<', '>'])
                    && !value.starts_with("2>")
                    && (filled(value, command)
                        || listed.is_some_and(|mark| value.find(mark).is_some_and(|at| at > 0)))
            }
            _ => false,
        };
        if goes {
            return true;
        }
    }
    false
}

/// `q@file`, `@file`, or a value taken from elsewhere.
fn filled_or_file(value: &str, command: &str) -> bool {
    let file = value
        .split_once('@')
        .is_some_and(|(name, _)| !name.contains('='));
    file || value.contains(['$', '`']) && takes_in(value, command)
}

/// Like `filled`, for a value that is a text of its own: a header, a user agent.
fn filled_text(value: &str, command: &str) -> bool {
    value.contains(['$', '`']) && takes_in(value, command)
}

fn wget_sends(rest: &[&str], command: &str, listed: Option<&str>) -> bool {
    let agent = rest
        .windows(2)
        .any(|pair| pair[0] == "-U" && filled_text(pair[1], command));
    agent
        || rest.iter().any(|word| {
            ["--post-data", "--post-file", "--body-data", "--body-file"]
                .iter()
                .any(|option| word.starts_with(option))
                || word.strip_prefix("--method=").is_some_and(writing_method)
                || word
                    .strip_prefix("--user-agent=")
                    .is_some_and(|value| filled_text(value, command))
                || word
                    .strip_prefix("--header=")
                    .is_some_and(|value| filled_text(value, command) && !signs_in_header(value))
                || !word.starts_with(['-', '<', '>'])
                    && (filled(word, command)
                        || listed.is_some_and(|mark| word.find(mark).is_some_and(|at| at > 0)))
        })
}

fn httpie_sends(rest: &[&str], command: &str, fed: bool) -> bool {
    fed || rest.iter().any(|word| {
        writing_method(word)
            || filled(word, command)
            || !word.starts_with('-')
                && !word.contains("://")
                && (word.contains('=') || word.contains('@'))
    })
}

fn has_word(rest: &[&str], wanted: &[&str]) -> bool {
    rest.iter().any(|word| wanted.contains(word))
}

fn is_far(word: &str) -> bool {
    is_remote(word) || word.contains("://") && !word.starts_with("file:")
}

/// `scp notes host:` hands over, `scp host:notes .` only takes.
fn copies_away(rest: &[&str]) -> bool {
    let valued = ["-i", "-P", "-o", "-F", "-J", "-l", "-S", "-e", "-c"];
    let operands = bash::operands(rest, &valued);
    let operands: Vec<&&str> = operands
        .iter()
        // `find … -exec scp {} host: \;`
        .filter(|word| !word.starts_with(['<', '>']) && !word.starts_with("2>"))
        .filter(|word| !matches!(**word, ";" | "\\;" | "+"))
        .collect();
    match operands.split_last() {
        Some((target, sources)) => is_far(target) && !sources.is_empty(),
        None => false,
    }
}

/// What goes to the other computer with `ssh`: its input, and what the command carries in itself.
fn ssh_sends(rest: &[&str], fed: bool) -> bool {
    let valued = [
        "-i", "-p", "-l", "-o", "-F", "-J", "-e", "-L", "-R", "-D", "-b", "-c", "-m",
    ];
    let operands = bash::operands(rest, &valued);
    let remote = operands.get(1..).unwrap_or_default().join(" ");
    fed || remote.contains(['$', '`', '>'])
        || remote
            .split(|ch: char| !ch.is_alphanumeric())
            .any(|word| ["echo", "printf", "curl", "wget", "scp", "nc", "mail"].contains(&word))
}

/// What `gh` does beyond reading.
fn forge_sends(rest: &[&str]) -> bool {
    if rest.first() == Some(&"api") {
        let writes = rest.iter().any(|word| {
            ["-f", "-F", "--field", "--raw-field", "--input"].contains(word)
                || word.starts_with("--field=")
                || word.starts_with("--input=")
        });
        let method = rest
            .windows(2)
            .find(|pair| ["-X", "--method"].contains(&pair[0]))
            .map(|pair| pair[1]);
        return match method {
            Some(method) => writing_method(method),
            None => writes,
        };
    }
    let does: Vec<&str> = rest
        .iter()
        .copied()
        .filter(|word| !word.starts_with('-'))
        .take(2)
        .collect();
    !does.is_empty() && !does.iter().any(|word| ONLY_READS.contains(word))
}

/// Cloud tools: a copy to their storage, a secret, a message.
fn uploads(name: &str, rest: &[&str], fed: bool) -> bool {
    let moves = [
        "cp", "copy", "copyto", "sync", "mv", "move", "moveto", "rsync", "put",
    ];
    if has_word(rest, &moves) {
        return rest
            .iter()
            .rev()
            .find(|word| !word.starts_with(['-', '<', '>']))
            .is_some_and(|last| is_far(last));
    }
    if name != "aws" {
        return fed || has_word(rest, &["rcat", "mb"]);
    }
    fed || rest.iter().any(|word| {
        ["put-", "send-", "publish", "create-", "upload-"]
            .iter()
            .any(|does| word.starts_with(does))
    })
}

fn awk_sends(rest: &[&str]) -> bool {
    rest.iter().any(|script| {
        script.contains("/inet/")
            || (script.contains("system(") || script.contains("| \"") || script.contains("|\""))
                && script
                    .split(|ch: char| !ch.is_alphanumeric())
                    .any(|word| ["curl", "wget"].contains(&word) || CARRIERS.contains(&word))
    })
}

/// A program nobody listed: it sends when it names another computer and is given something.
fn other_sends(name: &str, words: &[String], fed: bool) -> bool {
    let rest = words.get(1..).unwrap_or_default();
    let substituted = rest.iter().any(|word| word.contains(['$', '`']));
    let handed = rest
        .iter()
        .any(|word| word.starts_with('@') || word.contains("=@") || GIVES.contains(&word.as_str()));
    let reads = rest
        .first()
        .is_some_and(|does| ONLY_READS.contains(&does.as_str()));
    if [
        "vercel", "netlify", "wrangler", "heroku", "fly", "flyctl", "railway", "supabase",
    ]
    .contains(&name)
        || ["doppler", "eas", "firebase", "gcloud", "az", "kubectl"].contains(&name)
    {
        let at_home = [
            "dev", "run", "local", "start", "serve", "build", "login", "config",
        ];
        return !rest.is_empty()
            && !reads
            && !rest
                .first()
                .is_some_and(|does| at_home.contains(&does.as_str()));
    }
    if ["docker", "podman"].contains(&name) {
        return rest.iter().any(|word| word == "push" || word == "--push");
    }
    if more_carriers(name, rest) {
        return true;
    }
    let Some(computer) = reaching::address(words) else {
        // An address nobody can read, and something that is handed over.
        return (handed || fed) && rest.iter().any(|word| word.contains("://"));
    };
    // Named by a web address, a program mostly fetches. A client of a service, another scheme
    // (`mqtt://`) or `--host` mean it talks to that computer; `-u`, `-h` or `a.b:1` alone may be
    // anything (`sort -u a.txt`, `du -h x.log`).
    let web = rest.iter().any(|word| {
        (word.starts_with("http://") || word.starts_with("https://")) && word.contains(computer)
    });
    let talks = !web
        && (CLIENTS.contains(&name)
            || rest.iter().any(|word| {
                word.contains("://") && !word.starts_with("file:") && word.contains(computer)
                    || [
                        "--host",
                        "--hostname",
                        "--server",
                        "--broker",
                        "--bootstrap-server",
                    ]
                    .iter()
                    .any(|option| word.starts_with(option))
            }));
    talks || handed || fed || substituted
}

/// Carriers of `CARRIERS` and tools that send with some of their commands, not handled above.
fn more_carriers(name: &str, rest: &[String]) -> bool {
    ["croc", "wormhole"].contains(&name) && rest.iter().any(|word| word == "send")
        || leaving::more_tools(name, rest)
        || CARRIER_TOOLS.iter().any(|(tool, does)| {
            *tool == name && rest.iter().any(|word| does.contains(&word.as_str()))
        })
}
