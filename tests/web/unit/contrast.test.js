import { describe, expect, it } from 'vitest';
import block from '../../../crates/server/assets/core/code-block.css?raw';
import css from '../../../crates/server/assets/core/markdown.css?raw';

const light = hex => [1, 3, 5].map(at => parseInt(hex.slice(at, at + 2), 16) / 255).map(c => (c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4)).reduce((sum, c, at) => sum + c * [.2126, .7152, .0722][at], 0);
const contrast = (a, b) => { const [low, high] = [light(a), light(b)].sort((x, y) => x - y); return (high + .05) / (low + .05); };

describe('code in a chat answer', () => {
  it('comments keep 4.5 : 1 on the box they stand in, light and dark', () => {
    const [day, night] = [...css.matchAll(/--code-c: (#[0-9a-f]{6})/g)].map(match => match[1]);
    expect(contrast(day, '#f5f5f5')).toBeGreaterThanOrEqual(4.5);
    expect(contrast(night, '#1f1f1f')).toBeGreaterThanOrEqual(4.5);
  });
  it('every colour of the light code block keeps 4.5 : 1 on its grey box', () => {
    const line = /--code-k: #cf222e[^\n]*/.exec(block)[0];
    for (const [, name, colour] of line.matchAll(/--code-(\w): (#[0-9a-f]{6})/g)) expect(contrast(colour, '#eeeeee'), name).toBeGreaterThanOrEqual(4.5);
  });
});
