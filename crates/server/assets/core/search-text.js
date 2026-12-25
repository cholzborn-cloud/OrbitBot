// The text side of the global search (search.js): how a query matches a row and which letters it marks. No DOM, no state.

/** Lower case without accents; ß stays ß. Keeps the length (an emoji stays two code units), so a found index marks the same spot in the original text. */
const normal = value => {
  let output = '';
  for (const character of String(value || '')) {
    const lower = character.toLocaleLowerCase('de');
    const folded = lower.normalize('NFD').replace(/[̀-ͯ]/g, '').slice(0, 1) || lower;
    output += folded.length === character.length ? folded : character;
  }
  return output;
};
const words = value => value.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
/** Compares "strasse" and "Straße" as one word: ß is written as ss. Only ß and ss are equal; "dass" stays apart from "das" and "muss" from "Musik". Only for comparing; marks map back through foldWithMap(). */
const fold = value => value.replace(/ß/g, 'ss');
/** `text` with ß as ss, and for each folded position the position in `text`, so a hit in the folded text marks the right letters of `text`. */
function foldWithMap(text) {
  let folded = '';
  const map = [];
  for (let index = 0; index < text.length; index++) {
    const piece = text[index] === 'ß' ? 'ss' : text[index];
    for (const letter of piece) {
      map.push(index);
      folded += letter;
    }
  }
  return { folded, map };
}
/** The letters of `text` behind the folded range [start, end): a mark that ends inside a ß takes the whole ß. */
const back = (map, start, end) => [map[start], map[end - 1] + 1];

function near(a, b) {
  if (a === b) return true;
  const difference = a.length - b.length;
  if (Math.abs(difference) > 1) return false;
  let index = 0;
  while (index < a.length && index < b.length && a[index] === b[index]) index++;
  if (index === a.length || index === b.length) return true;
  if (!difference) {
    if (a.slice(index + 1) === b.slice(index + 1)) return true;
    return a[index] === b[index + 1] && a[index + 1] === b[index] && a.slice(index + 2) === b.slice(index + 2);
  }
  return difference > 0 ? a.slice(index + 1) === b.slice(index) : a.slice(index) === b.slice(index + 1);
}

/** How many letters at the start of `word` are `query` with one typo, 0 when none: the same length first, then one letter more or less, so a letter left out or typed twice early in a longer word is forgiven too ("fusball" finds "Fußballtrainer"). */
function nearStart(query, word) {
  if (near(query, word.slice(0, query.length))) return Math.min(query.length, word.length);
  for (const length of [query.length + 1, query.length - 1]) {
    if (length <= word.length && near(query, word.slice(0, length))) return length;
  }
  return 0;
}

/** A typo is forgiven (fuzzy) only in names and synonym lists; free text such as an Orbi's job or a routine's instruction must contain the word, or "hilfe" finds every "hilft". */
function wordScore(query, word, fuzzy = true) {
  query = fold(query);
  word = fold(word);
  if (word === query) return 100;
  if (word.startsWith(query)) return 80 - Math.min(20, word.length - query.length);
  if (query.length >= 3 && word.includes(query)) return 45;
  if (fuzzy && query.length >= 4 && nearStart(query, word)) return 30;
  if (fuzzy && query.length >= 4 && near(query, word)) return 28;
  return 0;
}

const fieldScore = (query, fields, fuzzy) => fields.reduce((best, word) => Math.max(best, wordScore(query, word, fuzzy)), 0);

/** Where each token is in `title`, as wordScore() finds it: at the start of a word first ("py" marks "Python", not "Hap|py|"), inside a word only from three letters on, a typo only when `fuzzy`. */
export function markings(title, tokens, fuzzy = true) {
  const { folded, map } = foldWithMap(normal(title));
  const found = [];
  for (const token of tokens) {
    const needle = fold(token);
    if (!needle) continue;
    const start = new RegExp(`(?:^|[^\\p{L}\\p{N}])${needle}`, 'u').exec(folded);
    let at = start ? start.index + start[0].length - needle.length : -1;
    if (at < 0 && needle.length >= 3) at = folded.indexOf(needle);
    if (at >= 0) { found.push(back(map, at, at + needle.length)); continue; }
    if (!fuzzy || needle.length < 4) continue;
    // The same typo rules as wordScore(): the start of a word, else the whole word.
    const regex = /[\p{L}\p{N}]+/gu;
    for (let match = regex.exec(folded); match; match = regex.exec(folded)) {
      const word = match[0];
      const length = nearStart(needle, word) || (near(needle, word) ? word.length : 0);
      if (length) { found.push(back(map, match.index, match.index + length)); break; }
    }
  }
  found.sort((a, b) => a[0] - b[0]);
  return found.reduce((merged, range) => {
    const last = merged[merged.length - 1];
    if (last && range[0] <= last[1]) last[1] = Math.max(last[1], range[1]);
    else merged.push([...range]);
    return merged;
  }, []);
}

