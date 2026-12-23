// watchRows (core/ui.js): a list that is drawn anew shows what changed; the rows glide, a new one is uncovered, a removed one leaves.
import { afterEach, describe, expect, it } from 'vitest';
import { watchRows } from '../../../crates/server/assets/core/ui.js';

const list = document.createElement('div');
const draw = names => { list.innerHTML = names.map(name => `<div class="r" data-id="${name}" style="height:40px">${name}</div>`).join(''); };
const watch = () => watchRows(() => list, '.r', el => el.dataset.id);
const frames = name => list.querySelector(`.r[data-id="${name}"]:not([inert])`).getAnimations().flatMap(a => a.effect.getKeyframes());

afterEach(() => { list.remove(); delete document.documentElement.dataset.motion; });

describe('watchRows', () => {
  it('uncovers a new row and lets the rows below it glide from their old place', () => {
    document.body.append(list); draw(['a', 'b']);
    const play = watch(); draw(['a', 'neu', 'b']); play();
    expect(frames('a')).toEqual([]);
    expect(frames('neu')[0].clipPath).toContain('100%');
    expect(frames('b')[0].translate).toBe('0px -40px');
  });

  it('leaves an inert copy of a removed row, which goes by itself', async () => {
    document.body.append(list); draw(['a', 'b']);
    const play = watch(); draw(['b']); play();
    const copy = list.querySelector('[inert]');
    expect(copy.textContent).toBe('a');
    expect(copy.getAttribute('aria-hidden')).toBe('true');
    expect(frames('b')[0].translate).toBe('0px 40px');
    await expect.poll(() => list.querySelector('[inert]')).toBeNull();
  });

  it('does nothing with reduced motion', () => {
    document.documentElement.dataset.motion = 'reduce';
    document.body.append(list); draw(['a']);
    const play = watch(); draw(['b', 'a']); play();
    expect(list.getAnimations({ subtree: true })).toEqual([]);
  });
});
