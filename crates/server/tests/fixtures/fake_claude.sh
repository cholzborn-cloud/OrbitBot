#!/bin/sh
set -u

control=$FAKE_CLAUDE_CONTROL

# `claude auth login|status|logout` with a login folder of its own, as Claude Code does it with
# CLAUDE_SECURESTORAGE_CONFIG_DIR (tests/claude_login.rs): login takes the code and writes the file.
if [ "${1-}" = auth ] && [ -n "${CLAUDE_SECURESTORAGE_CONFIG_DIR-}" ]; then
  login=$CLAUDE_SECURESTORAGE_CONFIG_DIR/.credentials.json
  echo "$2" >> "$control/claude.auth"
  case "$2" in
    login)
      echo "If the browser didn't open, visit: https://claude.ai/oauth/authorize?code=TEST-ONLY"
      printf 'Paste code here if prompted > '
      code=$(head -c 10) # both test codes have ten letters; Enter arrives as a carriage return
      [ "$code" = right-code ] || exit 1
      [ -e "$control/claude.nofile" ] || echo '{"claudeAiOauth":{"accessToken":"SECRET-A","refreshToken":"SECRET-R"}}' > "$login"
      echo "Login successful."
      ;;
    status)
      [ ! -e "$control/claude.unreachable" ] || { echo "Cannot connect to the Docker daemon" >&2; exit 1; }
      [ -e "$login" ] && [ ! -e "$control/claude.revoked" ] || { echo '{"loggedIn":false}'; exit 1; }
      echo '{"loggedIn":true,"authMethod":"claude.ai","email":"konto@example.com","orgName":"Testfirma","planTier":"max_5x"}'
      ;;
    logout) rm -f "$login" ;;
  esac
  exit 0
fi

# `claude -p … /usage`: how the server lets Claude Code renew its login.
case " $* " in
  # Waits while $control/usage.hang exists, fails while $control/usage.fail does.
  *" /usage ")
    echo usage >> "$control/claude.auth"
    while [ -e "$control/usage.hang" ]; do sleep 0.1; done
    [ ! -e "$control/usage.fail" ] || exit 1
    echo "You are using your subscription"
    exit 0
    ;;
esac

# `claude auth status --json`: signed in only while $control/claude.signedin exists.
if [ "${1-} ${2-}" = "auth status" ]; then
  echo call >> "$control/auth.calls"
  if [ -e "$control/claude.signedin" ]; then
    printf '%s\n' '{"loggedIn":true}'
  else
    printf '%s\n' '{"loggedIn":false}'
    exit 1 # as the real one
  fi
  exit 0
fi

# The approval reviewer (tests/approval_modes.rs). $control/review.answer holds "ask" to say no,
# else it allows; while $control/review.hang exists it never answers (its pid is in review.pid).
case "$*" in
  *"You review one action"*)
    for arg; do :; done
    printf '%s\n' "$arg" >> "$control/review.prompt"
    if [ -e "$control/review.hang" ]; then
      printf '%s\n' "$$" > "$control/review.pid"
      exec sleep 60
    fi
    decision=$(cat "$control/review.answer" 2> /dev/null || echo allow)
    printf '{"type":"assistant","message":{"content":[{"type":"text","text":"{\\"decision\\":\\"%s\\"}"}]}}\n' "$decision"
    printf '%s\n' '{"type":"result","is_error":false,"total_cost_usd":0.001,"usage":{"input_tokens":10,"output_tokens":2}}'
    exit 0
    ;;
esac

# The memory summary (tests/memory_summary.rs): the other run with --no-session-persistence.
# Records the model and the prompt, waits while $control/summary.hang exists, answers once
# (fails with an error result while $control/summary.fail exists; while $control/summary.long
# exists, a short text block comes first, then one longer than the server takes).
case " $* " in
  *" --no-session-persistence "*)
    model=
    prev=
    for arg; do
      [ "$prev" = --model ] && model=$arg
      prev=$arg
    done
    printf '%s\n' "$model" > "$control/summary.model"
    printf '%s\n' "$*" > "$control/summary.args"
    # In one step: the shell writes a long prompt in pieces, and a test must not read half of it.
    printf '%s\n' "$arg" > "$control/summary.prompt.new" && mv "$control/summary.prompt.new" "$control/summary.prompt"
    # The memory upkeep (tests/memory_care.rs) is such a run too: its test gives the whole answer line.
    case "$arg" in
      "Du pflegst das Arbeitslog"*|"You tidy the work log"*)
        if [ -e "$control/care.reply" ]; then cat "$control/care.reply"; fi
        printf '%s\n' '{"type":"result","is_error":false,"total_cost_usd":0.001,"usage":{"input_tokens":10,"output_tokens":2}}'
        exit 0
        ;;
    esac
    while [ -e "$control/summary.hang" ]; do sleep 0.1; done
    if [ -e "$control/summary.fail" ]; then
      printf '%s\n' '{"type":"result","is_error":true,"result":"fake summary failure"}'
      exit 1
    fi
    if [ -e "$control/summary.long" ]; then
      printf '%s\n' '{"type":"assistant","message":{"content":[{"type":"text","text":"## Über dich\nfake-summary-cut"}]}}'
      # Streamed, so no shell or awk has to hold the 210 000 characters.
      printf '%s' '{"type":"assistant","message":{"content":[{"type":"text","text":"'
      head -c 210000 /dev/zero | tr '\0' x
      printf '%s\n' '"}]}}'
      printf '%s\n' '{"type":"result","is_error":false,"total_cost_usd":0.001,"usage":{"input_tokens":10,"output_tokens":2}}'
      exit 0
    fi
    printf '%s\n' '{"type":"assistant","message":{"content":[{"type":"text","text":"## Über dich\nfake-summary-claude"}]}}'
    printf '%s\n' '{"type":"result","is_error":false,"total_cost_usd":0.001,"usage":{"input_tokens":10,"output_tokens":2}}'
    exit 0
    ;;
esac

all_args="$*"
prompt=
session_id=
effort=
model=
resumed=new
system=
while [ "$#" -gt 0 ]; do
  case "$1" in
    --session-id | --resume)
      [ "$1" = --resume ] && resumed=resume
      session_id=$2
      shift 2
      ;;
    --append-system-prompt)
      system=$2
      shift 2
      ;;
    --model)
      model=$2
      shift 2
      ;;
    --effort)
      effort=$2
      shift 2
      ;;
    --)
      shift
      prompt=${1-}
      break
      ;;
    *)
      shift
      ;;
  esac
done

# The Orbi's memory file is named in the system prompt: .../bots/<id>/MEMORY.md
memory=$(printf '%s\n' "$system" | sed -n 's/^Deine Datei: //p')
bot_dir=${memory%/MEMORY.md}
bot=${bot_dir##*/}

# The quiet summary of a session (tests/compaction.rs), each step a line in $bot.compacts. Goes on
# only when $control/compact.hang is gone, fails while $control/compact.fail exists; the text is
# in $control/compact.summary.
case "$prompt" in
  "/compact "*)
    printf '%s\n' "$prompt" > "$control/compact.prompt"
    trap 'echo cut >> "$control/$bot.compacts"; exit 143' TERM
    echo "begin $session_id" >> "$control/$bot.compacts"
    while [ -e "$control/compact.hang" ]; do sleep 0.05; done
    if [ -e "$control/compact.fail" ]; then
      printf '%s\n' '{"type":"system","subtype":"status","status":null,"compact_result":"failed","compact_error":"Not enough messages to compact."}'
      printf '%s\n' '{"type":"result","is_error":false,"total_cost_usd":0.5,"usage":{"input_tokens":0,"output_tokens":0}}'
      echo failed >> "$control/$bot.compacts"
      exit 0
    fi
    echo end >> "$control/$bot.compacts"
    printf '%s\n' '{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":130000}}'
    printf '{"type":"user","isSynthetic":true,"message":{"role":"user","content":"%s"}}\n' "$(cat "$control/compact.summary" 2> /dev/null || echo Kurz)"
    printf '%s\n' '{"type":"result","is_error":false,"total_cost_usd":0.5,"usage":{"input_tokens":0,"output_tokens":0},"model_usage_since_last_result":{"m":{"inputTokens":5,"cacheReadInputTokens":129995,"cacheCreationInputTokens":0,"outputTokens":900}}}'
    exit 0
    ;;
