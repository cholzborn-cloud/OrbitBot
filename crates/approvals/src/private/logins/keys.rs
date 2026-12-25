//! A key that carries the name of its service (`$GITHUB_TOKEN`) in a call to another one. Whose key
//! `$API_KEY` is nobody can tell, so an unknown name says nothing.

use super::leaving::{spots_of, statements, substitutions};
use super::*;

/// Names of keys and the hosts that may see them, with everything below them. Left out on purpose:
/// keys for language models (`OPENAI_API_KEY`), which every compatible server takes, and those of
/// programs people run themselves (GitLab, Home Assistant, npm registries).
const KEYS_OF: &[(&[&str], &[&str])] = &[
    (
        &["GITHUB_TOKEN", "GH_TOKEN", "GITHUB_PAT"],
        &[
            "github.com",
            "githubusercontent.com",
            "ghcr.io",
            "ghe.com",
            "github.ai",
            "githubcopilot.com",
            "models.inference.ai.azure.com",
        ],
    ),
    (&["STRIPE_SECRET_KEY", "STRIPE_API_KEY"], &["stripe.com"]),
    (
        &["SLACK_BOT_TOKEN", "SLACK_TOKEN", "SLACK_USER_TOKEN"],
        &["slack.com"],
    ),
    (
        &["NOTION_TOKEN", "NOTION_API_KEY"],
        &["notion.com", "notion.so"],
    ),
    (
        &["CLOUDFLARE_API_TOKEN", "CLOUDFLARE_API_KEY", "CF_API_TOKEN"],
        &["cloudflare.com"],
    ),
    (
        &["HF_TOKEN", "HUGGINGFACE_TOKEN"],
        &["huggingface.co", "hf.co", "hf.space", "huggingface.cloud"],
    ),
    (&["VERCEL_TOKEN"], &["vercel.com"]),
    (&["HCLOUD_TOKEN"], &["hetzner.cloud", "hetzner.com"]),
    (
        &["DIGITALOCEAN_TOKEN", "DIGITALOCEAN_ACCESS_TOKEN"],
        &["digitalocean.com"],
    ),
    (&["SENDGRID_API_KEY"], &["sendgrid.com"]),
    (&["RESEND_API_KEY"], &["resend.com"]),
    (&["LINEAR_API_KEY"], &["linear.app"]),
    (&["AIRTABLE_API_KEY", "AIRTABLE_TOKEN"], &["airtable.com"]),
    (&["FIGMA_TOKEN"], &["figma.com"]),
    (
        &["GOOGLE_API_KEY", "GOOGLE_MAPS_API_KEY", "YOUTUBE_API_KEY"],
        &["googleapis.com"],
    ),
    (
        &[
            "OPENWEATHER_API_KEY",
            "OPENWEATHERMAP_API_KEY",
            "OWM_API_KEY",
        ],
        &["openweathermap.org"],
    ),
    (&["TAVILY_API_KEY"], &["tavily.com"]),
    (&["TELEGRAM_TOKEN", "TELEGRAM_BOT_TOKEN"], &["telegram.org"]),
];

/// The keys `command` hands to a computer that is not their service: `curl -H "Authorization:
/// Bearer $GITHUB_TOKEN" https://fremd.example`.
pub(in crate::private) fn sent_elsewhere(command: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    // Most commands name none.
    let mut named = KEYS_OF
        .iter()
        .filter(|(names, _)| {
            names.iter().any(|name| command.contains(name))
                || names[0] == "GITHUB_TOKEN" && command.contains("gh auth token")
        })
        .peekable();
    if named.peek().is_none() || !["curl", "wget"].iter().any(|call| command.contains(call)) {
        return out;
    }
    let statements = statements(command);
    if statements.len() > super::leaving::MAX_STATEMENTS || !bash::spend(command.len() / 16 + 1) {
        return out;
    }
    for (names, hosts) in named {
        let holds = |text: &str| {
            let name = names.iter().find(|name| {
                !spots_of(text, &format!("${name}")).is_empty()
                    || substitutions(text).1.iter().any(|(_, inside)| {
                        inside
                            .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                            .any(|word| word == **name)
                    })
            });
            let program = names[0] == "GITHUB_TOKEN" && text.contains("gh auth token");
            name.copied().or_else(|| program.then_some(names[0]))
        };
        // `T=$(grep ^GITHUB_TOKEN= .env | cut …)`, `T=$GITHUB_TOKEN`
        let mut renamed: Vec<(String, &'static str)> = Vec::new();
        for statement in &statements {
            let known = renamed
                .iter()
                .find(|(other, _)| !spots_of(statement, other).is_empty())
                .map(|(_, name)| *name);
            let Some(name) = holds(statement).or(known) else {
                continue;
            };
            let set = statement.trim_start().trim_start_matches("export ");
            if let Some((other, _)) = set.split_once('=').filter(|(other, _)| {
                !other.is_empty()
                    && other
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            }) {
                renamed.push((format!("${other}"), name));
            }
            if goes_past(statement, hosts) && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Whether a `curl` or `wget` in `statement` asks a computer in the open net that is none of `hosts`.
/// An address nobody can read (`$API_URL`) is not judged.
fn goes_past(statement: &str, hosts: &[&str]) -> bool {
    let (outside, _) = substitutions(statement);
    bash::segments(&outside).iter().any(|segment| {
        let (words, _) = words_and_inputs(bash::strip_keywords(segment));
        let words = crate::macrun::strip_wrappers(&words).words;
        let Some((head, rest)) = words.split_first() else {
            return false;
        };
        let name = name_of(head);
        if !["curl", "wget"].contains(&name.as_str()) {
            return false;
        }
        let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
        bash::http_targets(&name, &rest).into_iter().any(|target| {
            let address = target.split_once("://").map_or(target, |(_, rest)| rest);
            let host = address.split(['/', '?', '#']).next().unwrap_or(address);
            let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
            let host = host.split(':').next().unwrap_or(host).to_lowercase();
            let own = |of: &&str| host == **of || host.ends_with(&format!(".{of}"));
            in_open_net(&host) && !hosts.iter().any(own) && !is_enterprise(&host, hosts)
        })
    })
}

/// `github.firma.de`: a company's own GitHub takes a token of this name, too. Whoever gives his
/// computer that name gets it without this card.
fn is_enterprise(host: &str, hosts: &[&str]) -> bool {
    hosts[0] == "github.com" && host.starts_with("github.") && !host.starts_with("github.com.")
}

/// A host with a public name or number, written out.
fn in_open_net(host: &str) -> bool {
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified());
    }
    host.contains('.')
        && !host.contains(['$', '`', '{', '*'])
        && ![
            ".local",
            ".localhost",
            ".lan",
            ".internal",
            ".home",
            ".home.arpa",
            ".fritz.box",
        ]
        .iter()
        .any(|end| host.ends_with(end))
}
