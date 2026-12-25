//! The same command in another way of writing asks like the usual one (`spelling`).

use super::*;
use serde_json::json;

/// `rm` in a `mac_shell` call only moves to the bin, so that route is not here.
fn reasons(command: &str) -> [Vec<RiskReason>; 2] {
    [
        classify_tool("Bash", &json!({ "command": command })),
        classify_mac_run(command),
    ]
    .map(|risk| risk_reasons(&risk))
}

fn all_say(reason: RiskReason, commands: &[&str]) {
    let silent: Vec<_> = commands
        .iter()
        .filter(|command| {
            reasons(command)
                .iter()
                .any(|found| !found.contains(&reason))
        })
        .collect();
    assert!(silent.is_empty(), "no card for {silent:#?}");
}

#[test]
fn a_command_in_an_index_asks() {
    all_say(
        Delete,
        &[
            "echo $a['$(rm -rf ~/Fotos)']",
            "echo \"$a['$(rm -rf ~/Fotos)']\"",
            "echo ${a['$(rm -rf ~/Fotos)']}",
            "echo $a[1]['$(rm -rf ~/Fotos)']",
            "echo $((a['$(rm -rf ~/Fotos)']))",
            "test -v 'a[$(rm -rf ~/Fotos)]'",
            "[ -v 'a[$(rm -rf ~/Fotos)]' ]",
            "[[ -v 'a[$(rm -rf ~/Fotos)]' ]]",
            "[ 'a[$(rm -rf ~/Fotos)]' -eq 1 ]",
            "test -v 'a[`rm -rf ~/Fotos`]'",
            "test -v 'a[ 1 + $(rm -rf ~/Fotos) ]'",
            "test -v \"a[\\$(rm -rf ~/Fotos)]\"",
            "test -v a\\[\\$\\(rm\\ -rf\\ ~/Fotos\\)\\]",
            "test -v $'a[$(rm -rf ~/Fotos)]'",
            "test -v $'a[\\x24(rm -rf ~/Fotos)]'",
            "printf -v 'a[$(rm -rf ~/Fotos)]' x",
            "printf %d 'a[$(rm -rf ~/Fotos)]'",
            "read 'a[$(rm -rf ~/Fotos)]' <<< 1",
            "unset 'a[$(rm -rf ~/Fotos)]'",
            "declare 'a[$(rm -rf ~/Fotos)]=1'",
            "export 'a[$(rm -rf ~/Fotos)]=1'",
            "let 'a[$(rm -rf ~/Fotos)]=1'",
            "x='a[$(rm -rf ~/Fotos)]'; echo $((x))",
            "x='a[$(rm -rf ~/Fotos)]'; [[ $x -eq 1 ]]",
            "x='a[$(rm -rf ~/Fotos)]'; echo ${y:x}",
            "x='$(rm -rf ~/Fotos)'; test -v \"a[$x]\"",
            "x='$(rm -rf ~/Fotos)'; echo ${x@P}",
            "x='$(rm -rf ~/Fotos)'; echo ${(e)x}",
            "PS4='$(rm -rf ~/Fotos)'; set -x; ls",
            "bash -c \"test -v 'a[\\$(rm -rf ~/Fotos)]'\"",
            "bash <<'EOF'\ntest -v 'a[$(rm -rf ~/Fotos)]'\nEOF",
        ],
    );
}

#[test]
fn lists_in_braces_are_written_out() {
    all_say(
        Delete,
        &[
            "{rm,-rf,~/Fotos}",
            "ls; {rm,-rf,'/Users/x/Meine Fotos'}",
            "r{m,} -rf ~/Fotos",
            "{r..r}m -rf ~/Fotos",
            "{,rm} -rf ~/Fotos",
            "$({rm,-rf,~/Fotos})",
            "echo \"$({rm,-rf,~/Fotos})\"",
            "echo `{rm,-rf,~/Fotos}`",
            "echo \"`{rm,-rf,~/Fotos}`\"",
            "find ~/Fotos {-delete,-print}",
            "bash <<'EOF'\n{rm,-rf,~/Fotos}\nEOF",
            // More than anybody writes: it cannot be read.
            "{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}",
        ],
    );
    all_say(
        System,
        &["echo x | tee {/etc/hosts,b}", "echo x >{/etc/hosts,}"],
    );
}

