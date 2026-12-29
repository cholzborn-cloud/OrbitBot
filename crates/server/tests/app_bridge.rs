//! Orbis use the app like the user (ADR 24): `botctl app` reaches user routes through the
//! bridge, which lets free routes through and keeps approvals, secrets and the user's words
//! closed. Against a real `orbitbotd` with throwaway data and the fake harness.

mod common;

use common::{Server, wait_for};
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

#[test]
fn an_orbi_makes_a_group_but_never_decides_or_speaks_for_the_user() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let body = format!("{{\"name\":\"Planung\",\"members\":[\"{a}\",\"{b}\"]}}");
    server.write_control(
        "app.sh",
        &format!(
            "r() {{ out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }}\n\
             r botctl app POST /groups '{body}'\n\
             r botctl app POST /approvals/1 '{{\"decision\":\"allowed\"}}'\n\
             r botctl app GET /secrets\n\
             r botctl app POST /bots/{b}/messages '{{\"text\":\"hallo\"}}'\n\
             r botctl app GET /bots/{b}/messages\n\
             r botctl app GET /nope\n\
             r botctl app guide gruppe\n\
             r botctl app PATCH /bots/{b} '{{\"primary\":true,\"confirm\":true}}'\n\
             r botctl app GET '/bots/%2562/messages'\n\
             r botctl app GET '/search?q=hallo'\n"
        ),
    );
    server.send_text(&a, "job:relayscript:app:silent");
    let lines: Vec<String> = wait_for("ten bridge calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.app"));
        (out.lines().count() >= 10).then(|| out.lines().map(String::from).collect())
    });
    assert!(
        lines[0].starts_with("0|") && lines[0].contains("Planung"),
        "{lines:?}"
    );
    let groups = server.get("/api/groups").body;
    assert!(
        groups
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "Planung"),
        "{groups}"
    );
    for (line, word) in [
        (&lines[1], "Freigaben"),
        (&lines[2], "Tresor"),
        (&lines[3], "Namen des Nutzers"),
        (&lines[4], "Einzelchat eines anderen Orbis"),
        (&lines[5], "gibt es in der App nicht"),
        (&lines[7], "erste Ansprechpartner"),
        (&lines[8], "gibt es in der App nicht"),
        (&lines[9], "botctl find"),
    ] {
        assert!(line.starts_with("1|") && line.contains(word), "{line}");
    }
    assert!(
        lines[6].starts_with("0|") && lines[6].contains("Gruppe löschen"),
        "{}",
        lines[6]
    );
    assert!(
        !server
            .get(&format!("/api/bots/{b}/messages"))
            .body
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["text"] == "hallo")
    );
    let log = server.get(&format!("/api/bots/{a}/log")).body.to_string();
    assert!(log.contains("App: POST /groups"), "{log}");
}

#[test]
fn a_deletion_through_the_app_waits_for_a_card() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.write_control(
        "del.sh",
        "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n\
         r botctl app DELETE /skills/irgendwas\n",
    );
    server.send_text(&a, "job:relayscript:del:silent");
    // The call waits for the card; the user refuses it.
    let card = wait_for("the approval card", Duration::from_secs(30), || {
        server
            .get("/api/approvals")
            .body
            .as_array()
            .and_then(|all| all.iter().find(|c| c["status"] == "pending").cloned())
    });
    // One plain sentence on the card, the exact call in the details.
    assert_eq!(card["text"], "Löscht den Skill „irgendwas“", "{card}");
    assert_eq!(card["detail"], "DELETE /skills/irgendwas", "{card}");
    server.post(
        &format!("/api/approvals/{}", card["id"].as_i64().unwrap()),
        serde_json::json!({"decision": "deny"}),
    );
    let line = wait_for("the delete call", Duration::from_secs(30), || {
        let out = server.control(&format!("{a}.del"));
        out.lines().next().map(String::from)
    });
    assert!(
        line.starts_with("1|") && line.contains("Abgelehnt"),
        "{line}"
    );
}

