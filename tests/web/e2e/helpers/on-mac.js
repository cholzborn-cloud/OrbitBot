// OrbitBot straight on the Mac (ADR 38), as the screens see it: `computer` and `can` of GET /api/state. The test server
// runs on COMPUTER=local, so both are put into its real answer.
export const MAC_CAN = { liveScreen: false, teach: false, pay: 'self', speech: false, commandServers: false, browser: false };

/** `can` null: a server too old to say what it can do. */
export async function onMac(page, { can = MAC_CAN, computer = 'mac', state = {} } = {}) {
  await page.route(url => url.pathname === '/api/state', async route => {
    const body = await (await route.fetch()).json();
    delete body.can;
    await route.fulfill({ json: { ...body, computer, speech: true, ...state, ...(can ? { can } : {}) } });
  });
}

export const PAY_CARD = {
  kind: 'payCard', orderId: 'o1', status: 'pending', shop: 'Kaffeeshop', domain: 'shop.example', items: 'Kaffeebohnen 1 kg',
  totalCents: 1290, currency: 'EUR', total: '12,90 €', address: 'Test User, Teststraße 1, 10115 Berlin',
};
/** The card shop/pay_a.rs `show_handoff` posts after it. `screen` is true there on every computer that is not local. */
export const PAY_HANDOFF = {
  kind: 'handoff', orderId: 'o1', screen: true, options: ['Erledigt', 'Gerade nicht'],
  question: 'Bezahl bei shop.example im Browser. Prüf: Gesamt 12,90 € bei shop.example. Tipp danach auf Erledigt.',
};

/** Shows `cards` as the only messages of every chat. Change the list, then send the page `orbit:resync` or reload it. */
export async function showCards(page, cards) {
  await page.route(url => /\/api\/bots\/[^/]+\/messages$/.test(url.pathname) && !url.search, route => {
    if (route.request().method() !== 'GET') return route.continue();
    const botId = new URL(route.request().url()).pathname.split('/')[3];
    return route.fulfill({ json: cards.map((card, index) => ({ id: index + 1, botId, role: 'card', text: '', card, at: Date.now() - (cards.length - index) * 60000, status: 'done' })) });
  });
}
export const openSettings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);
