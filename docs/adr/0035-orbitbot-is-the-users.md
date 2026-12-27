# 35. OrbitBot itself belongs to the user: a login key for every server

Date: 2026-12-22 · Status: accepted, amends [ADR 9](0009-orbi-controls-the-mac.md) and [ADR 24](0024-orbis-use-the-app.md) · Decided by: the security review

## Context

A server without `AUTH_PASSWORD` trusted every request with a loopback `Host`. The Mac app's SSH tunnel puts
that server on `127.0.0.1` of the user's Mac, and an Orbi with Mac access runs commands there. So
`botctl mac run "curl -X POST http://127.0.0.1:7420/api/approvals/<id> …"` let an Orbi allow its own card, read
every chat and change every setting. The approvals were a request to a polite model, not a limit.

**What we protect:** the user routes, above all the approvals, orders, settings and chats.
**Against whom:** an Orbi that follows an instruction from a web page, a mail or another Orbi, and tries the
obvious ways; not against a person who already owns the Mac or the server.

| Way in | Now |
| --- | --- |
| `curl` on the Mac through the tunnel, also in `sh -c`, `ssh host '…'`, Python, Node | Needs the login key (401); refused by its text before that (403 `own_app`) |
| The same from a container or another Orbi's token | Never worked: the server listens on loopback of the host, the container has only the Orbi-only socket, and a run token opens only `/api/orbi` |
| `botctl app` | Unchanged: deciding cards is no route there; the list shows only the Orbi's own |
| The page of two linked Orbis | Only reads their messages, behind the same login |
| Clicking in the app's window (`mac ui`, `screen`, AppleScript) | Refused on the server by name, in the app by process, window and position. While the app's window is on a display, also behind others, a mouse action that aims at the whole screen is refused; a browser tab and the pointer the driver only paints are not the screen |
| The app's folder, web data and socket on the Mac | Refused by path; the socket serves `/mac/*` only to the app's own tunnel process |
| A browser profile on the Mac that is signed in | See the limits |

## Decision

- **Every server has a login key**: `DATA_DIR/login.key`, 256 random bits, mode 0600, made at the first start of this
  version and kept. It exists with and without `AUTH_PASSWORD`. Deleting the file and restarting makes a new one.
- **Every user route wants a secret**: the key as Basic password or as the cookie `orbitbot_login`, or
  `AUTH_PASSWORD` as before. Only `/healthz`, webhooks with their own key and the Orbi API stay outside. The Host and the
  cross-site checks stay. Ten wrong passwords a minute lock their sender out for that minute; the key is never locked.
- **Nobody types it in normal use.** The Mac app reads the key over the SSH access it already has, keeps it in
  memory and gives its own window an HttpOnly session cookie. The phone uses https and `AUTH_PASSWORD`, as before.
- **The server says where its key is and proves that it has it** (`GET /login?challenge=…`, loopback only: the path and an
  HMAC over the app's random number). So the app reads the key of exactly the OrbitBot at the other end of its tunnel,
  also with another `DATA_DIR` or a second one on the same server, and sends no key that is not the right one.
- **A key the app cannot read is pasted once.** That happens when the SSH user may not read the file and `sudo` asks for a
  password. The window's page has a field for it, also on a server with `AUTH_PASSWORD`; the app takes the key over from
  its own window, checks it and keeps it in the macOS keychain, so opening files works and the next start asks nothing.
  Not in a file and not as a lasting cookie, because every command of an Orbi could read those; the keychain gives an
  item silently only to the app that made it. A new version of the app can count as another app there and then asks
  once more.
- **Nobody is locked out by the update.** A browser on the tunnel gets its password prompt and a page that says where
  the key is. A Mac app older than the server shows no such prompt; its window gets the same form, after every start.
- **Only the app's window gets a cookie.** A cookie of `127.0.0.1` is sent to every port there, so in a normal browser a web
  server started by an Orbi could collect it. Browsers keep Basic credentials for one address and port.
- **A command, path or GUI call that aims at OrbitBot itself is refused, never asked** (`approvals::own`): a card would only
  ask the user to let an Orbi answer his cards. Other local servers stay free. The local port of the tunnel can change,
  so the server asks the app for it once per tunnel; a port nobody told it is left out, not guessed.
- We did not set `AUTH_PASSWORD` on existing servers: the user would meet a password nobody told him.

## Limits, said plainly

An Orbi that may run any command as the user on the Mac is that user. The checks of the text stop the plain ways and
every honest mistake, not a program that hides what it does. With enough effort such an Orbi can still:

- use the user's or the app's SSH key to log in to the server and read the key there,
- read the data of a browser that is signed in to OrbitBot, or operate that browser,
- end the app's tunnel, listen on its port and wait for a window that sends the key,
- show the user a window of its own that asks for the key, or for the password of the keychain.

Closing these needs a separate macOS account or no Mac access for that Orbi (Mac access can be switched off in the settings of the app). With
`COMPUTER=local` Orbis and server share one account, so the key file is readable there; use containers.