#[test]
fn the_bridge_keeps_other_chats_vault_headers_and_webhook_keys_from_an_orbi() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cleo"));
    // Bea has a chat line the preview would show.
    server.send_text(&b, "Geheimes Wort im Chat von Bea");
    server.wait_idle(&b);
    let group = server
        .post(
            "/api/groups",
            serde_json::json!({"name":"Fremd","members":[b,c]}),
        )
        .body;
    let routine_b = server
        .post(
            &format!("/api/bots/{b}/routines"),
            serde_json::json!({"name":"rb","instruction":"x","cron":"0 9 * * *"}),
        )
        .body["id"]
        .as_str()
        .unwrap()
        .to_string();
    let g = group["id"].as_str().unwrap().to_string();
    server.write_control(
        "guard.sh",
        &format!(
            "r() {{ out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }}\n\
             r botctl app GET /state\n\
             r botctl app GET /bots\n\
             r botctl app POST /mcp '{{\"name\":\"x\",\"kind\":\"https\",\"url\":\"https://example.com/mcp\",\"headers\":[{{\"name\":\"a\",\"secret\":\"b\"}}]}}'\n\
             r botctl app POST /bots/{a}/routines '{{\"name\":\"r\",\"instruction\":\"x\",\"cron\":\"0 9 * * *\",\"webhook\":true}}'\n\
             r botctl app GET /groups/{g}/messages\n\
             r botctl app GET /bots/{a}/messages\n\
             r botctl app PATCH /routines/{routine_b} '{{\"instruction\":\"y\"}}'\n\
             r botctl app POST /routines/{routine_b}/run\n\
             r botctl app POST /bots/{b}/routines '{{\"name\":\"r\",\"instruction\":\"x\",\"cron\":\"0 9 * * *\"}}'\n\
             r botctl app GET /groups/{g}/attachments\n"
        ),
    );
    server.write_control(
        "join.sh",
        &format!("botctl app PATCH /groups/{g} '{{\"members\":[\"{b}\",\"{c}\",\"{a}\"]}}'\n"),
    );
    server.send_text(&a, "job:relayscript:guard:reply:ok");
    let lines: Vec<String> = wait_for("ten bridge calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.guard"));
        (out.lines().count() >= 10).then(|| out.lines().map(String::from).collect())
    });
    for line in &lines[..2] {
        assert!(line.starts_with("0|") && line.contains("Bea"), "{line}");
        assert!(!line.contains("Geheimes Wort"), "{line}");
    }
    assert!(
        lines[2].starts_with("1|") && lines[2].contains("Tresor"),
        "{}",
        lines[2]
    );
    assert!(
        lines[3].starts_with("0|") && !lines[3].contains("webhookKey"),
        "{}",
        lines[3]
    );
    for line in [&lines[4], &lines[9]] {
        assert!(
            line.starts_with("1|") && line.contains("nicht Mitglied"),
            "{line}"
        );
    }
    assert!(lines[5].starts_with("0|"), "{}", lines[5]);
    // Another Orbi's routines: never, and its instruction stays as it was.
    for line in &lines[6..9] {
        assert!(
            line.starts_with("1|") && line.contains("Routinen"),
            "{line}"
        );
    }
    let routines = server.get(&format!("/api/bots/{b}/routines")).body;
    let routines = routines.as_array().unwrap();
    assert_eq!(routines.len(), 1, "{routines:?}");
    assert_eq!(routines[0]["instruction"], "x");
    server.wait_idle(&a);
    // A non-member cannot add itself to a group without a card: the call waits, nothing changes.
    server.send_text(&a, "job:relayscript:join:silent");
    let card = wait_for("the group card", Duration::from_secs(30), || {
        server
            .get("/api/approvals")
            .body
            .as_array()
            .and_then(|all| {
                all.iter()
                    .find(|c| {
                        c["status"] == "pending"
                            && c["text"]
                                .as_str()
                                .is_some_and(|t| t.starts_with("Ändert die Gruppe"))
                    })
                    .cloned()
            })
    });
    assert!(!card["text"].as_str().unwrap().contains(&g), "{card}");
    assert!(card["detail"].as_str().unwrap().contains(&g), "{card}");
    let all = server.get("/api/groups").body;
    let found = all
        .as_array()
        .and_then(|all| all.iter().find(|x| x["id"] == g.as_str()))
        .cloned()
        .expect("the group is listed");
    assert!(!found["members"].to_string().contains(&a), "{found}");
    // Turn the card down so no call stays waiting.
    let id = card["id"].as_i64().unwrap();
    server.post(
        &format!("/api/approvals/{id}"),
        serde_json::json!({"decision":"denied"}),
    );
}

