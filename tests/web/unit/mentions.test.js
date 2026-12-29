import { describe, expect, it } from 'vitest';
import { namesAsMentions, pillify } from '../../../crates/server/assets/core/mentions.js';

const bots = [{ id: 'a', name: 'Nova' }, { id: 'b', name: 'Orbi Zwei' }];
const botPill = bot => `<b class="chat-brand">${bot.name}</b>`;
const run = (html, extra = {}) => pillify(html, { bots, plugins: [{ name: 'Notion' }], botPill, ...extra });

describe('mention pills', () => {
  it('turns @Name into the pill, case-insensitive, also for names with a space and for plugins', () => {
    expect(run('<p>Hi @nova!</p>')).toBe('<p>Hi <b class="chat-brand">Nova</b>!</p>');
    expect(run('<p>@Orbi Zwei fragen</p>')).toBe('<p><b class="chat-brand">Orbi Zwei</b> fragen</p>');
    expect(run('<p>@Notion</p>')).toBe('<p><span class="chat-brand"><span>Notion</span></span></p>');
  });
  it('a plain word is never a pill, even when it equals an Orbi name', () => {
    expect(run('<p>Nova hat geantwortet</p>')).toBe('<p>Nova hat geantwortet</p>');
    const brain = [{ id: 'c', name: 'Brain' }];
    expect(pillify('<p>dein Brain ist verbunden, Second Brain</p>', { bots: brain, plugins: [], botPill })).toBe('<p>dein Brain ist verbunden, Second Brain</p>');
    expect(pillify('<p>@Brain fragen</p>', { bots: brain, plugins: [], botPill })).toBe('<p><b class="chat-brand">Brain</b> fragen</p>');
  });
  it('an explicit @Name is a pill every time', () => {
    const pill = '<b class="chat-brand">Nova</b>';
    expect(run('<p>@Nova und Nova, @Nova</p>')).toBe(`<p>${pill} und Nova, ${pill}</p>`);
  });
  it('leaves code, pre, links, buttons and existing pills alone', () => {
    const html = '<p><code>@Nova</code> <a href="https://example.com">@Nova</a> <span class="chat-brand">Nova</span></p><pre><code>Nova @Nova</code></pre>';
    expect(run(html)).toBe(html);
  });
  it('does not match an address and keeps unknown names and the markup intact', () => {
    expect(run('<p>mail@nova.example.com und @Unbekannt</p>')).toBe('<p>mail@nova.example.com und @Unbekannt</p>');
    expect(run('<p>Mails von <strong>@nova.example</strong>, frag @Nova.</p>')).toBe('<p>Mails von <strong>@nova.example</strong>, frag <b class="chat-brand">Nova</b>.</p>');
    expect(run('<p>a &amp; @Nova &lt;b&gt;</p>')).toBe('<p>a &amp; <b class="chat-brand">Nova</b> &lt;b&gt;</p>');
    expect(pillify('<p>@Nova</p>', { bots: [], plugins: [], botPill })).toBe('<p>@Nova</p>');
  });
});

describe('the asked Orbi in the asker\'s handoff sentence', () => {
  it('becomes a mention once, as a whole word, and an existing @mention stays as it is', () => {
    expect(namesAsMentions('Das ist Schulkram, also geb ich\'s an Schule weiter.', ['Schule'])).toBe('Das ist Schulkram, also geb ich\'s an @Schule weiter.');
    expect(namesAsMentions('Ich frag Bea und Nova, Bea zuerst.', ['Bea', 'Nova'])).toBe('Ich frag @Bea und @Nova, Bea zuerst.');
    expect(namesAsMentions('Ich frag @Bea gleich.', ['Bea'])).toBe('Ich frag @Bea gleich.');
    expect(namesAsMentions('Beate weiß es.', ['Bea'])).toBe('Beate weiß es.');
    expect(namesAsMentions('Frag C++ (Bot)?', ['C++ (Bot)'])).toBe('Frag @C++ (Bot)?');
    expect(namesAsMentions('', ['Bea'])).toBe('');
  });
});