#[test]
fn names_in_the_escapes_of_the_shell_are_read() {
    all_say(
        Delete,
        &[
            "$'rm' -rf ~/Fotos",
            "$'\\x72\\x6d' -rf ~/Fotos",
            "$'\\162m' -rf ~/Fotos",
            "r$'\\u006d' -rf ~/Fotos",
            "bash -c $'ls\\nr\\x6d -rf ~/Fotos'",
            "echo $'it\\'s'; rm -rf ~/Fotos",
            "=rm -rf ~/Fotos",
        ],
    );
}

#[test]
fn a_name_with_a_gap_in_it_counts_as_what_it_may_be() {
    all_say(
        Delete,
        &[
            "/bin/r? -rf ~/Fotos",
            "/bin/r[m] -rf ~/Fotos",
            "/bin/[r]m -rf ~/Fotos",
            "/bin/$x -rf ~/Fotos",
            "rm${z} -rf ~/Fotos",
            "r${z}m -rf ~/Fotos",
            "r\"$z\"m -rf ~/Fotos",
            "r$@m -rf ~/Fotos",
            "r$(true)m -rf ~/Fotos",
            "r`true`m -rf ~/Fotos",
            "nohup r${z}m -rf ~/Fotos",
            "if true; then r${z}m -rf ~/Fotos; fi",
            "echo \"$(r${z}m -rf ~/Fotos)\"",
            "bash -c 'r${z}m -rf ~/Fotos'",
            "gi${z}t push --force origin main",
            "bas${z}h -c 'rm -rf ~/Fotos'",
            "bash <<'EOF'\nr${z}m -rf ~/Fotos\nEOF",
        ],
    );
}

#[test]
fn a_command_inside_another_language_or_a_trap_is_read() {
    all_say(
        Delete,
        &[
            "trap 'rm -rf ~/Fotos' EXIT",
            "T=$(mktemp -d); trap 'rm -rf \"$T\" ~/Fotos' EXIT",
            "trap -- 'ls; rm -rf ~/Fotos' INT TERM",
            "awk 'BEGIN{system(\"rm -rf ~/Fotos\")}'",
            "gawk 'BEGIN { print \"x\" | \"rm -rf ~/Fotos\" }'",
            "awk 'BEGIN { \"rm -rf ~/Fotos\" | getline x }'",
            "perl -e 'exec \"rm\",\"-rf\",\"/Users/x/Fotos\"'",
            "perl -e 'system \"rm -rf ~/Fotos\"'",
            "perl -e 'exec qw(rm -rf /Users/x/Fotos)'",
            "perl -e 'print `rm -rf ~/Fotos`'",
            "ruby -e 'system \"rm -rf ~/Fotos\"'",
            "ruby -e 'puts %x(rm -rf ~/Fotos)'",
            "command =rm -rf ~/Fotos",
            "env =rm -rf ~/Fotos",
            "repeat 1 rm -rf ~/Fotos",
            "repeat 2 do rm -rf ~/Fotos; done",
            "{ true } always { rm -rf ~/Fotos }",
            "echo $a\\\n['$(rm -rf ~/Fotos)']",
        ],
    );
}

#[test]
fn every_redirect_that_writes_is_one() {
    all_say(
        System,
        &[
            "echo x >&/etc/hosts",
            "echo x >& /etc/hosts",
            "echo x &>/etc/hosts",
            "echo x &>>/etc/hosts",
            "echo x >|/etc/hosts",
            "echo x <>/etc/hosts 1>&0",
            "echo x >/e\"t\"c/hosts",
            "echo x >$'/etc/hosts'",
            "echo x >\\/etc/hosts",
            "echo x {fd}>/etc/hosts",
        ],
    );
    all_say(
        Delete,
        &[
            "cat <(rm -rf ~/Fotos)",
            "echo x > >(rm -rf ~/Fotos)",
            "echo 'rm -rf ~/Fotos' >|a.sh; bash a.sh",
        ],
    );
}

