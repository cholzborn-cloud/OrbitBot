// Dictation has two places: the server (speech input installed there) and this Mac (the Mac app's own recognition).
// Settings > "Diktieren" chooses; the chat asks dictationSource() which one to use. A browser only knows the server.
import { hasNative, nativeInvoke, store } from './app.js';
import { t } from './i18n.js';

let mac = null; // {supported, state: 'absent'|'installing'|'ready'|'error', progress, error}; null: not asked or unknown

/** 'server' or 'mac', the setting `dictationOn`; null: not chosen yet. */
export function dictationChoice() {
  const value = store.get().appSettings?.dictationOn;
  return ['server', 'mac'].includes(value) ? value : null;
}
export const macDictation = () => mac;
const macReady = () => mac?.supported === true && mac.state === 'ready';

/** Asks the Mac app again; a Mac app without the command (or no Mac) leaves null. */
export async function refreshMacDictation() {
  if (!hasNative()) return null;
  const before = JSON.stringify(mac);
  try { mac = await nativeInvoke('dictation_state'); } catch { mac = null; }
  if (JSON.stringify(mac) !== before) window.dispatchEvent(new CustomEvent('orbit:dictation'));
  return mac;
}

/** Which of the two does the next dictation; null: neither. A chosen "mac" is binding, ready or not: the audio then
 *  never goes to the server. Otherwise the server if it can, else this Mac. */
export function dictationSource(serverReady) {
  if (dictationChoice() === 'mac') return 'mac';
  if (serverReady) return 'server';
  return macReady() ? 'mac' : null;
}

const base64 = blob => new Promise((resolve, reject) => {
  const reader = new FileReader();
  reader.onload = () => resolve(String(reader.result).split(',')[1] || '');
  reader.onerror = () => reject(reader.error);
  reader.readAsDataURL(blob);
});
/** `{text, partial?, notice?}` of a recording, recognised on this Mac (partial: only a part came through). Waits for the Mac's state; throws if it cannot do it. */
export async function transcribeOnMac(blob, lang) {
  await refreshMacDictation();
  if (!macReady()) {
    throw Object.assign(new Error(mac?.error || t('Diktieren auf diesem Mac ist gerade nicht bereit.', 'Dictation on this Mac is not ready right now.')), { dictationSettings: true });
  }
  const answer = await nativeInvoke('dictation_transcribe', { audio: await base64(blob), mime: blob.type || 'audio/webm', lang });
  return { ...answer, text: String(answer?.text || '') };
}
