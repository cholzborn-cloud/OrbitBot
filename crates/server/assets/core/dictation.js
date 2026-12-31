// Dictation has two places: the server (speech input installed there) and this Mac (the Mac app's own recognition).
// Settings > "Diktieren" chooses; the chat asks dictationSource() which one to use. A browser only knows the server.
import { hasNative, nativeInvoke, store, toast } from './app.js';
import { t } from './i18n.js';

let mac = null; // {supported, state: 'absent'|'installing'|'ready'|'error', progress, error}; null: not asked or unknown
let again = 0;

/** 'server' or 'mac', the setting `dictationOn`; null: not chosen yet. */
export function dictationChoice() {
  const value = store.get().appSettings?.dictationOn;
  return ['server', 'mac'].includes(value) ? value : null;
}
export const macDictation = () => mac;
// `retry`: the error came from the last recording (dictation switched off in macOS); only another try finds out if it still holds.
const macReady = () => mac?.supported === true && (mac.state === 'ready' || (mac.state === 'error' && mac.retry === true));
/** Why this Mac cannot dictate right now, else null. Asks the Mac app first. */
export async function macDictationProblem() {
  await refreshMacDictation();
  if (!hasNative()) return t('Diktieren steht auf „Auf diesem Mac“. Das geht nur in der Mac-App.', 'Dictation is set to “On this Mac”. That only works in the Mac app.');
  return macReady() ? null : mac?.error || t('Diktieren auf diesem Mac ist noch nicht eingerichtet.', 'Dictation on this Mac is not set up yet.');
}

// The numbers of a running download are no change of the state: the chat need not follow every megabyte.
export const known = state => JSON.stringify(state, (key, value) => (key === 'loaded' || key === 'free' ? undefined : value));
/** Asks the Mac app again; a Mac app without the command (or no Mac) leaves null. */
export async function refreshMacDictation() {
  if (!hasNative()) return null;
  const before = known(mac);
  try { mac = await nativeInvoke('dictation_state'); } catch { mac = null; }
  // While a model loads or macOS asks about Apple's recognition, it goes on asking, whatever page is open: only so does the
  // chat learn that this Mac can dictate now.
  clearTimeout(again);
  if (mac?.state === 'installing' || mac?.models?.some(model => ['loading', 'checking'].includes(model.state))) again = setTimeout(refreshMacDictation, 3000);
  if (known(mac) !== before) window.dispatchEvent(new CustomEvent('orbit:dictation'));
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
/** `{text, by?, partial?, notice?, fallback?}` of a recording, recognised on this Mac. `partial`: only a part came through;
 *  `by`: the model that did it; `fallback`: a sentence that Apple stood in for the chosen model, and why. */
export async function recognizeOnMac(blob, lang) {
  const answer = await nativeInvoke('dictation_transcribe', { audio: await base64(blob), mime: blob.type || 'audio/webm', lang });
  return { ...answer, text: String(answer?.text || '') };
}
/** The same for the chat: waits for the Mac's state, throws if it cannot do it, and says when Apple stood in. */
export async function transcribeOnMac(blob, lang) {
  const problem = await macDictationProblem();
  if (problem) throw Object.assign(new Error(problem), { dictationSettings: true });
  const answer = await recognizeOnMac(blob, lang);
  if (answer.fallback) toast(answer.fallback, true);
  return answer;
}
