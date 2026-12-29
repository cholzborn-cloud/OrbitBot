#!/bin/sh
# A fake Codex CLI. `codex debug models` lists models (model-list route test). `codex exec`
# prints Codex's JSON stream: one answer, or, while $FAKE_CLAUDE_CONTROL/codex.limit exists
# and before the first limit was reported, Codex's real usage-limit failure. A test installs
# it by hand into the fake bin folder, so the server's list of installed programs stays ["claude"].
set -u
control=$FAKE_CLAUDE_CONTROL
# `codex login status`: signed in only while $control/codex.signedin exists.
if [ "${1-} ${2-}" = "login status" ]; then
  if [ -e "$control/codex.signedin" ]; then
    echo "Logged in using ChatGPT"
    exit 0
  fi
  echo "Not logged in" >&2
  exit 1
fi
# Asked before a run, without a sign-in: whether it can run without terminals.
if [ "$*" = "-c features.unified_exec_tty=false features list" ]; then
  echo "unified_exec_tty                         stable             false"
  exit 0
fi
if [ "${1-} ${2-}" = "debug models" ]; then
  if [ -e "$control/models.fail" ]; then
    echo "codex: not signed in" >&2
    exit 1
  fi
  # With $control/codex.sol the list also has two Sol models, newest first.
  sol=
  [ -e "$control/codex.sol" ] && sol='{"slug":"gpt-6.2-sol","display_name":"GPT-6.2 Sol","visibility":"list","supported_reasoning_levels":[]},{"slug":"gpt-6.1-sol","display_name":"GPT-6.1 Sol","visibility":"list","supported_reasoning_levels":[]},'
  printf '%s\n' '{"models":['"$sol"'{"slug":"fake-codex","display_name":"Fake Codex","visibility":"list","supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}]},{"slug":"hidden","visibility":"hide"}]}'
  exit 0
fi
[ "${1-}" = exec ] || exit 1

# The memory summary (tests/memory_summary.rs): the only run with --ephemeral.
case " $* " in
  *" --ephemeral "*)
    model=
    prev=
    for arg; do
      [ "$prev" = -m ] && model=$arg
      prev=$arg
    done
    printf '%s\n' "$model" > "$control/summary.model"
    printf '%s\n' "$*" > "$control/summary.args"
    printf '%s\n' "$arg" > "$control/summary.prompt"
    while [ -e "$control/summary.hang" ]; do sleep 0.1; done
    printf '%s\n' '{"type":"thread.started","thread_id":"fake-codex-summary"}'
    printf '%s\n' '{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"## Über dich\nfake-summary-codex"}}'
    printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":0,"output_tokens":2}}'
    exit 0
    ;;
esac

prompt=
for prompt; do :; done
# What it was started with, without the prompt.
started="$*"
printf '%s\n' "${started%"$prompt"}" | tr '\n' ' ' >> "$control/codex.starts"
echo >> "$control/codex.starts"
# Codex 0.177.4 without its file of the conversation ($control/codex.lost): no JSON at all.
if [ "$2" = resume ] && [ -e "$control/codex.lost" ]; then
  printf 'resume\n' >> "$control/codex.resumes"
  echo 'Error: thread/resume: thread/resume failed: no rollout found for thread id 0199a213-0000-7000-8000-000000000000 (code -32600)' >&2
  exit 1
fi
printf '%s\n---\n' "$prompt" >> "$control/codex.prompts"

# Codex's usage-limit failure, word for word as `codex exec --json` printed it in the live
# test on 2026-12-01 04:18 UTC, curly apostrophe included.
LIMIT_MESSAGE="You’ve hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro), visit https://chatgpt.com/settings/usage to purchase more credits or try again at 9:30 AM."

printf '%s\n' '{"type":"thread.started","thread_id":"fake-codex-thread"}'
printf '%s\n' '{"type":"turn.started"}'
if [ -e "$control/codex.limit" ] && [ ! -e "$control/codex.limited" ]; then
  : > "$control/codex.limited"
  printf '{"type":"error","message":"%s"}\n' "$LIMIT_MESSAGE"
  printf '{"type":"turn.failed","error":{"message":"%s"}}\n' "$LIMIT_MESSAGE"
  exit 1
fi
printf '%s\n' '{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"codex-answer"}}'
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":0,"output_tokens":2}}'
