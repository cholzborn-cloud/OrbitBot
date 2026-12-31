import './orbi-core.js';
import { expect, it } from 'vitest';
import { secondsText, sizeText } from '../../../crates/server/assets/dictation-page.js';

it('says how long a try took, one second in the singular', () => {
  expect(secondsText(1)).toBe('1 Sekunde');
  expect(secondsText(0.2)).toBe('0,2 Sekunden');
  expect(secondsText(1.4)).toBe('1,4 Sekunden');
});

it('counts bytes as macOS does', () => {
  expect(sizeText(740363168)).toBe('740 MB');
  expect(sizeText(2352361856)).toBe('2,4 GB');
});