esac
echo turn >> "$control/$bot.compacts"
printf '%s\n' "$session_id" >> "$control/$bot.sessions"
printf '%s %s\n' "$resumed" "${model:-none}" >> "$control/$bot.models"
printf '%s\n' "$all_args" | grep -o -- '--effort [a-z]*' >> "$control/$bot.effort"
printf '%s|%s|%s|%s\n' "${ANTHROPIC_API_KEY-}" "${OPENAI_API_KEY-}" "${GEMINI_API_KEY-}" "${CURSOR_API_KEY-}" >> "$control/$bot.keys"
printf '%s|%s\n' "${CLAUDE_CODE_OAUTH_TOKEN-}" "${CLAUDE_SECURESTORAGE_CONFIG_DIR-}" >> "$control/$bot.login"
printf '%s\n---\n' "$prompt" >> "$control/$bot.prompts"
printf '%s\n' "$system" > "$control/$bot.system"

# Claude Code summed up by itself in the middle of this run.
if [ -e "$control/$bot.boundary" ]; then
  rm "$control/$bot.boundary"
  printf '%s\n' '{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","pre_tokens":267000}}'
fi
# How large the session is after this call.
if [ -e "$control/$bot.context" ]; then
  printf '{"type":"assistant","message":{"content":[],"usage":{"input_tokens":3,"cache_read_input_tokens":%s,"output_tokens":0}}}\n' "$(cat "$control/$bot.context")"
fi

text() {
  printf '%s' "$1" > "$control/$bot.last-text"
  printf '{"type":"assistant","message":{"content":[{"type":"text","text":"%s"}]}}\n' "$1"
  # Like Claude Code: the cost of the whole session so far, the tokens of this run.
  runs=$(grep -c -x -e "$session_id" "$control/$bot.sessions")
  printf '{"type":"result","is_error":false,"total_cost_usd":%s,"usage":{"input_tokens":10,"output_tokens":2}}\n' "$(printf '%s' "$runs" | awk '{ print $1 / 1000 }')"
}

# One Claude Code tool call: tool_use NAME JSON-INPUT
tool_use() {
  printf '{"type":"assistant","message":{"content":[{"type":"tool_use","name":"%s","input":%s}]}}\n' "$1" "$2"
}

failed() {
  printf '{"type":"result","is_error":true,"result":"%s"}\n' "$1"
}