export function score(candidate, text) {
  const tokens = words(fold(normal(text)));
  if (!tokens.length) {
    if (!String(text || '').trim()) return { points: candidate.priority || 0, marks: [] };
    const marks = phraseMarks(candidate.title, text); // only signs ("🙂", "???"): a name that holds them, not everything
    return marks.length ? { points: 80 + (candidate.priority || 0) * .5, marks } : null;
  }
  const title = fold(normal(candidate.title));
  const titleWords = words(title), keywords = (candidate.keywords || []).flatMap(item => words(fold(normal(item)))), subtitle = words(fold(normal(candidate.subtitle)));
  const detail = words(fold(normal(candidate.detail)));
  const full = fold(normal(text).trim());
  let points = 0;
  const inSubtitle = [], inDetail = [];
  for (const token of tokens) {
    const shown = Math.max(fieldScore(token, titleWords) * 3, fieldScore(token, subtitle));
    const hidden = fieldScore(token, detail, false) * 2;
    const value = Math.max(shown, fieldScore(token, keywords) * 2, hidden);
    if (!value) return null;
    if (fieldScore(token, subtitle)) inSubtitle.push(token);
    if (!shown && hidden) inDetail.push(token);
    points += value;
  }
  if (title === full) points += 400;
  else if (title.startsWith(full)) points += 200;
  else if (title.includes(full)) points += 80;
  // A hit found in text the row does not show (the job, the instruction) shows that text, with the word marked, so the reason is visible.
  // A routine keeps its Orbi in front ("Mail-Orbi: …instruction"), so equal instructions of two Orbis stay apart and a hit in the Orbi's name stays marked.
  let line = { text: candidate.subtitle || '', marks: markings(candidate.subtitle || '', inSubtitle) };
  if (inDetail.length) {
    const prefix = candidate.owner ? `${candidate.owner}: ` : '';
    const found = excerpt(candidate.detail, markings(candidate.detail, inDetail, false));
    line = { text: prefix + found.text, marks: [...markings(prefix, inSubtitle), ...found.marks.map(([start, end]) => [start + prefix.length, end + prefix.length])] };
  }
  return { points: points + (candidate.priority || 0) * .5, marks: markings(candidate.title, tokens), line };
}

const LEAD = 24, LINE = 240;
/** A line that starts a few words before its first mark, so a hit deep in a long text is not cut off by the ellipsis. */
export function excerpt(value, marks) {
  let text = String(value || ''), shift = 0;
  const first = marks[0]?.[0] ?? 0;
  if (first > LEAD + 16) {
    const space = text.lastIndexOf(' ', first - LEAD);
    let start = space > 0 ? space : first - LEAD;
    if (/[\udc00-\udfff]/.test(text[start] || '')) start--;
    text = `…${text.slice(start)}`;
    shift = 1 - start;
  }
  let kept = text.length;
  if (text.length > LINE) {
    kept = /[\ud800-\udbff]/.test(text[LINE - 1]) ? LINE - 1 : LINE; // never half an emoji
    text = `${text.slice(0, kept)}…`;
  }
  // A mark ends where the kept text ends, never on the ellipsis.
  return { text, marks: marks.map(([start, end]) => [start + shift, Math.min(end + shift, kept)]).filter(([start, end]) => start < end) };
}

/** Where the server's hit is: it matches the whole query as one piece, ignoring case. */
export function phraseMarks(text, phrase) {
  const needle = normal(phrase).trim();
  const index = needle ? normal(text).indexOf(needle) : -1;
  return index < 0 ? [] : [[index, index + needle.length]];
}
