// Picture stand-ins for the galleries (no photos in Git). No imports, so Vitest can load it too.
/** Picture stand-in (an SVG data URL): no photos in Git, same role as HeroUI's demo images. */
export function art(a, b, shape = 'circle') {
  const body = {
    circle: '<circle cx="50" cy="44" r="22" fill="#fff" opacity=".85"/>',
    shoe: '<path d="M14 58 C20 40 34 38 44 44 L60 52 C74 56 86 56 88 66 L88 72 L14 72Z" fill="#fff" opacity=".9"/>',
    head: '<path d="M28 60 a22 22 0 0 1 44 0" fill="none" stroke="#fff" stroke-width="7" opacity=".9"/><rect x="22" y="56" width="12" height="18" rx="5" fill="#fff"/><rect x="66" y="56" width="12" height="18" rx="5" fill="#fff"/>',
    bottle: '<rect x="40" y="18" width="20" height="10" rx="3" fill="#fff"/><rect x="34" y="28" width="32" height="50" rx="10" fill="#fff" opacity=".9"/>',
    room: '<rect x="14" y="50" width="72" height="22" rx="4" fill="#fff" opacity=".9"/><rect x="18" y="38" width="24" height="14" rx="4" fill="#fff" opacity=".7"/><rect x="58" y="22" width="22" height="18" rx="2" fill="#fff" opacity=".5"/>',
    lamp: '<path d="M38 22 L62 22 L70 44 L30 44Z" fill="#fff" opacity=".9"/><rect x="48" y="44" width="4" height="26" fill="#fff"/><rect x="36" y="70" width="28" height="5" rx="2" fill="#fff"/>',
    bowl: '<path d="M20 44 h60 a30 26 0 0 1 -60 0z" fill="#fff" opacity=".9"/><circle cx="40" cy="38" r="6" fill="#fff" opacity=".7"/><circle cx="56" cy="36" r="7" fill="#fff" opacity=".6"/>',
    city: '<rect x="12" y="40" width="16" height="40" fill="#fff" opacity=".8"/><rect x="32" y="24" width="18" height="56" fill="#fff" opacity=".9"/><rect x="54" y="34" width="14" height="46" fill="#fff" opacity=".7"/><rect x="72" y="46" width="16" height="34" fill="#fff" opacity=".85"/>',
    tower: '<path d="M50 12 L62 80 L38 80Z" fill="#fff" opacity=".9"/><rect x="40" y="44" width="20" height="4" fill="#fff"/>',
    plane: '<path d="M14 50 L86 38 L88 44 L56 52 L44 74 L38 74 L44 54 L22 58 L18 66 L13 66Z" fill="#fff" opacity=".9"/>',
  }[shape] || '';
  const id = `g${a.slice(1)}${b.slice(1)}`;
  return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 90" preserveAspectRatio="xMidYMid slice"><defs><linearGradient id="${id}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${a}"/><stop offset="1" stop-color="${b}"/></linearGradient></defs><rect width="100" height="90" fill="url(#${id})"/>${body}</svg>`)}`;
}
