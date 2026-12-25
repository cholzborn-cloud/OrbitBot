import { expect, it } from 'vitest';
import { inEnglish } from './language.js';

// draft-card.test.js in English.
const { germanError } = await inEnglish(() => import('../../../crates/server/assets/core/ui.js'));
const reason = (message, code) => germanError({ message, code }, 'AGAIN');

it('why a draft did not go out, in English', () => {
  const unclear = 'Unklar, ob gesendet. Schau erst in deinen Gesendet-Ordner, bevor du es noch einmal sendest.';
  for (const code of ['send_unclear', undefined]) expect(reason(unclear, code)).toMatch(/^Unclear whether it was sent\./);
  expect(reason('No connected mail account can send this draft', 'no_sender')).toContain('Connect Gmail or Outlook under Settings → Plugins');
  expect(reason('No connected plugin can send this WhatsApp draft yet', 'no_sender')).toMatch(/Copy the text/);
  expect(reason('Diese Aktion kann nur eine Datei senden', 'draft_attachments_unsupported')).toBe('This action can send only one file. Remove the others and send again.');
  expect(reason('Diese Aktion kann keine Anhänge senden', 'draft_attachments_unsupported')).toMatch(/^This action cannot send attachments\./);
});
