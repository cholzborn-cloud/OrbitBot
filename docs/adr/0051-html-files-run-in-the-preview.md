# 51. HTML files run in the preview, sealed off

Date: 2026-12-30 · Status: draft (waits for the maintainer) · Ordered by: the maintainer · Changes what
[ADR 25](0025-open-files-on-the-mac.md) says about HTML in the preview window

## Context

Orbis build games and web pages as one HTML file. The preview showed the source text; to use the page, the user had to download
it. The page comes from an AI that reads mails and web pages, so it counts as hostile.

## Decision

- **A click on the card opens the running page** in the existing preview window, with reload, full screen, download and close.
- **Two walls, each enough for the login, the API, the files and the window around it.** The frame has `sandbox="allow-forms
  allow-scripts allow-pointer-lock"`, never `allow-same-origin`: the page is a stranger to the app. The answer of
  `GET /api/attachments/{id}/preview` carries the same sandbox and a policy with no source but `data:` and `blob:`.
- **Forms work for the page itself.** Without `allow-forms` Chromium does not even tell the page's own `submit` handler. A form that would really
  be sent stops at `form-action 'none'`, and this server refuses one from the frame like every other address (below).
- **The address is no new door.** It needs the login like every other, serves HTML only, and a browser that opens it as a page of its
  own gets `403`.
- **A page that leads itself elsewhere gets nothing.** The app's own policy stops other sites. For addresses of this server, a request
  from a frame that the app did not open itself (`Sec-Fetch-Dest`, `Sec-Fetch-Site`) is refused before the login is looked at: WebKit
  would send the login along, Chromium would ask for a password. The window then starts the file again, so
  `location.reload()` in a game works; after five starts in ten seconds it stops.
- **A small script runs in front of the page** (`preview-prelude.js`). It is for comfort, not a wall: `localStorage` that lasts until the
  page reloads or closes (the browser throws otherwise), no sound before the first click or key, Escape closes the window, a note when
  something from the internet or another file is missing, also for a click on a link to one (the page then stays as it is), no WebRTC and no camera.
- **Full screen takes the whole window with its bar**, not the page alone, so the close button stays and no page can pass for another app.
- **No `alert`, `confirm` or `prompt`** (no `allow-modals`): in a loop they would lock the window. A game that asks with
  `confirm` always hears "no".
- **In the Mac app** the page can send a message to Tauri's command channel, as every frame in WebKit can. Tauri drops it: commands need a
  key that is made anew at every start and is only given to the main frame. The app also refuses frames inside the page
  (`about:srcdoc`).

## Not done: pages of several files

An `index.html` with its own CSS, JavaScript and pictures, also as a ZIP, is not put together. A sealed-off frame asks for further files as a
stranger, so Chromium sends no login along. It would need addresses that work without the login, or a server that
unpacks archives and rewrites foreign HTML, CSS and JavaScript. Both cost more safety than they bring. The preview says that a part is missing.

## What stays open

- **"No network" is not absolute.** In browsers a page made for it can open a frame inside itself (`srcdoc`), where WebRTC is
  back, and in WebKit a link or `preconnect` opens a connection without a request. What can leave that way is what the page
  itself holds: its own content, what the user types into it, and the IP address. Nothing of OrbitBot is in there.
  `webrtc 'block'` stands in the policy for the day browsers know it.
- **An endless loop.** Chrome on a computer runs the frame in a process of its own, and closing works (measured in Chrome 159). WebKit (Safari, the Mac app) runs it in the page's:
  the window stands still until the tab or the app is closed. No page can prevent that. Nothing opens the file again by itself afterwards.