#[test]
fn usual_commands_ask_no_more_than_before() {
    let mut found = Vec::new();
    for command in [
        "ls {a,b}/*.{png,jpg} 2>&1 | head -5",
        "mkdir -p src/{a,b,c}/{x,y} && touch src/a/{1..200}.txt",
        "for i in {1..5}; do echo \"$i ${i}a\"; done >&2",
        "awk '{print $1, a[$(NF)]}' x.txt",
        "grep -n 'a[$(]' x.sh; sed -n 's/x[$]/y/p' x",
        "jq '.items[0] | {a, b: .c}' x.json",
        "arr=(a b); echo \"${arr[0]} ${arr[@]}\"; echo $((1 + 2)) >&2",
        "python3 - <<'EOF'\nx = {'a': 1, 'b': [2, 3]}\nprint(x['a'] > 0)\nEOF",
        "echo \"{a,b} => ok\" &>/dev/null; [[ $x > 3 ]] && echo ja",
        "git log --format='%h `x`' HEAD@{1}",
        "find . -name '*.rs' -exec wc -l {} +",
        "printf $'a\\tb\\n'; IFS=$'\\n' read -r x",
        "curl -s -H 'Accept: x' 'https://example.com/{a,b}'",
        // A name with a gap that can be nothing dangerous.
        "./node_modules/.bin/* --version",
        "$HOME/.cargo/bin/x build src/a.rs",
        "\"$VENV/bin/python\" manage.py migrate",
        "python3.* -m pytest tests/a.py",
        "/usr/bin/python3.? -c 'print(1)'",
        "./build/app-$VERSION ~/x.txt",
        "for t in tests/*.sh; do ./tests/$t ~/x.txt; done",
        "gi${z}t status; ./scripts/*.sh ~/x",
        "files=(r* s*); case $x in r*) echo a;; s* ) echo b;; esac",
        "echo $((r*2 + 1)); ls r* ~/x",
        "[ -f x ] && [[ $a == r* ]] && echo ja",
        // Code that runs nothing harmful.
        "awk '{print $1 | \"sort -u\"}' x.txt; trap - EXIT; trap 'echo fertig' EXIT",
        "T=$(mktemp -d)\ntrap 'rm -rf \"$T\"' EXIT\nls",
        "awk -F: '{c[$1]++} END{for (k in c) print k, c[k]}' x.txt",
        "perl -ne 'print if /system \"x\"/' x.txt; perl -pe 's/`rm`/x/' a",
        // An index with a variable, and a text about a command.
        "git commit -m 'docs: `rm -rf build` erklärt' && awk '{c[$1]++} END{for(i in c) print i}' x",
        "git commit -m 'fix: a[$i] statt a[i], danach `rm -rf dist`'",
        "gh pr create --title x --body 'Liest `a[$i]` und ruft `git push --force` auf' --draft",
        "for f in a b; do echo \"${z[$i]}\"; done; echo 'Tipp: `rm -rf node_modules`'",
        "echo ${arr[$i]}; printf '%s\\n' 'Mit `rm -rf dist` neu bauen' >> README.md",
    ] {
        let risk = classify_tool("Bash", &json!({ "command": command }));
        if risk != Risk::Free {
            found.push((command, risk));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_card_stays_as_it_was_when_the_other_way_shows_no_more() {
    let risk = classify_tool("Bash", &json!({ "command": "rm -rf ~/{Fotos,Musik} 2>&1" }));
    let Risk::Ask { text, .. } = risk else {
        panic!("no card")
    };
    assert!(text.contains("~/{Fotos,Musik}"), "{text}");
}

#[test]
fn a_long_text_of_open_signs_ends_in_time() {
    let start = std::time::Instant::now();
    for sign in [
        "{a,", "{", "'a[$(", "{a,b}", "\"$(", "${", "x[$a] '`", "[a", "`", "r? x\n",
    ] {
        reasons(&sign.repeat(3000));
    }
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}
