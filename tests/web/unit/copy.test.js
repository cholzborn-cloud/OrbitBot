import { describe, expect, it } from 'vitest';

// CUI-05 / CUI-13: one word per concept. These words were retired in favour of one canonical term; they must not come back.
const sources = import.meta.glob('../../../crates/server/assets/*.js', { query: '?raw', import: 'default', eager: true });
const RETIRED = ['Gründlichkeit', 'Nochmal öffnen', 'Orbit wartet', 'KI-Programm', 'KI-Modell', 'Dieser Rechner', 'Eigener Rechner', 'Immer fragen', 'Versuche es noch einmal', 'Versuch’s', 'Erinnerungen', 'Gruppe erstellen', 'Beim Login öffnen', 'Nochmal versuchen', 'ersuch es nochmal', 'eigenen Rechner', 'Dein Profilbild'];

describe('retired words', () => {
  for (const [file, text] of Object.entries(sources)) {
    if (/orbicore|novnc/.test(file)) continue;
    it(`${file.split('/').pop()} uses only the canonical words`, () => {
      // "Erinnerungen" is retired for what an Orbi remembers; here it is the name macOS gives its app and its switch.
      const ours = text.replace("t('Erinnerungen', 'Reminders')", '');
      for (const word of RETIRED) expect(ours, word).not.toContain(word);
    });
  }
});