#[test]
fn an_orbi_reads_no_key_of_an_own_mcp_server() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let url = "https://nutzer:GEHEIM@mcp.example.com:8443/s/GEHEIM/mcp?key=GEHEIM";
    for (name, body) in [
        (
            "zap",
            serde_json::json!({"name":"zap","kind":"https","url":url,"headers":[]}),
        ),
        (
            "kommando",
            serde_json::json!({"name":"kommando","kind":"command","command":"mcp-tool","args":["--api-key","GEHEIM"]}),
        ),
    ] {
        assert_eq!(server.post("/api/mcp", body).status, 201, "{name}");
    }
    server.write_control(
        "mcp.sh",
        "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n\
         r botctl app GET /mcp\n\
         r botctl app GET /plugins/zap\n\
         r botctl app GET /plugins/kommando\n",
    );
    server.send_text(&a, "job:relayscript:mcp:silent");
    let lines: Vec<String> = wait_for("three bridge calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.mcp"));
        (out.lines().count() >= 3).then(|| out.lines().map(String::from).collect())
    });
    for line in &lines {
        assert!(line.starts_with("0|") && !line.contains("GEHEIM"), "{line}");
    }
    assert!(
        lines[0].contains("https://mcp.example.com:8443\""),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains("https://mcp.example.com:8443\""),
        "{}",
        lines[1]
    );
    assert!(lines[2].contains("mcp-tool"), "{}", lines[2]);
    // The user's form still gets everything.
    assert_eq!(server.get("/api/plugins/zap").body["url"], url);
    assert_eq!(
        server.get("/api/plugins/kommando").body["args"][1],
        "GEHEIM"
    );
    assert!(server.get("/api/mcp").body.to_string().contains("GEHEIM"));
}

/// `r CMD…` records "exit|output" of one bridge call per line.
const RECORD: &str = "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n";

#[test]
fn an_orbi_reads_only_its_own_conversations_and_handoffs() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cleo"));
    // Ava asks Bea and Bea asks Cleo, each answer with a word of its own.
    server.send_text(&a, "job:ask:Bea:reply:wort-von-bea");
    server.wait_idle(&a);
    server.send_text(&b, "job:ask:Cleo:reply:wort-von-cleo");
    server.wait_idle(&b);
    wait_for("both answers", Duration::from_secs(30), || {
        let all = server.get("/api/delegations").body;
        let answered = all
            .as_array()?
            .iter()
            .filter(|d| d["status"] == "answered")
            .count();
        (answered >= 2).then_some(())
    });
    server.write_control(
        "own.sh",
        &format!(
            "{RECORD}r botctl app GET /pairs/{b}/{c}\n\
             r botctl app GET /pairs/{b}/{a}\n\
             r botctl app GET /delegations\n"
        ),
    );
    server.send_text(&a, "job:relayscript:own:silent");
    let lines: Vec<String> = wait_for("three bridge calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.own"));
        (out.lines().count() >= 3).then(|| out.lines().map(String::from).collect())
    });
    // What Bea and Cleo wrote each other stays theirs.
    assert!(
        lines[0].starts_with("1|") && lines[0].contains("privat"),
        "{}",
        lines[0]
    );
    assert!(!lines[0].contains("wort-von-cleo"), "{}", lines[0]);
    // Ava's own conversation with Bea, whichever Orbi is named first.
    assert!(
        lines[1].starts_with("0|") && lines[1].contains("wort-von-bea"),
        "{}",
        lines[1]
    );
    // Only Ava's own handoffs, none between Bea and Cleo.
    assert!(
        lines[2].starts_with("0|") && lines[2].contains("wort-von-bea"),
        "{}",
        lines[2]
    );
    assert!(
        !lines[2].contains("wort-von-cleo") && !lines[2].contains(&format!("\"{c}\"")),
        "{}",
        lines[2]
    );
    // The user's own API is unchanged: every delegation and every pair.
    let all = server.get("/api/delegations").body.to_string();
    assert!(
        all.contains("wort-von-bea") && all.contains("wort-von-cleo"),
        "{all}"
    );
    let pair = server.get(&format!("/api/pairs/{b}/{c}"));
    assert_eq!(pair.status, 200);
    assert!(
        pair.body.to_string().contains("wort-von-cleo"),
        "{}",
        pair.body
    );
}

