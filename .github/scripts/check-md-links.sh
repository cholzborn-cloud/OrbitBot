#!/usr/bin/env bash
# Checks the relative links in every Markdown file tracked by Git (or found under the
# current folder when this is not a Git checkout): the target file or folder must exist and
# a "#heading" part must match a heading of the target file. Links with a scheme (https:, mailto:, datei:) and code
# blocks are skipped. Needs only bash, awk, grep and sed. Third-party skills in .agents and
# .claude are not ours and are skipped.
set -euo pipefail
cd "$(dirname "$0")/../.."

# GitHub's heading anchor: a link counts as its text, lower case, drop punctuation but keep
# letters (also non-ASCII ones such as umlauts), digits, space, - and _, then every space
# becomes "-". Duplicate headings get -1, -2, ... in order. LC_ALL=C makes it byte-wise, so
# macOS awk, mawk and gawk agree whatever the locale; the non-ASCII symbols GitHub drops are
# listed by hand.
anchors() {
  # shellcheck disable=SC1112 # the typographic quotes are awk patterns to drop
  LC_ALL=C awk '
    /^```/ { code = !code; next }
    code { next }
    /^#+[ \t]/ {
      t = $0
      sub(/^#+[ \t]+/, "", t)
      sub(/[ \t]+#*[ \t]*$/, "", t)
      gsub(/`/, "", t)
      while (match(t, /\[[^]]*\]\([^)]*\)/)) {
        s = substr(t, RSTART + 1, RLENGTH - 1)
        sub(/\]\(.*$/, "", s)
        t = substr(t, 1, RSTART - 1) s substr(t, RSTART + RLENGTH)
      }
      t = tolower(t)
      gsub(/Ä/, "ä", t); gsub(/Ö/, "ö", t); gsub(/Ü/, "ü", t)
      gsub(/-/, "\001", t); gsub(/_/, "\002", t)
      gsub(/[[:punct:]\t]/, "", t)
      gsub(/–|—|„|“|”|‚|‘|’|…|«|»|·|§|∥|→|←|×/, "", t)
      gsub(/\001/, "-", t); gsub(/\002/, "_", t)
      gsub(/ /, "-", t)
      n = seen[t]++
      print (n ? t "-" n : t)
    }
  ' "$1"
}

# "text](target" pairs outside fenced code blocks and inline code, as "line<TAB>target".
links() {
  awk '
    /^```/ { code = !code; next }
    code { next }
    {
      line = $0
      gsub(/`[^`]*`/, "", line)
      while (match(line, /\]\([^) ]+[^)]*\)/)) {
        t = substr(line, RSTART + 2, RLENGTH - 3)
        sub(/[ \t]+".*$/, "", t)
        print NR "\t" t
        line = substr(line, RSTART + RLENGTH)
      }
    }
  ' "$1"
}

if git rev-parse --git-dir >/dev/null 2>&1; then
  files=$(git ls-files '*.md' | grep -v -e '^\.agents/' -e '^\.claude/' || true)
else
  files=$(find . -name '*.md' -not -path './node_modules/*' -not -path './target/*' \
    -not -path './.agents/*' -not -path './.claude/*' | sed 's|^\./||')
fi

errors=0
checked=0
fail() {
  printf '%s:%s: %s\n' "$1" "$2" "$3" >&2
  errors=$((errors + 1))
}

while IFS= read -r file; do
  [ -n "$file" ] || continue
  dir=$(dirname "$file")
  while IFS=$'\t' read -r line target; do
    [ -n "$target" ] || continue
    [[ $target =~ ^[a-zA-Z][a-zA-Z0-9+.-]*: ]] && continue
    checked=$((checked + 1))
    path=${target%%#*}
    anchor=""
    case $target in *'#'*) anchor=${target#*#} ;; esac
    if [ -z "$path" ]; then
      resolved=$file
    elif [ "${path#/}" != "$path" ]; then
      resolved=${path#/}
    else
      resolved=$dir/$path
    fi
    if [ ! -e "$resolved" ]; then
      fail "$file" "$line" "missing target: $target"
      continue
    fi
    if [ -n "$anchor" ] && [ -f "$resolved" ] && [ "${resolved%.md}" != "$resolved" ]; then
      if ! anchors "$resolved" | grep -Fxq -- "$anchor"; then
        fail "$file" "$line" "missing heading: $target"
      fi
    fi
  done < <(links "$file")
done <<<"$files"

if [ "$errors" -ne 0 ]; then
  printf 'check-md-links: %d broken link(s), %d checked\n' "$errors" "$checked" >&2
  exit 1
fi
printf 'check-md-links: %d relative links OK\n' "$checked"
