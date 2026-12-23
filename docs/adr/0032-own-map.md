# ADR 32: The server draws the map

Date: 2026-12-18. Status: accepted. Replaces D11 of [ADR 29](0029-step-7-scope.md).

## Context

The map in the chat was a grid of OpenStreetMap raster tiles. The maintainer found it ugly and asked for the most
beautiful map possible, always visible in the places card, with a small photo card at every place and a large view with
everything. Raster tiles come in one look, are blurred on sharp screens and cannot follow the dark theme. The pretty
raster maps (CARTO and others) need a key or forbid this use.

## Decision

- The data are the vector tiles of [OpenFreeMap](https://openfreemap.org): OpenStreetMap data in the OpenMapTiles
  schema, free, no key, no limit, commercial use allowed. Credit on every map: "© OpenMapTiles © OpenStreetMap".
- The server reads them and draws one SVG picture per view (`map_render.rs`, `GET /api/map`), light or dark, with names
  that keep clear of the pins. No new dependency: the tile format needs about 150 lines.
- The browser shows an ordinary `<img>` and puts pins and photo cards on it (`core/map-view.js`). It never talks to a map
  service, so the user's address stays hidden.

## Considered

- **MapLibre GL** (BSD): the standard for such maps, about 1 MB of JavaScript with WebGL and a worker. The chat redraws
  its column often, and every map in it would start again and flicker; ADR 3 keeps the browser code thin.
- **Raster tiles with a key:** costs a key the user would have to get, and no own look.

## Consequences

- The style lives in two constants (`LIGHT`, `DARK`); the colour of the land is repeated in `core/tokens.css`
  (`--map-boden`) for the moment before the picture is there.
- The large map asks for a new picture after each move; until then the old one is moved and scaled. The picture is a
  drawing of over a megabyte, which WebKit draws again for every frame when it moves. `core/map-view.js` therefore puts
  it on a canvas once and only shifts that (measured on 2026-12-19: zooming 60 instead of 38 frames a second).
- The large map and the page of a place are one window (`core/map-window.js`); nothing in it opens a second dialog.
  Links to map apps and phone numbers leave through the Mac app's allowlist (`opens_outside` in `access.rs`); which map
  apps are installed, and their icons, says its command `map_apps`. No icon of Apple is in this repository: in a browser
  the button carries the Apple mark of Simple Icons.