#[test]
fn an_orbi_sees_whether_a_program_works_but_not_its_account() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    // Claude is signed in with an account (the fake program names it); Codex has a key of its own.
    let login = server.root.join("data/auth/claude/login");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(login.join(".credentials.json"), "{}").unwrap();
    let key = server.request(
        "PUT",
        "/api/harnesses/codex/key",
        Some(serde_json::json!({"key": "sk-proj-0123456789abcdef-CODEXKEY"})),
    );
    assert_eq!(key.status, 200, "{}", key.body);
    // The user's "Verwalten" panel shows the account and the masked key.
    let user = server.get("/api/harnesses/auth").body.to_string();
    for shown in ["konto@example.com", "Testfirma", "keyMasked"] {
        assert!(user.contains(shown), "{shown}: {user}");
    }
    server.write_control(
        "auth.sh",
        &format!("{RECORD}r botctl app GET /harnesses/auth\n"),
    );
    server.send_text(&a, "job:relayscript:auth:silent");
    let line = wait_for("the bridge call", Duration::from_secs(40), || {
        server
            .control(&format!("{a}.auth"))
            .lines()
            .next()
            .map(String::from)
    });
    assert!(
        line.starts_with("0|") && line.contains("\"state\": \"ok\""),
        "{line}"
    );
    for private in [
        "konto@example.com",
        "Testfirma",
        "\"account\"",
        "keyMasked",
        "XKEY",
    ] {
        assert!(!line.contains(private), "{private}: {line}");
    }
}

#[test]
fn replacing_a_skill_asks_with_an_overwrite_card_on_both_ways() {
    // Approval timeout 0: a card answers "pending" at once instead of waiting.
    let server = Server::start_ready(0);
    let a = id(&server.primary());
    let made = server.post(
        "/api/skills",
        serde_json::json!({"name":"wochenplan","description":"Plant die Woche.","body":"Alt."}),
    );
    assert_eq!(made.status, 201, "{}", made.body);
    let draft = server.control.join("draft.json");
    std::fs::write(
        &draft,
        r#"{"name":"wochenplan","description":"Plant die Woche neu.","steps":[{"intent":"Kalender lesen","check":"Termine stehen da"}]}"#,
    )
    .unwrap();
    server.write_control(
        "skill.sh",
        &format!(
            "r() {{ out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }}\n\
             r botctl app POST /skills '{{\"name\":\"wochenplan\",\"description\":\"Neu.\",\"body\":\"Neu.\"}}'\n\
             r botctl skill draft --json {}\n",
            draft.display()
        ),
    );
    server.send_text(&a, "job:relayscript:skill:silent");
    wait_for("both calls", Duration::from_secs(30), || {
        (server.control(&format!("{a}.skill")).lines().count() >= 2).then_some(())
    });
    // Both ways make a `loeschen` card without "Immer erlauben" that the chat titles "overwrite".
    let messages = server.get(&format!("/api/bots/{a}/messages")).body;
    let cards: Vec<&Value> = messages
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["card"])
        .filter(|card| card["kind"] == "approval")
        .collect();
    assert_eq!(cards.len(), 2, "{cards:?}");
    for card in cards {
        assert_eq!(card["reason"], "loeschen", "{card}");
        assert_eq!(card["overwrite"], true, "{card}");
        assert_eq!(card["alwaysAllow"], false, "{card}");
    }
    // The old skill is untouched while the cards are open.
    let skills = server.get("/api/skills").body;
    let old = skills
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "wochenplan")
        .unwrap();
    assert_eq!(old["description"], "Plant die Woche.");
}

