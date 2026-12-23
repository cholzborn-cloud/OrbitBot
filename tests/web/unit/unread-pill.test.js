import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createUnreadPill, labelFor } from '../../../crates/server/assets/core/unread-pill.js';

let host, feed, pill, jumps;
const frame = () => new Promise(resolve => requestAnimationFrame(() => resolve()));
const idle = () => frame().then(frame).then(frame);

beforeEach(() => {
  host = document.createElement('section');
  host.style.cssText = 'position:relative;width:400px;height:300px';
  feed = document.createElement('div');
  feed.style.cssText = 'height:300px;overflow:auto';
  feed.innerHTML = Array.from({ length: 30 }, (_, i) => `<p data-message-id="${i + 1}" style="height:60px;margin:0">m${i + 1}</p>`).join('');
  host.append(feed);
  document.body.append(host);
  jumps = 0;
  pill = createUnreadPill({ feed, host, onJump: () => { jumps += 1; } });
  pill.chat('bot:1');
});
afterEach(() => host.remove());

const open = () => pill.root.dataset.open === 'true';
const jump = () => pill.root.querySelector('[data-unread-jump]');
const label = () => pill.root.querySelector('[data-unread-label]').textContent;
const scrollUp = () => { feed.scrollTop = 0; };
const toBottom = () => { feed.scrollTop = feed.scrollHeight; };
const clickReduced = element => { document.documentElement.dataset.motion = 'reduce'; element.click(); delete document.documentElement.dataset.motion; };

describe('unread pill', () => {
  it('uses singular and plural', () => {
    expect(labelFor(1)).toBe('1 neue Nachricht');
    expect(labelFor(3)).toBe('3 neue Nachrichten');
  });

  it('stays hidden while the feed is at the bottom', () => {
    toBottom();
    pill.arrived('bot:1', 31);
    expect(open()).toBe(false);
    expect(pill.count).toBe(0);
  });

  it('counts arrivals while scrolled up and shows the count in a polite live label', () => {
    scrollUp();
    pill.arrived('bot:1', 31);
    expect(open()).toBe(true);
    expect(label()).toBe('1 neue Nachricht');
    pill.arrived('bot:1', 32); pill.arrived('bot:1', 33);
    expect(label()).toBe('3 neue Nachrichten');
    expect(pill.root.querySelector('[data-unread-label]').getAttribute('aria-live')).toBe('polite');
    expect(jump().tagName).toBe('BUTTON');
    expect(jump().getAttribute('aria-label')).toBe('3 neue Nachrichten');
  });

  it('is a plain arrow while the end is out of sight, and goes to the end', async () => {
    scrollUp();
    await idle();
    expect(open()).toBe(true);
    expect(pill.root.hasAttribute('data-count')).toBe(false);
    expect(jump().getAttribute('aria-label')).toBe('Zum Ende des Chats');
    clickReduced(jump());
    await idle();
    expect(feed.scrollHeight - feed.scrollTop - feed.clientHeight).toBeLessThan(2);
    expect(open()).toBe(false);
  });

  it('glides after the end while the chat still grows, and lets go when the user scrolls', async () => {
    scrollUp();
    await idle();
    jump().click();
    expect(pill.gliding).toBe(true);
    feed.firstElementChild.style.height = '900px';
    await expect.poll(() => pill.gliding, { timeout: 3000 }).toBe(false);
    expect(feed.scrollHeight - feed.scrollTop - feed.clientHeight).toBeLessThan(2);
    scrollUp();
    await idle();
    jump().click();
    await frame();
    feed.dispatchEvent(new Event('wheel'));
    expect(pill.gliding).toBe(false);
    const kept = feed.scrollTop;
    await idle();
    expect(feed.scrollTop).toBe(kept);
  });

  it('a click scrolls to the first unread message', async () => {
    scrollUp();
    pill.arrived('bot:1', 20); pill.arrived('bot:1', 21);
    clickReduced(jump());
    expect(pill.count).toBe(0);
    expect(jumps).toBe(1);
    await idle();
    const top = feed.querySelector('[data-message-id="20"]').getBoundingClientRect().top - feed.getBoundingClientRect().top;
    expect(top).toBeGreaterThan(0);
    expect(top).toBeLessThan(120);
  });

  it('a reply folded into a handoff line jumps to that line', async () => {
    feed.querySelector('[data-message-id="20"]').dataset.handoffIds = '7 8';
    scrollUp();
    pill.arrived('bot:1', 999, 8);
    clickReduced(jump());
    await idle();
    const top = feed.querySelector('[data-message-id="20"]').getBoundingClientRect().top - feed.getBoundingClientRect().top;
    expect(top).toBeGreaterThan(0);
    expect(top).toBeLessThan(120);
  });

  it('falls back to the bottom when the first unread message is not in the feed', async () => {
    scrollUp();
    pill.arrived('bot:1', 999);
    clickReduced(jump());
    await idle();
    expect(feed.scrollHeight - feed.scrollTop - feed.clientHeight).toBeLessThan(2);
  });

  it('reaching the bottom hides it and resets the count', async () => {
    scrollUp();
    pill.arrived('bot:1', 31);
    toBottom();
    await idle();
    expect(open()).toBe(false);
    expect(pill.count).toBe(0);
  });

  it('switching the chat resets the count, the same chat again keeps it', () => {
    scrollUp();
    pill.arrived('bot:1', 31); pill.arrived('bot:1', 32);
    pill.chat('bot:2');
    expect(pill.root.hasAttribute('data-count')).toBe(false);
    expect(pill.count).toBe(0);
    pill.arrived('bot:2', 40);
    pill.chat('bot:2');
    expect(pill.count).toBe(1);
  });
});