# Delegation jobs (tests/delegation.rs). A job is one token without spaces:
#   reply:T  silent  noanswer  say:T  fail:T  hang  sleep:S:JOB
#   failtext:T            T as answer text AND as a failed result (Claude Code does this)
#   limit:S:JOB           a usage limit that lifts in S seconds, then JOB
#   saylimit:SAY:S:JOB    botctl say SAY, then a usage limit that lifts in S seconds, then JOB
#   limitn:N:S:JOB        the same, N limits in a row, then JOB
#   note:GOAL:JOB         write the task note (goal GOAL), then JOB
#   here:T:JOB            botctl say --here T (the asked Orbi's sentence in its own chat; _ is a space,
#                         ~ a colon), record "exit|output" in $bot.heres, then JOB
#   herewith:file|final:T:JOB  the same with --file (a new file) or --final, recorded in $bot.heres
#   ask:ORBI:JOB          ask ORBI to do JOB, record "exit|output" in $bot.asks
#   askkill:ORBI:JOB      the same, but the first botctl is killed after 1 s, then retried
#   askn:N:ORBI           ask ORBI N times in this turn (reply:nI), record each exit
#   sayfile:NAME          write a file NAME and show it with `botctl say --file`
#   asktwice:ORBI:JOB     ask ORBI to do JOB, then ask again in other words; record the second
#   asknew:ORBI:JOB       the same, but the second ask is `botctl ask --new`
#   askpar:ORBI:JOB       ask ORBI to do JOB twice at once in other words; record both
#   asksame:ORBI:JOB      ask ORBI to do JOB twice at once in the same words; record both
#   saythen:SAY:FINAL     botctl say SAY, then end the turn with the text FINAL (_ is a space)
#   asksay:SAY:ORBI:JOB   ask with `--say SAY` (underscores are spaces), record like ask
#   asksay2:SAY:SAY2:ORBI:JOB  the same ask twice with two sentences (the second is a retry)
#   asknowait:ORBI:JOB    ask with `--no-wait`, record like ask
#   askquiet:SAY:ORBI:JOB ask with `--no-wait --say SAY`, then end without a text
#   fanfin:ORBI[:+ORBI2]:TEXT  ask ORBI with `--no-wait` (it answers after 3 s), ORBI2 the usual way, then `say --final TEXT`
#                         twice, each recorded in $bot.says
# Missions (tests/missions.rs). Titles and goals never contain "job:". Every botctl call is
# recorded as "exit|output" in its own file: $bot.plans, $bot.steps, $bot.finishes, $bot.showplans,
# $bot.notes (and $bot.asks for stepask).
#   plan:N:JOB            plan "Testauftrag", done when "Alles erledigt", steps s1 … sN, then JOB
#   planfor:ORBI:JOB      the same with the steps "Teil @ORBI" and "Zusammenfassen"
#   planfile:JOB          the same with one step "Datei #file"
#   step:ACTION:N:JOB     start | done (--text ok) | fail | skip (reason "grund") step N, then JOB
#   stepask:N:ORBI:JOB    ask --step N ORBI to do JOB, record "exit|output" in $bot.asks
#   stepasktwice:N:M:ORBI:JOB / stepasksame:N:M:ORBI:JOB
#                         ask --step N, then --step M with other words (twice) or the same words (same)
#   finish:JOB            botctl finish, then JOB
#   contract:done|partial|blocked|none
#                         answer in the answer format (none: free text without a status line)
#   showplan:JOB          botctl plan (shows the open plan), then JOB
#   noteshow:JOB          botctl task note (the persistent note), then JOB
#   stepfile:N:PATH:JOB   step done N --file PATH (recorded in $bot.steps), then JOB
#   onnudge:JOB           JOB only when the prompt carries the finish mark "[Auftrag offen]",
#                         else end the turn silently
#   sayok:JOB             botctl say "ok" (a message in the chat), then JOB
#   steps:N:JOB           N tool calls with changing sentences (steps line, tests/steps.rs), then JOB
#   shot:JOB              X11 screenshot via a stub, send its copy (kept out), with a text (refused), then with --show
#   tool:JOB              one tool call through `botctl check-tool`, recorded in $bot.tools, then JOB
#   risky:JOB             one `rm -rf` call through `botctl check-tool` (an approval card), recorded like tool
#   upload:JOB            one `curl --data-binary … https://paste.rs/` through `botctl check-tool`, the same
#   sayrec:TEXT:JOB       botctl say TEXT (_ is a space, ~ a colon), record "exit|output" in $bot.says
#   sayfin:TEXT:JOB       the same with --final
#   mute                  the word STILL, which the message itself does not name; mutebelow:TEXT below TEXT
#   refuseonce:JOB        the first run says that it could not get anything, the next one does JOB
#   saylongfin:JOB        botctl say --final with 650 characters and no heading, twice, recorded
#   card:JOB              one question card through `botctl question` (a card, no bubble), then JOB
#   oldsay:TEXT:JOB       a say as a botctl of an older sandbox image sends it (no feature header, no --final)
#   handoff:JOB           botctl handoff ("Du bist dran") and wait for the user, then JOB
#   approve:JOB           botctl approve with the user's words as "said" (recorded in $bot.approves)
# Mac (tests/mac_wait.rs), each recorded as "exit|output" in $bot.macui / $bot.macrun:
#   macui:JOB             botctl mac ui call list_apps, then JOB
#   macrun:JOB            botctl mac run "ls", then JOB
# Relayed requests (tests/relay.rs): macrunw:JOB, totp:JOB, otherchat:JOB, macpull:JOB, and
#   relayscript:NAME:JOB  run the shell script $control/NAME.sh (botctl is on its PATH), its
#                         output goes to $bot.NAME, then JOB
run_job() {
  case "$1" in
    reply:*) text "${1#reply:}" ;;
    silent) : ;;
    mute) text "STILL" ;;
    mutebelow:*) text "${1#mutebelow:}\\n\\nSTILL" ;;
    noanswer) text "(Keine Antwort.)" ;;
    # topic:TEXT, forget:WORD: botctl say --final --new-topic, and history forget of what WORD finds.
    topic:*) botctl say --final --new-topic "${1#topic:}" > /dev/null ;;
    forget:*)
      # Every message ("(id 12)") and every note ("Notiz n3").
      ids=$(botctl history --search "${1#forget:}" | sed -n -e 's/.*Notiz \(n[0-9]*\):.*/\1/p' -e 's/.*(id \([0-9][0-9]*\)).*/\1/p')
      # shellcheck disable=SC2086
      botctl history forget $ids > "$control/forget.out" 2>&1
      text vergessen
      ;;
    find:*)
      botctl history --search "${1#find:}" > "$control/$bot.found" 2>&1
      text gefunden
      ;;
    say:*)
      botctl say "${1#say:}" > /dev/null
      ;;
    handoff:*)
      botctl handoff "Bitte anmelden" > /dev/null 2>&1
      run_job "${1#handoff:}"
      ;;
    saythen:*)
      rest=${1#saythen:}
      botctl say "$(printf '%s' "${rest%%:*}" | tr '_' ' ')" > /dev/null
      text "$(printf '%s' "${rest#*:}" | tr '_' ' ')"
      ;;
    here:*)
      rest=${1#here:}
      body=$(printf '%s' "${rest%%:*}" | tr '_~' ' :')
      out=$(botctl say --here "$body" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.heres"
      run_job "${rest#*:}"
      ;;
    herewith:*)
      rest=${1#herewith:}
      with=${rest%%:*}
      rest=${rest#*:}
      body=$(printf '%s' "${rest%%:*}" | tr '_~' ' :')
      if [ "$with" = file ]; then
        dir=$(mktemp -d)
        printf 'fake-bytes-here' > "$dir/beleg.txt"
        out=$(botctl say --here --file "$dir/beleg.txt" "$body" 2>&1)
      else
        out=$(botctl say --here --final "$body" 2>&1)
      fi
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.heres"
      run_job "${rest#*:}"
      ;;
    fail:*) failed "${1#fail:}" ;;
    failtext:*)
      printf '{"type":"assistant","message":{"content":[{"type":"text","text":"%s"}]}}\n' "${1#failtext:}"
      failed "${1#failtext:}"
      ;;
    note:*)
      rest=${1#note:}
      botctl task note --goal "${rest%%:*}" --done "-" --next "weiter" > /dev/null
      run_job "${rest#*:}"
      ;;
    limit:*)
      rest=${1#limit:}
      if [ ! -e "$control/$bot.limited" ]; then
        : > "$control/$bot.limited"
        failed "Claude AI usage limit reached|$(($(date +%s) + ${rest%%:*}))"
      else
        run_job "${rest#*:}"
      fi
      ;;
    saylimit:*)
      rest=${1#saylimit:}
      if [ ! -e "$control/$bot.limited" ]; then botctl say "${rest%%:*}" > /dev/null; fi
      run_job "limit:${rest#*:}"
      ;;
    limitn:*)
      rest=${1#limitn:}
      limits=${rest%%:*}
      rest=${rest#*:}
      seen=$(cat "$control/$bot.limitn" 2> /dev/null || echo 0)
      if [ "$seen" -lt "$limits" ]; then
        echo $((seen + 1)) > "$control/$bot.limitn"
        failed "Claude AI usage limit reached|$(($(date +%s) + ${rest%%:*}))"
      else
        run_job "${rest#*:}"
      fi
      ;;
    hangonce)
      # An order that goes on after a restart: the second run ends.
      if [ -e "$control/$bot.hang" ]; then text "went-on-$bot"; else run_job hang; fi
      ;;
    hang)
      printf '%s\n' "$$" > "$control/$bot.hang"
      trap 'exit 0' TERM INT
      while :; do
        sleep 1 &
        wait $! || true
      done
      ;;
    sleep:*)
      rest=${1#sleep:}
      sleep "${rest%%:*}"
      run_job "${rest#*:}"
      ;;
    ask:*)
      rest=${1#ask:}
      out=$(botctl ask "${rest%%:*}" "job:${rest#*:}" 2>&1)
      code=$?
      # One write per line, so a reader never sees a half line.
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    asksay:*)
      rest=${1#asksay:}
      say=$(printf '%s' "${rest%%:*}" | tr '_' ' ')
      rest=${rest#*:}
      out=$(botctl ask --say "$say" "${rest%%:*}" "job:${rest#*:}" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    askquiet:*)
      rest=${1#askquiet:}
      say=$(printf '%s' "${rest%%:*}" | tr '_' ' ')
      rest=${rest#*:}
      botctl ask --no-wait --say "$say" "${rest%%:*}" "job:${rest#*:}" > /dev/null 2>&1
      run_job silent
      ;;
    asktell:*)
      # asktell:SAY:NAME:TEXT:JOB: asks without waiting and ends the turn with TEXT.
      rest=${1#asktell:}
      say=$(printf '%s' "${rest%%:*}" | tr '_' ' ')
      rest=${rest#*:}
      name=${rest%%:*}
      rest=${rest#*:}
      botctl ask --no-wait --say "$say" "$name" "job:${rest#*:}" > /dev/null 2>&1
      text "$(printf '%s' "${rest%%:*}" | tr '_' ' ')"
      ;;
    asknowait:*)
      rest=${1#asknowait:}
      out=$(botctl ask --no-wait "${rest%%:*}" "job:${rest#*:}" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    askhang:*)
      # askhang:NAME:JOB: asks without waiting, then keeps its turn open until it is stopped.
      rest=${1#askhang:}
      out=$(botctl ask --no-wait "${rest%%:*}" "job:${rest#*:}" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      run_job hang
      ;;
    asknewt:*)
      # asknewt:NAME:JOB: `botctl ask --new`.
      rest=${1#asknewt:}
      out=$(botctl ask --new "${rest%%:*}" "job:${rest#*:}" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    sayask:* | filesayask:*)
      # sayask:TEXT:NAME:JOB: sends TEXT, asks without waiting and ends its turn.
      # filesayask: the same with a file beside TEXT.
      rest=${1#*:}
      body=$(printf '%s' "${rest%%:*}" | tr '_' ' ')
      rest=${rest#*:}
      case "$1" in
        filesayask:*)
          dir=$(mktemp -d)
          printf 'fake-bytes-here' > "$dir/beleg.txt"
          botctl say --file "$dir/beleg.txt" "$body" > /dev/null
          ;;
        *) botctl say "$body" > /dev/null ;;
      esac
      botctl ask --no-wait "${rest%%:*}" "job:${rest#*:}" > /dev/null 2>&1
      text "asked-on"
      ;;
    nomodel:*)
      # nomodel:MODEL:JOB: a run with MODEL fails as if the provider no longer had it, else JOB.
      rest=${1#nomodel:}
      if [ "$model" = "${rest%%:*}" ]; then
        failed "The model ${rest%%:*} does not exist"
      else
        run_job "${rest#*:}"
      fi
      ;;
    quietonce:*)
      # The first run says nothing; run again, JOB.
      if [ ! -e "$control/$bot.quiet" ]; then
        : > "$control/$bot.quiet"
      else
        run_job "${1#quietonce:}"
      fi
      ;;
    refuseonce:*)
      # The first run only says that it could not get anything; run again, JOB.
      if [ ! -e "$control/$bot.refused" ]; then
        : > "$control/$bot.refused"
        botctl say --final "Ich konnte in diesem Lauf nichts abrufen." > /dev/null
      else
        run_job "${1#refuseonce:}"
      fi
      ;;
    failonce:*)
      # The turn fails once; run again, JOB.
      if [ ! -e "$control/$bot.failed" ]; then
        : > "$control/$bot.failed"
        failed "boom"
      else
        run_job "${1#failonce:}"
      fi
      ;;
    fanfin:*)
      rest=${1#fanfin:}
      botctl ask --no-wait "${rest%%:*}" "job:sleep:3:reply:spaeter" > /dev/null 2>&1
      rest=${rest#*:}
      # An optional second Orbi is asked the usual way (it answers at once), like a real fan-out.
      case "$rest" in
        +*) second=${rest%%:*}; botctl ask "${second#+}" "job:reply:sofort" > /dev/null 2>&1; rest=${rest#*:} ;;
      esac
      body=$(printf '%s' "$rest" | tr '_' ' ')
      for _ in 1 2; do
        out=$(botctl say --final "$body" 2>&1)
        printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.says"
      done
      text "fanned"
      ;;
    asksay2:*)
      rest=${1#asksay2:}
      say=$(printf '%s' "${rest%%:*}" | tr '_' ' ')
      rest=${rest#*:}
      say2=$(printf '%s' "${rest%%:*}" | tr '_' ' ')
      rest=${rest#*:}
      botctl ask --say "$say" "${rest%%:*}" "job:${rest#*:}" > /dev/null 2>&1
      out=$(botctl ask --say "$say2" "${rest%%:*}" "job:${rest#*:}" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    askkill:*)
      rest=${1#askkill:}
      botctl ask "${rest%%:*}" "job:${rest#*:}" > /dev/null 2>&1 &
      pid=$!
      sleep 1
      kill "$pid" 2> /dev/null
      wait "$pid" 2> /dev/null
      out=$(botctl ask "${rest%%:*}" "job:${rest#*:}" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$out" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    asktwice:* | asknew:*)
      rest=${1#*:}
      new=""
      case "$1" in asknew:*) new="--new" ;; esac
      botctl ask "${rest%%:*}" "job:${rest#*:}" > /dev/null 2>&1
      out=$(botctl ask $new "${rest%%:*}" "job:${rest#*:}:other-words" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    askpar:* | asksame:*)
      rest=${1#*:}
      second=":other-words"
      case "$1" in asksame:*) second="" ;; esac
      for words in "" "$second"; do
        (
          out=$(botctl ask "${rest%%:*}" "job:${rest#*:}$words" 2>&1)
          printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
        ) &
      done
      wait
      text "asked-par"
      ;;
    plan:* | planfor:* | planfile:*)
      kind=${1%%:*}
      rest=${1#*:}
      case "$kind" in
        plan)
          n=${rest%%:*}
          rest=${rest#*:}
          i=1
          set --
          while [ "$i" -le "$n" ]; do
            set -- "$@" --step "s$i"
            i=$((i + 1))
          done
          ;;
        planfor)
          orbi=${rest%%:*}
          rest=${rest#*:}
          set -- --step "Teil @$orbi" --step "Zusammenfassen"
          ;;
        planfile) set -- --step "Datei #file" ;;
      esac
      out=$(botctl plan "Testauftrag" --done-when "Alles erledigt" "$@" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.plans"
      run_job "$rest"
      ;;
    step:*)
      rest=${1#step:}
      action=${rest%%:*}
      rest=${rest#*:}
      n=${rest%%:*}
      rest=${rest#*:}
      case "$action" in
        done) out=$(botctl step done "$n" --text ok 2>&1) ;;
        start) out=$(botctl step start "$n" 2>&1) ;;
        *) out=$(botctl step "$action" "$n" grund 2>&1) ;;
      esac
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.steps"
      run_job "$rest"
      ;;
    stepask:*)
      rest=${1#stepask:}
      n=${rest%%:*}
      rest=${rest#*:}
      out=$(botctl ask --step "$n" "${rest%%:*}" "job:${rest#*:}" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    stepasktwice:* | stepasksame:*)
      # ask --step N, then ask --step M (reworded for stepasktwice, the same text for stepasksame)
      rest=${1#*:}
      words=":other-words"
      case "$1" in stepasksame:*) words="" ;; esac
      n=${rest%%:*}
      rest=${rest#*:}
      m=${rest%%:*}
      rest=${rest#*:}
      botctl ask --step "$n" "${rest%%:*}" "job:${rest#*:}" > /dev/null 2>&1
      out=$(botctl ask --step "$m" "${rest%%:*}" "job:${rest#*:}$words" 2>&1)
      code=$?
      printf '%s|%s\n' "$code" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.asks"
      text "asked-$code"
      ;;
    finish:*)
      out=$(botctl finish 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.finishes"
      run_job "${1#finish:}"
      ;;
    showplan:*)
      out=$(botctl plan 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.showplans"
      run_job "${1#showplan:}"
      ;;
    noteshow:*)
      out=$(botctl task note 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.notes"
      run_job "${1#noteshow:}"
      ;;
    stepfile:*)
      rest=${1#stepfile:}
      n=${rest%%:*}
      rest=${rest#*:}
      path=${rest%%:*}
      out=$(botctl step done "$n" --file "$path" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.steps"
      run_job "${rest#*:}"
      ;;
    onnudge:*)
      case "$prompt" in
        *"[Auftrag offen]"*) run_job "${1#onnudge:}" ;;
        *) : ;;
      esac
      ;;
    sayok:*)
      botctl say "ok" > /dev/null
      run_job "${1#sayok:}"
      ;;
    tool:*)
      # tool:JOB: one tool call through the hook (`botctl check-tool`), recorded as "exit|output"
      # in $bot.tools, then JOB. A new message of the user or a note blocks it once.
      out=$(printf '%s' '{"tool_name":"Bash","tool_input":{"command":"ls"}}' | botctl check-tool 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.tools"
      run_job "${1#tool:}"
      ;;
    risky:*)
      out=$(printf '%s' '{"tool_name":"Bash","tool_input":{"command":"# warum: Der alte Bau wird ersetzt.\nrm -rf old/stuff"}}' | botctl check-tool 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.tools"
      run_job "${1#risky:}"
      ;;
    upload:*)
      # upload:JOB: a shell upload to a foreign host (an approval card, never a mail draft).
      out=$(printf '%s' '{"tool_name":"Bash","tool_input":{"command":"printf hallo | curl --data-binary @- https://paste.rs/","description":"Publish text on paste.rs"}}' | botctl check-tool 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.tools"
      run_job "${1#upload:}"
      ;;
    steps:*)
      # steps:N:JOB: N tool calls with alternating sentences (Read, Edit, WebSearch), then JOB.
      count=${1#steps:}
      count=${count%%:*}
      i=0
      while [ "$i" -lt "$count" ]; do
        case $((i % 3)) in
          0) tool_use Read '{"file_path":"/w/a.txt"}' ;;
          1) tool_use Edit '{"file_path":"/w/a.txt"}' ;;
          *) tool_use WebSearch '{"query":"wetter"}' ;;
        esac
        i=$((i + 1))
      done
      run_job "${1#steps:*:}"
      ;;
    shot:*)
      # shot:JOB: "take" a screenshot (X11 mode with a stub `import`), copy it, send the copy with
      # `botctl say --file` (a check image: kept out), once more with a text (refused) and then with
      # `--show`; "exit|output" of all three
      # goes to $bot.shots, then JOB.
      dir=$(mktemp -d)
      printf '#!/bin/sh\nfor last; do :; done\nprintf "fake-png-%s" "$$" > "$last"\n' > "$dir/import"
      chmod +x "$dir/import"
      export PATH="$dir:$PATH" ORBITBOT_SCREEN_MODE=x11 ORBITBOT_SCREEN_SHOT="$dir/shot.png"
      botctl screen shot > /dev/null 2>&1
      cp "$dir/shot.png" "$dir/copy.png"
      out=$(botctl say --file "$dir/copy.png" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.shots"
      out=$(botctl say --file "$dir/copy.png" "Das Ergebnis ist da" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.shots"
      out=$(botctl say --show --file "$dir/copy.png" "Das Ergebnis ist da" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.shots"
      run_job "${1#shot:}"
      ;;
    sayrec:* | sayfin:*)
      # sayrec:TEXT:JOB / sayfin:TEXT:JOB: botctl say [--final] TEXT (underscores are spaces, "~" is a
      # colon), record "exit|output" in $bot.says, then JOB.
      kind=${1%%:*}
      rest=${1#*:}
      body=$(printf '%s' "${rest%%:*}" | tr '_~' ' :')
      if [ "$kind" = sayfin ]; then
        out=$(botctl say --final "$body" 2>&1)
      else
        out=$(botctl say "$body" 2>&1)
      fi
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.says"
      run_job "${rest#*:}"
      ;;
    card:*)
      botctl question '{"question":"Welche?","options":["A","B"]}' > /dev/null 2>&1
      run_job "${1#card:}"
      ;;
    oldsay:*)
      # oldsay:TEXT:JOB: what a `botctl` of an older sandbox image sends: a say without the feature
      # header (and without `--final`), recorded like `sayrec`.
      rest=${1#*:}
      body=$(printf '%s' "${rest%%:*}" | tr '_~' ' :')
      out=$(curl -s -X POST -H 'Content-Type: application/json' -H "Authorization: Bearer $ORBITBOT_TOKEN" -d "{\"text\":\"$body\"}" "$ORBITBOT_URL/api/orbi/say")
      printf '0|%s\n' "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.says"
      run_job "${rest#*:}"
      ;;
    saylongfin:*)
      # saylongfin:JOB: the same 650 character text with --final twice (no heading), recorded.
      long=$(printf 'wort %.0s' $(seq 1 130))
      for round in 1 2; do
        out=$(botctl say --final "$long" 2>&1)
        printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.says"
      done
      run_job "${1#saylongfin:}"
      ;;
    approve:*)
      out=$(botctl approve --reason veroeffentlichen --said "Ja, kauf die Domain" "Nudge fixture" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.approves"
      run_job "${1#approve:}"
      ;;
    macui:*)
      out=$(botctl mac ui call list_apps 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.macui"
      run_job "${1#macui:}"
      ;;
    macrun:*)
      out=$(botctl mac run "ls" 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.macrun"
      run_job "${1#macrun:}"
      ;;
    macrunw:*)
      # macrunw:JOB: `botctl mac run` three times (the second after the file relay.go appears),
      # each recorded in $bot.macrun (tests/relay.rs), then JOB.
      for step in 1 2 3; do
        if [ "$step" = 2 ]; then
          while [ ! -e "$control/relay.go" ]; do sleep 0.2; done
        fi
        out=$(botctl mac run "ls" 2>&1)
        printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.macrun"
      done
      run_job "${1#macrunw:}"
      ;;
    totp:*)
      out=$(botctl secret totp bank 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.totp"
      run_job "${1#totp:}"
      ;;
    otherchat:*)
      out=$(botctl history --chat Fremd 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.otherchat"
      run_job "${1#otherchat:}"
      ;;
    relayscript:*)
      rest=${1#relayscript:}
      name=${rest%%:*}
      out=$(control="$control" bot="$bot" sh "$control/$name.sh" 2>&1)
      printf '%s\n' "$out" >> "$control/$bot.$name"
      run_job "${rest#*:}"
      ;;
    macpull:*)
      out=$(botctl mac pull "~/Geheim/kontostand.xlsx" /tmp 2>&1)
      printf '%s|%s\n' "$?" "$(printf '%s' "$out" | tr '\n' ' ')" >> "$control/$bot.macpull"
      run_job "${1#macpull:}"
      ;;
    contract:done) text 'Status: fertig\nErgebnis: Das Postfach ist geprüft.\nBelege: https://example.com/beleg' ;;
    contract:partial) text 'Status: teilweise\nErgebnis: Die Hälfte ist geprüft.' ;;
    contract:blocked) text 'Status: blockiert\nErgebnis: Nichts erreicht.\nWas fehlt: Zugang zum Postfach' ;;
    contract:none) text 'Ich habe mich umgesehen und etwas gefunden.' ;;
    sayfile:*)
      # sayfile:NAME: writes NAME in a temporary folder and shows it with `botctl say --file`.
      dir=$(mktemp -d)
      printf 'fake-bytes-%s' "${1#sayfile:}" > "$dir/${1#sayfile:}"
      out=$(botctl say --file "$dir/${1#sayfile:}" "Hier ist die Datei." 2>&1)
      printf '%s|%s\n' "$?" "$out" >> "$control/$bot.sayfile"
      text "sayfile-done"
      ;;
    askn:*)
      rest=${1#askn:}
      i=1
      while [ "$i" -le "${rest%%:*}" ]; do
        botctl ask "${rest#*:}" "job:reply:n$i" > /dev/null 2>&1
        printf '%s\n' "$?" >> "$control/$bot.askn"
        i=$((i + 1))
      done
      text "askn-done"
      ;;
    *) text "job-unknown" ;;
  esac
}

