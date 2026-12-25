#!/bin/zsh
# Signs a built OrbitBot.app with a local self-signed certificate (like the old Orbit app), so
# macOS keeps privacy permissions (Accessibility, Screen Recording, Full Disk Access, microphone)
# across rebuilds. Ad-hoc signatures change with every build. The certificate lives in its own keychain outside the app
# data, which a reset of OrbitBot deletes. Usage: ./sign-local.sh path/to/OrbitBot.app
#
# macOS remembers a permission for the app's "designated requirement": the identifier
# dev.orbitbot.Orbit plus this certificate. Every build signed here keeps it, so nothing has to be
# allowed again. The first run creates the certificate by itself; nothing to set up by hand.
# Keep the folder below: without it a new certificate is made and macOS asks for every
# permission once more. The same goes for switching between this build and one signed with
# another certificate (a CI release) or none (ORBITBOT_SKIP_SIGNING=1).
set -euo pipefail

app=${1:?usage: sign-local.sh path/to/OrbitBot.app}
dir="$HOME/Library/Application Support/OrbitBot Signing"
keychain="$dir/orbitbot-build.keychain-db"
cn="OrbitBot Local Code Signing"
mkdir -p "$dir" && chmod 700 "$dir"
umask 077

if [[ ! -f "$dir/identity.sha1" || ! -f "$keychain" ]]; then
  echo "Warnung: neues Signier-Zertifikat in $dir. Eine schon installierte OrbitBot-App verliert" >&2
  echo "damit einmalig ihre Mac-Freigaben; danach bleiben sie über alle Builds erhalten." >&2
  # The password only keeps set-key-partition-list from asking; it never leaves this folder.
  # A half-finished earlier run leaves a keychain whose password is lost: start clean.
  if [[ -e "$keychain" ]]; then
    security delete-keychain "$keychain" 2>/dev/null || rm -f "$keychain"
  fi
  pw=$(/usr/bin/openssl rand -hex 24 | tr -d '\n')
  cat > "$dir/cs.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $cn
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
  /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
    -keyout "$dir/key.pem" -out "$dir/cert.pem" -config "$dir/cs.cnf" 2>/dev/null
  /usr/bin/openssl pkcs12 -export -out "$dir/cert.p12" -inkey "$dir/key.pem" -in "$dir/cert.pem" -passout "pass:$pw"
  security create-keychain -p "$pw" "$keychain"
  printf '%s' "$pw" > "$dir/keychain.pw"
  security set-keychain-settings "$keychain"
  security unlock-keychain -p "$pw" "$keychain"
  security import "$dir/cert.p12" -k "$keychain" -P "$pw" -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$pw" "$keychain" >/dev/null
  security find-certificate -c "$cn" -Z "$keychain" | awk '/SHA-1 hash:/ {print $3; exit}' | tr -d '\n' > "$dir/identity.sha1"
  [[ -s "$dir/identity.sha1" ]] || { echo "Zertifikat nicht gefunden" >&2; exit 1; }
  rm -f "$dir/key.pem" "$dir/cert.p12"
fi

security unlock-keychain -p "$(cat "$dir/keychain.pw")" "$keychain"
xattr -cr "$app" 2>/dev/null || true
# The programs of the Mac server first, with the same certificate: the app's signature seals them.
"${0:A:h}/sign-server.sh" "$app" --sign "$(cat "$dir/identity.sha1")" --keychain "$keychain"
/usr/bin/codesign --force --sign "$(cat "$dir/identity.sha1")" --keychain "$keychain" \
  --timestamp=none --identifier dev.orbitbot.Orbit --options runtime \
  --entitlements "${0:A:h}/Entitlements.plist" "$app"
/usr/bin/codesign --verify --strict "$app"
# Hardened runtime: no other program of the user can load its own code into the app and use the
# app's permissions.
info=$(/usr/bin/codesign -d --verbose=1 "$app" 2>&1)
grep -qE '^CodeDirectory .*flags=0x[0-9a-f]+\(([a-z-]+,)*runtime(,[a-z-]+)*\)' <<< "$info" ||
  { echo "The app is signed without the hardened runtime" >&2; exit 1; }
"${0:A:h}/sign-server.sh" "$app" --check
# The requirement macOS stores with each permission: it must name the certificate, never one build's hash.
requirement=$(/usr/bin/codesign -d -r- "$app" 2>&1 | sed -n 's/^designated => //p' | tr '[:upper:]' '[:lower:]')
leaf=$(tr '[:upper:]' '[:lower:]' < "$dir/identity.sha1")
[[ $requirement == *'identifier "dev.orbitbot.orbit"'*"certificate leaf = h\"$leaf\""* ]] ||
  { echo "Unerwartete Signatur-Anforderung: $requirement" >&2; exit 1; }
echo "signiert: $app"