#[test]
fn an_orbi_reads_only_the_missions_of_its_own_chats() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // A mission in Ava's direct chat, with a report that carries a word of hers.
    server.send_text(&a, "job:plan:1:step:done:1:finish:reply:auftrag-von-ava");
    server.wait_idle(&a);
    let mission = wait_for("Ava's report", Duration::from_secs(20), || {
        let list = server.get(&format!("/api/missions?chat=bot:{a}")).body;
        list.as_array()?
            .iter()
            .find(|m| !m["report"].is_null())
            .and_then(|m| m["id"].as_i64())
    });
    let script = format!(
        "{RECORD}r botctl app GET '/missions?chat=bot:{a}'\n\
         r botctl app GET /missions/{mission}\n\
         r botctl app GET '/missions?chat=bot:{b}'\n"
    );
    server.write_control("missions.sh", &script);
    // Bea reads Ava's missions: refused, by list and by id; her own list works.
    server.send_text(&b, "job:relayscript:missions:silent");
    let lines: Vec<String> = wait_for("Bea's three calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{b}.missions"));
        (out.lines().count() >= 3).then(|| out.lines().map(String::from).collect())
    });
    for line in &lines[..2] {
        assert!(line.starts_with("1|") && line.contains("privat"), "{line}");
        assert!(!line.contains("auftrag-von-ava"), "{line}");
    }
    assert!(lines[2].starts_with("0|"), "{}", lines[2]);
    // Ava reads her own, by list and by id.
    server.send_text(&a, "job:relayscript:missions:silent");
    let own: Vec<String> = wait_for("Ava's three calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.missions"));
        (out.lines().count() >= 3).then(|| out.lines().map(String::from).collect())
    });
    for line in &own[..2] {
        assert!(
            line.starts_with("0|") && line.contains("auftrag-von-ava"),
            "{line}"
        );
    }
    // Ava reading Bea's list is refused just the same.
    assert!(
        own[2].starts_with("1|") && own[2].contains("privat"),
        "{}",
        own[2]
    );
}

/// ADR 33: only the user changes an approval mode, through neither the bridge nor the Orbi routes.
#[test]
fn an_orbi_never_changes_an_approval_mode() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.write_control(
        "app.sh",
        &format!(
            "r() {{ out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }}\n\
             r botctl app PATCH /bots/{b} '{{\"approvalMode\":\"all\"}}'\n\
             r botctl app PUT /settings '{{\"approvalMode\":\"all\"}}'\n\
             r botctl app POST /bots '{{\"name\":\"Cora\",\"approvalMode\":\"all\"}}'\n"
        ),
    );
    server.send_text(&a, "job:relayscript:app:silent");
    let lines: Vec<String> = wait_for("three bridge calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.app"));
        (out.lines().count() >= 3).then(|| out.lines().map(String::from).collect())
    });
    for line in &lines {
        assert!(line.contains("ändert nur der Nutzer"), "{lines:?}");
    }
    let bots = server.get("/api/bots").body;
    assert!(
        bots.as_array()
            .unwrap()
            .iter()
            .all(|bot| bot["approvalMode"] == "auto"),
        "{bots}"
    );
    assert_eq!(bots.as_array().unwrap().len(), 2);
    assert_eq!(server.get("/api/settings").body["approvalMode"], "auto");
    // The user changes it; anything but the three words is refused.
    let set = server.patch(
        &format!("/api/bots/{b}"),
        serde_json::json!({"approvalMode":"ask"}),
    );
    assert_eq!(set.status, 200, "{set:?}");
    assert_eq!(set.body["approvalMode"], "ask");
    let refused = server.patch(
        &format!("/api/bots/{b}"),
        serde_json::json!({ "approvalMode": "yolo" }),
    );
    assert_eq!(refused.status, 400, "{refused:?}");
    // `null` goes back to the default.
    let back = server.patch(
        &format!("/api/bots/{b}"),
        serde_json::json!({ "approvalMode": null }),
    );
    assert_eq!(back.status, 200, "{back:?}");
    assert_eq!(back.body["approvalMode"], "auto");
    assert_eq!(back.body["approvalModeOwn"], false);
}

