// Test files run side by side in one browser and share one localStorage. A file that needs the English UI must not write
// 'orbit.lang' there: another file loading the UI texts at that moment would turn English too and fail on German texts.
// `Storage.prototype` belongs to this file's own window, so a patch here is seen by this file only.
export async function inEnglish(load) {
  const original = Storage.prototype.getItem;
  Storage.prototype.getItem = function (key) { return key === 'orbit.lang' ? 'en' : original.call(this, key); };
  try { return await load(); } finally { Storage.prototype.getItem = original; }
}
