// Archived chats (the server setting `archived`, docs/api.md): chat key -> the time of the chat's newest
// message when it was archived. The chat leaves the sidebar but stays in the search; a newer message
// brings it back by itself, so nothing has to clear the mark. Pure functions: sidebar.js and orbis.js
// pass in what they know about the chats.

/** The archive marks of the settings, always an object. */
export const archiveOf = settings => {
  const value = settings?.archived;
  return value && typeof value === 'object' && !Array.isArray(value) ? value : {};
};

/** A chat whose newest message (`lastAt`, ms; 0 without messages) is not newer than its mark is archived. */
export const isArchivedIn = (archived, key, lastAt) => {
  const at = archived?.[key];
  return typeof at === 'number' && (Number(lastAt) || 0) <= at;
};

/** The marks with `key` archived at `lastAt` (or restored, `archive` false). A new object: the server gets the whole list. */
export function withArchive(archived, key, archive, lastAt = 0) {
  const next = { ...archiveOf({ archived }) };
  if (archive) next[key] = Math.max(0, Math.round(Number(lastAt) || 0));
  else delete next[key];
  return next;
}

// The sidebar knows each chat's newest message (live events included) and lends that here, so the
// chat menu (orbis.js) names the same state the sidebar shows.
let newestOf = () => 0;
export const useNewestMessage = fn => { newestOf = fn; };
/** Whether the chat `key` is archived right now. */
export const isArchived = (archived, key) => isArchivedIn(archived, key, newestOf(key));
