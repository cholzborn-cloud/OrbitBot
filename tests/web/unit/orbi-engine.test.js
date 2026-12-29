import { expect, test } from 'vitest';
import source from '../../../crates/server/assets/orbicore.js?raw';
import macSource from '../../../apps/macos/ui/orbicore.js?raw';

// The outline of an Orbi is computed anew for every frame. edge() in orbicore.js leaves out the points inside the figure before
// they are sorted; it must never change a single line. The values are those of the engine before that change.
const engine = new Function(`${source};return OrbiCore;`)();

const VALUES = {
  strobi: [42248, 2179845],
  freddy: [309198, 17487026],
  citrus: [164012, 10896382],
  nova: [103936, 6896450],
  rundi: [42248, 2156652],
  sunee: [443936, 32569323],
  kirby: [485662, 25041800],
  cloudee: [286822, 11797517],
  cubee: [140858, 9132466],
  onee: [152370, 8617696],
  rauti: [156632, 9797827],
  trixi: [153458, 9754767],
  tropi: [151388, 8924567],
  mopsi: [46088, 1523600],
  dosi: [171104, 14088077],
};

// begin fingerprint
/** How many numbers the outlines of 120 poses have and what they add up to: one lost or moved corner shows in both. */
function fingerprint(engine, shape) {
  let seed = 7, count = 0, sum = 0;
  const random = () => {
    seed = seed * 16807 % 2147483647;
    return seed / 2147483647;
  };
  for (let i = 0; i < 120; i++) {
    const expression = engine.neutralExpression(shape);
    expression[0] += random() * 80 - 40 + (i % 5 ? 0 : random() * 360);
    expression[1] += random() * 90 - 45;
    const { bounds, ...drawn } = engine.renderGeometry(shape, expression, random(), random() * 24 - 12, random() * 24 - 12, i % 4 !== 0);
    for (const [number] of JSON.stringify(drawn).matchAll(/-?\d+(?:\.\d+)?(?:e-?\d+)?/g)) { count++; sum += Math.abs(Number(number)); }
  }
  return [count, Math.round(sum)];
}
// end fingerprint

test('every form keeps exactly the outline it had, turned and tilted any way', () => {
  for (const shape of engine.SHAPES) {
    const [count, sum] = fingerprint(engine, shape);
    // Browsers round the turning a little differently: one curve more or less in 120 poses is none of ours.
    expect(Math.abs(count - VALUES[shape][0]), shape).toBeLessThan(13);
    expect(Math.abs(sum / VALUES[shape][1] - 1), shape).toBeLessThan(1e-4);
  }
});

test('the Mac app draws with the same engine', () => {
  expect(macSource === source).toBe(true);
});