# tests/api.rs: a program that is not signed in fails the greeting like Claude Code does.
if [ -e "$control/logged-out" ]; then
  case "$prompt" in
    *"[first run]"*)
      printf '%s\n' 'Not logged in · Please run /login' >&2
      printf '%s\n' '{"type":"result","is_error":true,"result":"Not logged in · Please run /login"}'
      exit 1
      ;;
  esac
fi

# tests/regressions_errors.rs: the settings of the organization have not arrived yet, N times.
if [ -s "$control/not-ready" ]; then
  left=$(cat "$control/not-ready")
  if [ "$left" -gt 0 ]; then
    printf '%s' "$((left - 1))" > "$control/not-ready"
    printf '%s\n' "Claude Code is still loading your organization's settings. Your organization requires them before a session can start; try again in a moment." >&2
    exit 1
  fi
fi

# What the user stopped is only quoted: nothing of it is a job.
heard_text=$prompt
case "$prompt" in
  "[group]"*"(gestoppt, keine neue Freigabe):"*)
    heard_text=$(printf '%s\n' "$prompt" | sed '/(gestoppt, keine neue Freigabe):$/,/^$/{/^„/d;}')
    ;;
esac
case "$heard_text" in
  # Another member said the same before: it stays with it.
  *"Noch nicht gesendet: Auf "*)
    if [ -e "$control/job-silent" ]; then text "STILL"; else text "$(cat "$control/$bot.last-text")"; fi
    ;;
  # The user answered the question card of this member, by tapping or typing (tests/groups.rs).
  "[group]"*"Antwort auf deine Fragekarte:"*) text "group-picked-$bot" ;;
  "[group]"*"Deine Fragekarte "*" ging mit der neuesten Nachricht zu"*) text "group-typed-$bot" ;;
  # The turn left a message of the user without anything in the chat (tests/unanswered.rs):
  # recorded, then $control/ask.sh runs if there, then an answer unless $control/ask-silent.
  *"Noch keine Antwort im Chat:"*)
    printf '%s\n---\n' "$prompt" >> "$control/$bot.ask"
    [ ! -e "$control/ask.sh" ] || sh "$control/ask.sh" >> "$control/$bot.askrun" 2>&1
    [ -e "$control/ask-silent" ] || text "Alles klar."
    ;;
  # Only an announcement stands below the message: that was all, unless $control/ask-result.
  *"Noch kein Ergebnis im Chat:"*)
    printf '%s\n---\n' "$prompt" >> "$control/$bot.ask"
    if [ -e "$control/ask-silent" ]; then :
    elif [ -e "$control/ask-result" ]; then text "Hier ist das Ergebnis."
    else text "STILL"; fi
    ;;
  # The user wrote and only got the word for silence.
  *"„STILL“ gilt hier nicht"*)
    printf '%s\n---\n' "$prompt" >> "$control/$bot.mute"
    if [ -e "$control/mute-again" ]; then text "STILL"; else text "Alles klar."; fi
    ;;
  # The turn contract's reminders (tests/contract.rs): recorded, then the Orbi stays quiet.
  *"das eine Karte zeigt, und du hast keine"* | *"betrifft den Mac des Nutzers"*)
    printf '%s\n---\n' "$prompt" >> "$control/$bot.contract"
    ;;
  # The quiet text check of the say gate: recorded, then the Orbi stays quiet.
  *"Dein letzter Text im Chat klingt"*)
    printf '%s\n---\n' "$prompt" >> "$control/$bot.textcheck"
    ;;
  *"[task done]"*)
    printf '%s\n---\n' "$prompt" >> "$control/$bot.taskdone"
    # One-off switches of the first [task done] turn: a usage limit of 2 s, or it hangs.
    if rm "$control/taskdone-limit" 2> /dev/null; then
      failed "Claude AI usage limit reached|$(($(date +%s) + 2))"
      exit 0
    fi
    if rm "$control/taskdone-hang" 2> /dev/null; then run_job hang; fi
    # The first [task done] turn hands the next step on.
    if [ -e "$control/taskdone-job.$bot" ]; then
      next=$(cat "$control/taskdone-job.$bot")
      rm "$control/taskdone-job.$bot"
      run_job "$next"
      exit 0
    fi
    if [ -e "$control/taskdone-fail.$bot" ]; then failed "boom"; exit 0; fi
    # What this Orbi's [task done] turns say or end with.
    if [ -e "$control/taskdone-saytext.$bot" ]; then botctl say "$(cat "$control/taskdone-saytext.$bot")" > /dev/null; fi
    if [ -e "$control/taskdone-text.$bot" ]; then text "$(cat "$control/taskdone-text.$bot")"; fi
    if [ -e "$control/taskdone-sayfinal.$bot" ]; then botctl say --final "$(cat "$control/taskdone-sayfinal.$bot")" > /dev/null 2>&1; fi
    if [ -e "$control/taskdone-say" ]; then botctl say "taskdone-$bot" > /dev/null; fi
    if [ -e "$control/taskdone-sayrec" ]; then run_job "sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:silent"; fi
    ;;
  *job:*)
    # A stopped order quoted after a stop is not asked for again: its job does not run.
    # A finish reminder quotes the order, job and all, so this program does the job again.
    # With `nudge-quiet` it only records the reminder.
    quiet=""
    case "$prompt" in *"[Auftrag offen] Dein"*) [ -e "$control/nudge-quiet" ] && quiet=1 ;; esac
    if [ -n "$quiet" ]; then
      printf '%s\n---\n' "$prompt" >> "$control/$bot.nudges"
    else
      # The order another Orbi still works on is only quoted, too (`askhang`).
      run_job "$(printf '%s\n' "$prompt" | sed -e '/(gestoppt, keine neue Freigabe):$/,/^$/{/^„/d;}' -e '/^„job:askhang:/d' | sed -n 's/^.*job:\([^ ]*\).*$/\1/p' | tail -n 1)"
    fi
    ;;
  "[group]"*"</earlier_history>"*group-approve*)
    botctl approve --reason veroeffentlichen "Group approval fixture" > "$control/group-approve.out" 2>&1
    text "group-approved-$bot"
    ;;
  # Everyone of a routine: hangs while $control/pause-hang.$bot exists, or names another member once.
  "[group]"*"</earlier_history>"*group-pause*)
    if rm "$control/pause-hang.$bot" 2> /dev/null; then run_job hang; fi
    if [ -e "$control/pause-names.$bot" ]; then
      said=$(cat "$control/pause-names.$bot"); rm "$control/pause-names.$bot"; text "$said"
    else text "da-$bot"; fi
    ;;
  "[group]"*"</earlier_history>"*group-then*)
    # An announcement with `botctl say`, the result only as the closing text. The newest job first:
    # the older ones stand in the history.
    case "$prompt" in
      *group-then-same*) botctl say "Der Zug fährt um 9:14 Uhr." > /dev/null; text "Der Zug fährt um 9:14 Uhr." ;;
      *group-then-final*) botctl say "Ich schau nach." > /dev/null; botctl say --final "Der Zug fährt um 9:14 Uhr." > /dev/null; text "Ich habe die Abfahrt geschickt." ;;
      *) botctl say "Ich schau nach." > /dev/null; text "Der Zug fährt um 9:14 Uhr." ;;
    esac
    ;;
  "[group]"*"Niemand hat auf diese Nachricht"*group-mute*)
    printf '%s\n' "$bot" >> "$control/group.musts"
    if [ -e "$control/group-mute-tail" ]; then text 'Der Zug fährt um 9:14 Uhr.\n\nSTILL'; else text "STILL"; fi
    ;;
  "[group]"*group-mute*) text "STILL" ;;
  "[group]"*"Niemand hat auf diese Nachricht"*group-tail*) text "noch einmal gefragt" ;;
  "[group]"*group-tail*) text 'Der Zug fährt um 9:14 Uhr.\n\nSTILL' ;;
  "[group]"*"Niemand hat auf diese Nachricht"*)
    if [ -e "$control/group-must-silent" ]; then text "STILL"; else text "group-must-$bot"; fi
    ;;
  "[group]"*"geht an alle"*"</earlier_history>"*group-nobody*)
    text "Dafür bin ich nicht zuständig."
    ;;
  "[group]"*"geht an alle"*"</earlier_history>"*group-one*)
    if [ -e "$control/group-one.$bot" ]; then text "group-one-answer"; else botctl say STILL > /dev/null; text "STILL"; fi
    ;;
  "[group]"*"</earlier_history>"*group-history*)
    botctl history > "$control/group-history.here" 2>&1
    botctl history --chat direct > "$control/group-history.direct" 2>&1
    botctl history --chat Fremd > "$control/group-history.other" 2>&1
    botctl task note --goal "aus der Gruppe" > /dev/null 2>&1
    text group-history-done
    ;;
  *direct-history*)
    botctl history > "$control/direct-history.here" 2>&1
    botctl history --chat Team > "$control/direct-history.team" 2>&1
    text direct-history-done
    ;;
  "[group]"*"</earlier_history>"*group-question*)
    botctl say "Für den Flyer fehlt mir noch die Farbe." > /dev/null
    botctl question '{"title":"Welche Farbe?","options":["Blau","Grün"]}' > "$control/group-question.out" 2>&1
    text "Ich habe gefragt."
    ;;
  "[group]"*"</earlier_history>"*group-draft*)
    botctl draft --channel email --to "a@example.com" --subject "Test" "Hallo" > "$control/group-draft.out" 2>&1
    text "Der Entwurf liegt in meinem Einzelchat."
    ;;
  "[group]"*"</earlier_history>"*group-label*) text "[Worker]: Ich bin dafür." ;;
  "[group]"*"</earlier_history>"*group-file*)
    echo "Plan für Samstag" > "$PWD/plan.txt"
    botctl say --final --file "$PWD/plan.txt" "Der Plan." > "$control/group-file.out" 2>&1
    text "STILL"
    ;;
  "[group]"*"</earlier_history>"*group-slow*)
    sleep 2
    text "group-slow-$bot"
    ;;
  "[group]"*"Auch angesprochen"*"</earlier_history>"*)
    if [ -e "$control/group-wait.$bot" ]; then text "STILL"; else text "group-part-$bot"; fi
    ;;
  "[group]"*"auf die anderen gewartet"*)
    text "group-due-$bot"
    ;;
  "[group]"*"direkt angesprochen"*"</earlier_history>"*group-ask*)
    text "@Helper was meinst du?"
    ;;
  "[group]"*"direkt angesprochen"*)
    text "group-answer-$bot"
    ;;
  "[group]"*"mit @ angesprochen"*)
    text "group-asked-$bot"
    ;;
  "[group]"*"Gruppe ist neu, du koordinierst"*)
    text "group-hello-lead-$bot"
    ;;
  "[group]"*"Gruppe ist neu."*)
    text "group-hello-$bot @Helper"
    ;;
  "[group]"*"Alle sind fertig"*)
    text "group-closed-$bot"
    ;;
  "[group]"*"geht an alle"*)
    sleep 1
    text "group-all-$bot"
    ;;
  "[group]"*)
    printf '%s\n' "$bot" >> "$control/group.rounds"
    if rm "$control/group-handout.$bot" 2> /dev/null; then text "@Helper bitte prüfen"
    elif [ -e "$control/group-talk" ]; then text "group-more-$bot"; else text "(Keine Antwort.)"; fi
    ;;
  *"[routine]"*routine-slow-e2e*)
    sleep 2
    text routine-slow-internal
    ;;
  *"[check-in]"*nudge-script*)
    run_job "relayscript:nudge:silent"
    ;;
  *"[check-in]"*nudge-act*)
    botctl plugin run GMAIL_SEND_EMAIL --json '{}' > "$control/$bot.nudge" 2>&1
    botctl say STILL > /dev/null
    botctl say --final nudge-said > /dev/null
    text nudge-internal
    ;;
  *"[check-in]"*)
    text checkin-internal
    ;;
  *"[first run]"*)
    botctl say fake-ready > /dev/null
    botctl question '{"question":"Wobei soll ich helfen?","options":["Recherche","Planung"],"recommended":0}' > /dev/null
    botctl question '{"question":"Wie kurz?","options":["Sehr kurz","Ausführlich"],"recommended":0}' > /dev/null
    text first-run-internal
    ;;
  *orbi-crud-e2e*)
    out=$(botctl orbi add Helper "Hilfsjob" 2>&1)
    printf '%s\n' "$out" > "$control/crud.add"
    helper=$(printf '%s' "$out" | sed -n 's/.*(id \([0-9a-f]*\)).*/\1/p')
    botctl orbi update "$helper" --version 1 --job "Neuer Job" > "$control/crud.update" 2>&1
    printf '%s\n' "$?" > "$control/crud.update.exit"
    botctl orbi update "$helper" --version 1 --job "Veraltet" > "$control/crud.stale" 2>&1
    printf '%s\n' "$?" > "$control/crud.stale.exit"
    botctl orbi remove "$helper" --version 2 > "$control/crud.remove" 2>&1
    printf '%s\n' "$?" > "$control/crud.remove.exit"
    text orbi-crud-done
    ;;
  *orbi-denied-e2e*)
    botctl orbi add Extra "Zusatzjob" > "$control/any.add" 2>&1
    printf '%s\n' "$?" > "$control/any.add.exit"
    # shellcheck disable=SC2046
    botctl orbi remove $(cat "$control/primary.target") > "$control/denied.out" 2>&1
    printf '%s\n' "$?" > "$control/denied.exit"
    text orbi-denied-done
    ;;
  *quote-key-e2e*)
    text "Die API antwortet mit invalid api key: dein Schluessel ist falsch."
    ;;
  *run-stream-e2e*)
    printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"streamed draft"}}}'
    tool_use Read '{"path":"fixture.txt"}'
    text run-stream-complete
    ;;
  *multi-message-e2e*)
    for n in 1 2 3 4 5; do
      botctl say "Nachricht $n von 5: kurzer Text, damit man die Reihenfolge sieht." > /dev/null
      sleep 0.4
    done
    text multi-message-final
    ;;
  *burst-message-e2e*)
    for n in 1 2 3 4 5; do botctl say "Schnelle Nachricht $n von 5." > /dev/null; done
    sleep 1
    text burst-message-final
    ;;
  *run-first-e2e*)
    sleep 1
    text run-first-complete
    ;;
  *run-second-e2e*)
    text run-second-complete
    ;;
  *long-task-e2e*)
    if [ ! -e "$control/long.started" ]; then
      botctl task note --goal "Durable goal" --done "Prepared" --next "Finish" > /dev/null
      : > "$control/long.started"
      failed "context window limit reached"
    else
      text unexpected-replay
    fi
    ;;
  *"Fortsetzung nach Kontext"*)
    printf '%s\n' "$prompt" > "$control/continuation.prompt"
    text long-task-continued
    ;;
  *long-end-e2e*)
    # A long turn that ends by itself once the test creates the release file.
    printf '%s\n' "$$" > "$control/long-end.pid"
    while [ ! -e "$control/long-end.release" ]; do sleep 0.2; done
    text long-end-done
    ;;
  *"Fortsetzung nach Pausiert"*long-pause-e2e*|*long-pause-e2e*"Fortsetzung nach Pausiert"*)
    # The continuation quotes the order: it finishes the task.
    text "long-pause-done"
    ;;
  *long-pause-e2e*)
    botctl task note --goal "Pause goal" --done "Prepared" --next "Finish" > /dev/null
    printf '%s\n' "$$" > "$control/long-pause.pid"
    trap 'exit 0' TERM INT
    while :; do
      sleep 1 &
      wait $! || true
    done
    ;;
  *live-status-e2e*)
    tool_use WebSearch '{"query":"Flugpreise Berlin Rom"}'
    sleep 2
    tool_use Read '{"file_path":"/home/anna/Dokumente/Bericht.pdf"}'
    sleep 2
    tool_use Bash '{"command":"botctl plugin run GMAIL_FETCH_EMAILS --json {}"}'
    sleep 2
    tool_use Bash '{"command":"curl -s https://www.wetter.de/berlin?key=geheim"}'
    sleep 2
    tool_use Edit '{"file_path":"/w/Reise.md"}'
    sleep 2
    printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Ich schreibe"}}}'
    sleep 2
    text live-status-complete
    ;;
  *error-e2e*)
    failed "Invalid API key"
    ;;
  *markdown-e2e*)
    text '# Reiseplan Rom\n\nHier ist **dein Plan** mit `Tipps` und einem [Link](https://example.com).\n\n## Ablauf\n\n1. Flug buchen\n2. Hotel prüfen\n   - nahe Zentrum\n   - mit Frühstück\n3. Koffer packen\n\n- [x] Pass geprüft\n- [ ] Versicherung\n\n| Tag | Ort | Preis |\n|---|:-:|--:|\n| Mo | Rom | 120 € |\n| Di | Florenz | 95 € |\n\n> Tipp: früh buchen spart Geld.\n\n```bash\nls -la\n```\n\n---\n\nViel Spaß!'
    ;;
  *stop-e2e*)
    printf '%s\n' "$$" > "$control/stop.pid"
    trap 'printf "%s\n" "$$" > "$control/stop.terminated"; exit 0' TERM INT
    while :; do
      sleep 1 &
      wait $! || true
    done
    ;;
  *queued-after-stop-e2e*)
    text queued-after-stop-complete
    ;;
  *approve-allow-e2e*)
    botctl approve --reason veroeffentlichen "Harmless allow fixture" > "$control/allow.output" 2>&1
    code=$?
    printf '%s\n' "$code" > "$control/allow.exit"
    if [ "$code" -eq 0 ]; then text approval-allowed; else text approval-allow-failed; fi
    ;;
  *approve-deny-e2e*)
    botctl approve --reason veroeffentlichen "Harmless deny fixture" > "$control/deny.output" 2>&1
    code=$?
    printf '%s\n' "$code" > "$control/deny.exit"
    if [ "$code" -eq 1 ]; then text approval-denied; else text approval-deny-failed; fi
    ;;
  *approve-said-e2e*)
    botctl approve --reason geld --said "Ja, kauf die Domain" "Harmless covered fixture" > "$control/said.output" 2>&1
    code=$?
    printf '%s\n' "$code" > "$control/said.exit"
    if [ "$code" -eq 0 ]; then text said-allowed; else text said-failed; fi
    ;;
  *approve-expiry-e2e*)
    botctl approve --reason veroeffentlichen "Harmless expiry fixture" > "$control/expiry.output" 2>&1
    code=$?
    printf '%s\n' "$code" > "$control/expiry.exit"
    if [ "$code" -eq 1 ]; then text expiry-pending; else text expiry-unexpected; fi
    ;;
  *mac-e2e-*)
    round=$(printf '%s' "$prompt" | sed -n 's/.*mac-e2e-\([a-z0-9]*\).*/\1/p')
    sh "$control/mac-$round.sh" > "$control/mac-$round.out" 2>&1
    text "mac-done-$round"
    ;;
  *screen-gate-e2e*)
    ORBITBOT_SCREEN_MODE=x11 botctl screen key cmd+option+delete > "$control/screen.risky" 2>&1
    printf '%s\n' "$?" > "$control/screen.risky.exit"
    ORBITBOT_SCREEN_MODE=x11 botctl screen key Return > "$control/screen.free" 2>&1
    printf '%s\n' "$?" > "$control/screen.free.exit"
    text screen-gate-done
    ;;
  *check-tool-quote-e2e*)
    printf '%s' '{"tool_name":"Bash","tool_input":{"command":"# warum: Der alte Bau wird ersetzt.\nrm -rf old/stuff"}}' | botctl check-tool > /dev/null 2>&1
    printf '%s\n' "$?" > "$control/check.exit"
    text check-tool-done
    ;;
  *approve-user-e2e*)
    botctl approve --reason veroeffentlichen "User card fixture" > /dev/null 2>&1
    printf '%s\n' "$?" >> "$control/user.exit"
    ;;
  *approve-rule-e2e*)
    botctl approve --reason dauerhaft "Rule fixture" > /dev/null 2>&1
    printf '%s\n' "$?" >> "$control/rule.exit"
    ;;
  *approve-send-e2e*)
    botctl approve --reason nachricht "Send fixture" > /dev/null 2>&1
    printf '%s\n' "$?" >> "$control/send.exit"
    ;;
  *"(Harmless expiry fixture) wurde abgelehnt"*)
    botctl say late-decision-observed > /dev/null
    ;;
  *ask-e2e*)
    reply=$(botctl ask Worker peer-e2e 2> "$control/ask.stderr")
    code=$?
    printf '%s\n' "$reply" > "$control/ask.output"
    printf '%s\n' "$code" > "$control/ask.exit"
    if [ "$code" -eq 0 ] && [ "$reply" = peer-response ]; then text ask-complete; else text ask-failed; fi
    ;;
  *peer-e2e*)
    text peer-response
    ;;
  *say-e2e*)
    botctl say "visible-say" > /dev/null
    text internal-final
    ;;
  *question-e2e*)
    botctl question '{"question":"Welche?","options":["A","B","C","D","E","F","G","H","I","J"]}' > "$control/question.too-many" 2>&1
    botctl question '{"question":"Welche?","options":["A","B","C"],"recommended":2}' > /dev/null
    ;;
  *multi-e2e*)
    botctl question '{"question":"Welche Kanäle?","options":["Mail","Chat","SMS"],"multi":true}' > /dev/null
    botctl question '{"questions":[{"question":"Erste?","options":["A","B"]},{"question":"Zweite?","options":[{"label":"C"},{"label":"D"},{"label":"E"}],"multiSelect":true}]}' > "$control/questions.out" 2>&1
    botctl question '{"questions":[]}' > "$control/questions.empty" 2>&1
    true
    ;;
  *handoff-e2e*)
    out=$(botctl handoff "Login bei Beispiel")
    printf '%s\n%s\n' "$?" "$out" > "$control/handoff.out"
    ;;
  *user-md-e2e*)
    path=$(printf '%s\n' "$system" | sed -n 's/^Gemeinsame Datei über [^:]*: //p')
    content=$(cat "$path")
    sleep 1
    printf '%s\n- fact-%s\n' "$content" "$bot" > "$path"
    text user-md-done
    ;;
  *plugin-e2e*)
    botctl plugin list > "$control/plugin.list" 2>&1
    printf '%s\n' "$?" > "$control/plugin.list.exit"
    botctl plugin search local-echo > "$control/plugin.search" 2>&1
    printf '%s\n' "$?" > "$control/plugin.search.exit"
    botctl plugin tools local-echo > "$control/plugin.tools" 2>&1
    printf '%s\n' "$?" > "$control/plugin.tools.exit"
    botctl plugin run mcp__local-echo__echo --json '{"text":"Hallo"}' > "$control/plugin.run" 2>&1
    printf '%s\n' "$?" > "$control/plugin.run.exit"
    botctl plugin run mcp__local-echo__fail --json '{}' > "$control/plugin.error" 2>&1
    printf '%s\n' "$?" > "$control/plugin.error.exit"
    text plugin-e2e-done
    ;;
  *history-e2e*)
    botctl history --search alpha-old --limit 5 > "$control/history.out" 2>&1
    botctl log > "$control/log.out" 2>&1
    text history-done
    ;;
  *skill-e2e*)
    botctl skill pdf-bauen > "$control/skill.out" 2>&1
    text skill-loaded
    ;;
  *routine-e2e*)
    botctl routine list > "$control/routine.list" 2>&1
    botctl say routine-complete > /dev/null
    text routine-internal
    ;;
  *)
    text fake-response
    ;;
esac