/// A card holds a command or a brief of the user's: an Orbi sees only the open cards of its own
/// chat, and none at all while it works for another Orbi.
#[test]
fn an_orbi_sees_only_its_own_open_cards() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // A card of Bea's own, still open when she looks.
    server.write_control(
        "own.sh",
        &format!(
            "{RECORD}botctl approve --reason veroeffentlichen 'Karte von Bea' >/dev/null 2>&1 &\n\
             sleep 2\nr botctl app GET /approvals\nkill $!\n"
        ),
    );
    server.write_control("look.sh", &format!("{RECORD}r botctl app GET /approvals\n"));
    server.send_text(&a, "approve-user-e2e");
    let card = wait_for("Ava's card", Duration::from_secs(20), || {
        let open = server.get("/api/approvals").body;
        open.as_array()?.first().cloned()
    });
    assert_eq!(card["botId"], a.as_str(), "{card:#?}");
    let line_of = |name: &str, count: usize| -> String {
        wait_for("the bridge call", Duration::from_secs(40), || {
            let out = server.control(&format!("{b}.{name}"));
            (out.lines().count() >= count).then(|| out.lines().last().unwrap().to_string())
        })
    };
    // Bea finds nothing of Ava's.
    server.send_text(&b, "job:relayscript:look:silent");
    let line = line_of("look", 1);
    assert!(line.starts_with("0|"), "{line}");
    assert!(!line.contains("User card fixture"), "{line}");
    server.wait_idle(&b);
    // Her own she does.
    server.send_text(&b, "job:relayscript:own:silent");
    let line = line_of("own", 1);
    assert!(
        line.contains("Karte von Bea") && !line.contains("User card fixture"),
        "{line}"
    );
    server.wait_idle(&b);
    // The user still sees both.
    let open = server.get("/api/approvals").body;
    assert_eq!(open.as_array().unwrap().len(), 2, "{open}");
    // While Bea works for Ava, the cards of her chat with the user are not for passing on.
    let denied = server.post(
        &format!("/api/approvals/{}", card["id"].as_i64().unwrap()),
        serde_json::json!({"decision": "deny"}),
    );
    assert_eq!(denied.status, 200, "{denied:?}");
    server.wait_idle(&a);
    server.send_text(&a, "job:ask:Bea:relayscript:look:silent");
    let line = line_of("look", 2);
    assert!(
        line.starts_with("0|") && !line.contains("Karte von Bea"),
        "{line}"
    );
    server.wait_idle(&b);
}

/// Live test round 2: after a "no" the same call asked again with a second card. The same action
/// is answered for the rest of the turn.
#[test]
fn a_refused_call_asked_again_in_the_same_turn_gets_no_second_card() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.write_control(
        "del.sh",
        "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n\
         r botctl app DELETE /skills/eins\n\
         r botctl app DELETE /skills/eins\n",
    );
    server.send_text(&a, "job:relayscript:del:silent");
    let card = wait_for("the approval card", Duration::from_secs(30), || {
        server.get("/api/approvals").body[0]["id"].as_i64()
    });
    server.post(
        &format!("/api/approvals/{card}"),
        serde_json::json!({"decision": "deny"}),
    );
    let lines: Vec<String> = wait_for("both calls", Duration::from_secs(30), || {
        let out = server.control(&format!("{a}.del"));
        (out.lines().count() >= 2).then(|| out.lines().map(String::from).collect())
    });
    assert!(lines[1].contains("Abgelehnt"), "{lines:?}");
}
