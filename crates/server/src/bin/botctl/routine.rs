//! The switches `botctl routine add` and `routine update` share (ADR 39).
use super::{flag, take_switch};
use serde_json::{Value, json};

/// Takes the switches of a routine out of `args` and puts what they say into the request.
pub fn fields(args: &mut Vec<String>, body: &mut Value) -> Result<(), String> {
    let news = take_switch(args, "--only-news");
    let always = take_switch(args, "--always");
    let needed = take_switch(args, "--if-needed");
    match (news, always, needed) {
        (false, false, false) => {}
        (true, false, false) => body["report"] = json!("news"),
        (false, true, false) => body["report"] = json!("always"),
        (false, false, true) => body["report"] = json!("open"),
        _ => return Err("--only-news, --always and --if-needed exclude each other.".into()),
    }
    let own = [
        ("model", "--model"),
        ("harness", "--program"),
        ("effort", "--effort"),
    ];
    let own = own.map(|(key, name)| (key, flag(args, name)));
    if own[0].1.as_deref() == Some("orbi") {
        body["model"] = Value::Null;
    } else {
        for (key, value) in own {
            if let Some(value) = value {
                body["model"][key] = json!(value);
            }
        }
    }
    let script = flag(args, "--check-file");
    match (script, take_switch(args, "--no-check")) {
        (Some(_), true) => return Err("--check-file and --no-check exclude each other.".into()),
        (Some(path), false) => {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            body["check"] = json!(text);
        }
        (None, true) => body["check"] = Value::Null,
        (None, false) => {}
    }
    let none = take_switch(args, "--no-then");
    let mut next = Vec::new();
    while let Some(then) = flag(args, "--then") {
        let (name, brief) = then
            .split_once(':')
            .ok_or("--then needs \"NAME: what to do\".")?;
        next.push(json!({ "botId": name.trim(), "brief": brief.trim() }));
    }
    match (next.is_empty(), none) {
        (false, true) => return Err("--then and --no-then exclude each other.".into()),
        (false, false) => body["next"] = json!(next),
        (true, true) => body["next"] = json!([]),
        (true, false) => {}
    }
    Ok(())
}

/// What `botctl routine check` prints: the server looked with the script, nothing was saved.
pub fn looked(r: &Value) -> String {
    let news = r["news"].as_str().unwrap_or_default();
    let state = r["state"].as_str().unwrap_or_default();
    let found = match (r["error"].as_str(), news) {
        (Some(error), _) => format!(
            "Das Skript hat nicht geklappt: {error}\n{}",
            r["hint"].as_str().unwrap_or_default()
        ),
        (None, "") => "Nichts Neues: Das Skript gab nichts aus. Die Routine bliebe still.".into(),
        (None, news) => format!("Neues gefunden, die Routine würde laufen mit:\n{news}"),
    };
    let kept = if state.is_empty() {
        "Gemerkt: nichts.".to_string()
    } else {
        format!("Gemerkt in $STATE: {state}")
    };
    format!("{found}\n{kept}\nDas war nur eine Probe, gespeichert ist nichts.")
}

/// The answer to a new routine: its id, its next run and what it does, so a wrong switch shows.
pub fn made(r: &Value) -> String {
    let next = r["nextRunAt"]
        .as_i64()
        .map_or_else(|| "keiner".into(), |t| t.to_string());
    let model = match &r["model"] {
        Value::Null => String::new(),
        own => format!(
            " Modell: {}.",
            own["model"]
                .as_str()
                .or(own["harness"].as_str())
                .unwrap_or("?")
        ),
    };
    format!(
        "Routine {} angelegt. Nächster Lauf: {next}. {}{model}",
        r["id"].as_str().unwrap_or("?"),
        match r["reports"].as_str() {
            _ if r["check"].is_object() => {
                "Ihr Skript schaut vorher nach; nur bei Neuem läuft sie. Probier es mit `botctl routine check <id>`."
            }
            Some("always") => "Sie meldet sich nach jedem Lauf.",
            Some("news") => "Sie meldet sich nur, wenn es etwas Neues gibt.",
            _ =>
                "Gibt es nichts zu melden, bleibt sie still. Soll sie jedes Mal schreiben (Erinnerung, Briefing), häng `--always` an: `botctl routine update <id> --always`.",
        }
    )
}
