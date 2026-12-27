// Files that have not arrived on the Mac yet, as rows for the settings. The buttons are the only
// things that stop or delete such a move.
import { t } from './i18n.js';

const size = bytes => bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;

export function macMoveRows(moves) {
  return (Array.isArray(moves) ? moves : []).map(({ id, orbi, name, size: bytes, state, note }) => ({
    id,
    title: name,
    text: [`${orbi ?? t('Gelöschter Orbi', 'Deleted Orbi')} · ${size(bytes)}`,
      note || (state === 'verified' ? t('Schon auf dem Mac, wird noch aufgeräumt.', 'On your Mac, still tidying up.') : t('Wartet auf den Mac.', 'Waiting for your Mac.'))],
    actions: orbi == null
      ? [['retry', t('Auf dem Mac sichern', 'Save to Mac'), 'primary'], ['delete', t('Löschen', 'Delete'), 'danger quiet']]
      : [['retry', t('Erneut versuchen', 'Try again'), ''], ['cancel', t('Abbrechen', 'Cancel'), 'quiet']],
  }));
}
