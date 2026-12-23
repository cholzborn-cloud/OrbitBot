#!/usr/bin/env bash
# shellcheck disable=SC2016 # the messages quote `botctl` in Markdown backticks on purpose
# Live test of delegations between Orbis (ADR 14) against a separate TEST instance of
# orbitbotd, never the real one. It plays five scenarios with real models and measures
# duration, lost and duplicate answers and hanging delegations from the server's own data.
#
#   ORBITBOT_TEST_URL=http://127.0.0.1:7421 share/dev/live-delegation.sh once
#   ORBITBOT_TEST_URL=http://127.0.0.1:7421 share/dev/live-delegation.sh loop
#
# ORBITBOT_TEST_PASSWORD is the instance's AUTH_PASSWORD or its login key (DATA_DIR/login.key).
#
# `once` plays every scenario one time. `loop` repeats them until an Orbi reports its
# provider's usage limit ("Limit erreicht"). Results go to $OUT/results.jsonl.
set -euo pipefail

url=${ORBITBOT_TEST_URL:?set ORBITBOT_TEST_URL to the test instance, e.g. http://127.0.0.1:7421}
out=${OUT:-./live-delegation}
harness=${HARNESS:-codex}
effort=${EFFORT:-medium}
settle_secs=${SETTLE_SECS:-900}
mode=${1:-once}
# A typo must not change the Orbis and play a round with real models.
[[ $mode == once || $mode == loop ]] || { echo 'Usage: live-delegation.sh [once|loop]' >&2; exit 2; }
mkdir -p "$out"

if [[ $url == *":7420"* ]]; then
    echo "Refusing to run against port 7420: that is the real OrbitBot." >&2
    exit 1
fi

# As a curl config, so `ps` does not show the password.
login() {
    printf 'user = "orbi:%s"\n' "${ORBITBOT_TEST_PASSWORD:-}"
}

api() {
    local method=$1 path=$2 body=${3-}
    if [[ -n $body ]]; then
        curl -sS --fail-with-body -K <(login) -X "$method" "$url$path" -H 'Content-Type: application/json' --data "$body"
    else
        curl -sS --fail-with-body -K <(login) -X "$method" "$url$path"
    fi
}

# Reads JSON on stdin and prints the result of a Python expression over it as `d`.
jq_py() {
    python3 -c 'import json,sys; d=json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"
}

bot_id() {
    api GET /api/bots | jq_py "next((b['id'] for b in d if b['name']=='$1'), '')"
}

setup() {
    api PUT /api/settings '{"setupDone":true}' > /dev/null
    primary=$(api GET /api/bots | jq_py "next(b['id'] for b in d if b['primary'])")
    api PATCH "/api/bots/$primary" "{\"name\":\"Ava\",\"harness\":\"$harness\",\"effort\":\"$effort\"}" > /dev/null
    for name in Bea Cem; do
        if [[ -z $(bot_id "$name") ]]; then
            api POST /api/bots "{\"name\":\"$name\",\"job\":\"Hilft Ava bei Coding und Recherche\",\"harness\":\"$harness\",\"effort\":\"$effort\"}" > /dev/null
        fi
    done
    a=$(bot_id Ava)
    b=$(bot_id Bea)
    c=$(bot_id Cem)
    settle 600 > /dev/null
}

# Waits until no Orbi works and no delegation is open; prints the seconds it waited.
settle() {
    local limit=$1 start=$SECONDS quiet=0
    while (( SECONDS - start < limit )); do
        local busy open
        busy=$(api GET /api/bots | jq_py "sum(1 for b in d if b.get('working'))")
        open=$(api GET '/api/delegations?limit=1000' | jq_py "sum(1 for x in d if x['status'] in ('queued','running'))")
        if (( busy == 0 && open == 0 )); then
            quiet=$((quiet + 1))
            # Twice in a row: a [task done] turn may be queued between two looks.
            if (( quiet >= 2 )); then
                echo $((SECONDS - start))
                return 0
            fi
        else
            quiet=0
        fi
        sleep 5
    done
    echo -1
}

say_to() {
    api POST "/api/bots/$1/messages" "$(python3 -c 'import json,sys; print(json.dumps({"text": sys.argv[1]}))' "$2")" > /dev/null
}

# Counts from the server's data: delegations, hanging, lost, duplicate, reworded retries.
measure() {
    local scenario=$1 seconds=$2 since=$3
    local bots
    bots=$(api GET /api/bots)
    {
        api GET '/api/delegations?limit=1000'
        echo
        for id in $a $b $c; do api GET "/api/bots/$id/messages?limit=500"; echo; done
        echo "$bots"
    } | python3 -c '
import json, re, sys
lines = [l for l in sys.stdin.read().split("\n") if l.strip()]
delegations = json.loads(lines[0])
messages = [m for l in lines[1:-1] for m in json.loads(l)]
bots = json.loads(lines[-1])
since, scenario, seconds = int(sys.argv[1]), sys.argv[2], int(sys.argv[3])
mine = [x for x in delegations if x["id"] > since]
hanging = [x["id"] for x in mine if x["status"] in ("queued", "running")]
undelivered = [x["id"] for x in mine if x["status"] not in ("queued", "running") and not x["deliveredAt"]]
ids = {m["id"] for m in messages}
missing_turn = [x["id"] for x in mine if x["replyMessageId"] and x["replyMessageId"] not in ids]
turns = {}
for m in messages:
    if m["role"] == "reply":
        found = re.search(r"Übergabe #(\d+)", m["text"])
        if found:
            turns[int(found.group(1))] = turns.get(int(found.group(1)), 0) + 1
duplicate = [i for i, n in turns.items() if n > 1 and i > since] + [x["id"] for x in mine if x["attempts"] > 1]
same = {}
for x in mine:
    same.setdefault((x["fromBot"], x["toBot"], x["turnId"]), []).append(x["id"])
retries = [v for v in same.values() if len(v) > 1]
limit = [m["text"] for m in messages if m["role"] == "bot" and "Limit erreicht" in m["text"]]
result = {
    "scenario": scenario, "seconds": seconds, "delegations": len(mine),
    "statuses": {s: sum(1 for x in mine if x["status"] == s) for s in {x["status"] for x in mine}},
    "hanging": hanging, "lost": undelivered + missing_turn, "duplicate": duplicate,
    "sameTurnSameTarget": retries, "bots": len(bots), "limit": limit[-1:] ,
}
print(json.dumps(result, ensure_ascii=False))
' "$since" "$scenario" "$seconds" | tee -a "$out/results.jsonl"
}

last_delegation() {
    api GET '/api/delegations?limit=1' | jq_py "d[0]['id'] if d else 0"
}

run_scenario() {
    local name=$1 since seconds
    since=$(last_delegation)
    case $name in
        short)
            say_to "$a" 'Frag Bea mit `botctl ask`, was 17 mal 23 ist, und sag mir dann nur die Zahl. Lege keine neuen Orbis an.'
            ;;
        coding)
            say_to "$a" 'Baue in deinem Arbeitsordner ein kleines Python-Modul textstat.py mit count_words(text) und top_words(text, n). Gib mit `botctl ask` das Schreiben der pytest-Tests an Bea und eine kurze README an Cem ab und schick ihnen den Code im Auftrag mit (sie sehen deinen Ordner nicht). Übernimm ihre Ergebnisse, führe die Tests aus und melde mir in einem Satz das Ergebnis. Lege keine neuen Orbis an.'
            ;;
        chain)
            say_to "$a" 'Frag Bea mit `botctl ask`; sie soll mit `botctl ask` Cem fragen, welcher Wochentag heute ist, und dir Cems Antwort geben. Sag mir dann nur den Wochentag. Lege keine neuen Orbis an.'
            ;;
        group)
            local group
            group=$(api GET /api/groups | jq_py "next((g['id'] for g in d if g['name']=='Team'), '')")
            if [[ -z $group ]]; then
                group=$(api POST /api/groups "{\"name\":\"Team\",\"members\":[\"$a\",\"$b\",\"$c\"]}" | jq_py "d['id']")
            fi
            api POST "/api/groups/$group/messages" '{"text":"Ava, frag bitte Bea mit `botctl ask`, was ein Git-Rebase ist, und schreib ihre Antwort in einem Satz hier in die Gruppe."}' > /dev/null
            ;;
        stop)
            say_to "$a" 'Gib Bea mit `botctl ask` diesen Auftrag: Schreibe in deinem Arbeitsordner ein Python-Skript, das die ersten 5000 Primzahlen berechnet, teste es gründlich und erkläre jede Funktion ausführlich. Warte nicht auf ihre Antwort und beende danach deinen Turn. Lege keine neuen Orbis an.'
            # Stop Bea while she works on the delegation.
            local waited=0
            until api GET '/api/delegations?limit=1000' | jq_py "any(x['status']=='running' and x['toBot']=='$b' and x['id']>$since for x in d)" | grep -q True; do
                sleep 3
                waited=$((waited + 3))
                (( waited < 300 )) || break
            done
            sleep 15
            api POST "/api/bots/$b/stop" '{}' > /dev/null
            ;;
    esac
    seconds=$(settle "$settle_secs")
    measure "$name" "$seconds" "$since"
}

limit_reached() {
    for id in $a $b $c; do
        if api GET "/api/bots/$id/messages?limit=50" | jq_py "any(m['role']=='bot' and 'Limit erreicht' in m['text'] for m in d)" | grep -q True; then
            return 0
        fi
    done
    return 1
}

setup
round=0
while :; do
    round=$((round + 1))
    for scenario in short coding chain group stop; do
        echo "== round $round: $scenario" >&2
        run_scenario "$scenario"
        bots=$(api GET /api/bots | jq_py "len(d)")
        if (( bots > 3 )); then
            echo "More than 3 Orbis ($bots): stopping." >&2
            exit 1
        fi
        if limit_reached; then
            echo "Usage limit reached in round $round." >&2
            exit 0
        fi
    done
    [[ $mode == loop ]] || break
done
