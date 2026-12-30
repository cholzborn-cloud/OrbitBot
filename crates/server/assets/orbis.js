// Orbis (Figma 03): right-click and pill menus with the group submenu, the Orbi editor (Formular /
// Anpassen), group editor, delete and computer dialogs, the right panel (two tabs: Aktivität with
// the job, the routines (routines.js), computer and browser; Bibliothek with the files of the chat) and the
// computer dialog (Figma 04.06-04.08, 04.16).
import { api, botById, can, currentBot, groupById, hasNative, macBrowser, nativeInvoke, nav, onServerEvent, onThisMac, putBot, putSavedBot, putGroup, reloadState, selectChat, showFailure, store, toast } from './core/app.js';

export { onServerEvent, selectChat };
import { $, $$, setBusy, closeButton, esc, confirmDialog, modal, germanError, closePops, loadingRing, loadingText } from './core/ui.js';
import { closeMenuAt, createContextMenu, openContextMenu } from './core/context-menu.js';
import { extensionOf, fileSizeLabel, fileThumbnailHtml, forgetThumbnails, observeFileThumbnails, openFilePreview, previewKind } from './core/file-preview.js';
import { openOnMac } from './core/mac-file.js';
import { segmentHtml, hydrateSegment } from './core/segment.js';
import { switchHtml } from './core/cell-switch.js';
import { createCheckboxButtonGroup } from './core/checkbox-button-group.js';
import { svg } from './core/icons.js';
import { isArchived } from './core/archive.js';
import { O, mountAll, orb } from './core/orbi.js';
import { HARNESS_ORDER } from './core/models.js';
import { loadAuth } from './login.js';
import { t, lang, serverText } from './core/i18n.js';

// Figma "Farben": [variable, light value, dark value]. The light value is what the API stores.
const PALETTE = [
  ['rot', '#d93a3d', '#e84447'], ['orange', '#df6521', '#e87031'], ['gelborange', '#cf811e', '#e9993a'],
  ['limette', '#8fb82f', '#a5d046'], ['gruen', '#43a561', '#5ac078'], ['tuerkis', '#43a191', '#55b5a4'],
  ['himmel', '#199ecd', '#32b3e6'], ['blau', '#3378ec', '#3e82f4'], ['indigo', '#4f5ae0', '#626df5'],
  ['violett', '#8152eb', '#895df3'], ['fuchsia', '#b53acb', '#c849e4'], ['pink', '#de3a8e', '#e74897'],
  ['braun', '#8a6038', '#996e42'], ['grau', '#6b7483', '#7d8797'],
];
// German names of the colours (as in the first-start screen) and of the figures, for the labels of the choices.
const COLOR_NAMES = { rot: t('Rot', 'Red'), orange: t('Orange', 'Orange'), gelborange: t('Bernstein', 'Amber'), limette: t('Limette', 'Lime'), gruen: t('Grün', 'Green'), tuerkis: t('Türkis', 'Turquoise'), himmel: t('Himmelblau', 'Sky blue'), blau: t('Blau', 'Blue'), indigo: t('Indigo', 'Indigo'), violett: t('Violett', 'Purple'), fuchsia: t('Fuchsia', 'Fuchsia'), pink: t('Rosa', 'Pink'), braun: t('Braun', 'Brown'), grau: t('Grau', 'Gray') };
const shapeName = shape => shape === 'kirby' ? 'Puffee' : (shape.charAt(0).toUpperCase() + shape.slice(1));
const FORMS = O.SHAPES?.length ? O.SHAPES : ['strobi'];
const PANEL_TABS = [['activity', t('Aktivität', 'Activity')], ['bibliothek', t('Bibliothek', 'Library')]];
const PANES = PANEL_TABS.map(([id]) => id);
// Older callers still open the former panels; they land on the tab that now holds that content.
const PANEL_ALIAS = { overview: 'activity' };
const COMPUTER = [
  // Plain words instead of Docker/SSH (maintainer rule 2026-11-26, overrides Figma).
  ['docker', t('Geschützter Bereich', 'Protected area')], ['local', t('Dieser Computer', 'This computer')], ['ssh', t('Eigener Computer', 'Your own computer')],
];
const dark = () => document.documentElement.dataset.theme !== 'light';
/** Server errors are short English texts or codes; the app shows plain German instead. */
let legacyLooks = {};
try { legacyLooks = JSON.parse(localStorage.getItem('orbi-look') || '{}') || {}; } catch {}
const hash = text => [...text].reduce((value, char) => value * 31 + char.charCodeAt(0) | 0, 7) >>> 0;

/** An Orbi without its own colour (made by another Orbi) still gets a visible one: white would vanish in the light theme. */
const autoColor = id => PALETTE[hash(`${id}`) % (PALETTE.length - 2)][1];

export function lookOf(bot) {
  if (bot?.figure) return { shape: bot.figure, color: bot.color || autoColor(bot.id) };
  const saved = legacyLooks[bot?.id];
  if (saved) return { shape: saved.shape || saved.figure || 'rundi', color: saved.color || autoColor(bot?.id) };
  if (bot?.primary) return { shape: 'strobi', color: '#e74897' };
  return { shape: FORMS[hash(bot?.id || 'orbit') % FORMS.length], color: autoColor(bot?.id) };
}

/** The suggested look of a new Orbi: a pair no other Orbi has, and of those one whose figure and colour are the least used.
    The same rule as `free_look` in db.rs, for an Orbi made by another Orbi. */
export function freeLook(bots, forms = FORMS) {
  const looks = bots.map(lookOf).map(look => ({ shape: look.shape, color: PALETTE.find(entry => entry.includes(look.color?.toLowerCase()))?.[1] || look.color }));
  const count = same => looks.filter(same).length, start = Math.floor(Math.random() * 180);
  const rank = ([f, shape], [c, [, color]]) => [
    count(look => look.shape === shape && look.color === color),
    count(look => look.shape === shape) + count(look => look.color === color),
    (f + start) % forms.length, (c + start) % 12,
  ].reduce((sum, value) => sum * 1000 + value, 0);
  const colors = [...PALETTE.slice(0, -2).entries()];
  const [best] = [...forms.entries()].flatMap(form => colors.map(color => ({ shape: form[1], color: color[1][1], rank: rank(form, color) }))).sort((a, b) => a.rank - b.rank);
  return { shape: best.shape, color: best.color };
}

/** A palette colour in the current theme: the stored light value becomes the dark one in dark mode. */
const themed = color => {
  if (!color) return null;
  const entry = PALETTE.find(([, light, darkValue]) => [light, darkValue].includes(color.toLowerCase()));
  return entry ? entry[dark() ? 2 : 1] : color;
};

/** An Orbi's own colour in the current theme, for a mark that stands for it (its bar in Nutzung). */
export const tintOf = bot => { const color = themed(lookOf(bot).color); return /^#[0-9a-f]{3,8}$/i.test(color) ? color : 'var(--accent-app)'; };

export function orbOf(bot, size = 36, extra = '') {
  const look = lookOf(bot), color = themed(look.color);
  return orb(look.shape, size, `data-chat="${esc(bot.id)}" ${color ? `data-color="${esc(color)}"` : ''} ${extra}`);
}

/** The members of a group that still exist: a deleted Orbi must not be counted. */
export const liveMembers = group => group.members.filter(id => botById(id));
/** The ONE group avatar (list, header, panel, menus, search): up to three member Orbis, stacked. A group without known members is one indigo Cubee. */
export function groupFigure(size = 36, group = null) {
  const members = (group?.members || []).map(botById).filter(Boolean).slice(0, 3);
  if (!members.length) return orb('cubee', size, `data-color="${themed('#4f5ae0')}"`);
  // Lone members are bigger: one Orbi at 64 % would look lost. The positions per count are in orbitbot.css (.stack).
  return `<span class="stack" data-n="${members.length}" data-stack="${size}">${members.map(bot => orbOf(bot, Math.round(size * (members.length === 1 ? .72 : .64)))).join('')}</span>`;
}

const groupOrb = (group, size = 24) => groupFigure(size, group);

function saveLegacyLook(bot, look = lookOf(bot)) {
  legacyLooks[bot.id] = look;
  try { localStorage.setItem('orbi-look', JSON.stringify(legacyLooks)); } catch {}
}

/** Figma 03_13a / 03_10 / 04.07: title, close button, body, Abbrechen + action. Resolves true/false. */
const question = ({ title, text = '', body = '', confirm, kind = 'danger', wide = false, run, onOpen }) =>
  confirmDialog({ title, text, body, confirm, run, danger: kind === 'danger', className: wide ? 'medium oo-question' : 'oo-question', onOpen: (layer, ctl) => { mountAll(layer); onOpen?.(layer, ctl); } });

let contextMenu = null; // the open Orbi / group menu (HeroUI Context Menu, core/context-menu.js)
export function closeMenus() { contextMenu?.close(); contextMenu = null; closePops(); }

function defaultPins() {
  const primary = store.get().bots.find(bot => bot.primary) || store.get().bots[0];
  return primary ? [`bot:${primary.id}`] : [];
}
const pinned = key => (store.get().pins || defaultPins()).includes(key);

async function clearChat(type, id) {
  const target = type === 'group' ? groupById(id) : botById(id);
  closeMenus();
  if (!target) return;
  // On a computer it shares with the user's own programs the server leaves their files alone (`own_root`).
  const shared = ['ssh', 'local'].includes(store.get().serverState?.computer);
  const gone = shared
    ? t('Auch weg: das Arbeitsprotokoll dazu und erledigte Freigaben. Was die Programme der Orbis auf dem verbundenen Computer zu diesem Gespräch gespeichert haben, bleibt dort.', 'Also gone: its work log and decided approvals. What the programs of the Orbis saved about this conversation on the connected computer stays there.')
    : t('Auch weg: was die Programme der Orbis zu diesem Gespräch gespeichert haben, das Arbeitsprotokoll dazu und erledigte Freigaben.', 'Also gone: what the programs of the Orbis saved about this conversation, its work log and decided approvals.');
  let kept;
  // Like every other permanent delete: ask first (the menu item is red, too).
  if (!await question({ title: t(`Chat mit ${target.name} leeren?`, `Clear the chat with ${target.name}?`), text: t(`Alle Nachrichten in diesem Chat werden gelöscht. ${gone} Offene Freigaben und Bestellungen bleiben. ${type === 'group' ? 'Die Gruppe und ihre Orbis bleiben.' : `${target.name} selbst, die Routinen und ${can('liveScreen') ? 'der Arbeitsrechner' : 'die Dateien'} bleiben.`} Das lässt sich nicht rückgängig machen.`, `All messages in this chat will be deleted. ${gone} Open approvals and orders stay. ${type === 'group' ? 'The group and its Orbis stay.' : `${target.name} itself, the routines and the ${can('liveScreen') ? 'work computer' : 'files'} stay.`} This can't be undone.`), confirm: t('Leeren', 'Clear'), run: async () => { ({ kept } = await api(`${type === 'group' ? 'groups' : 'bots'}/${id}/messages`, 'DELETE')); } })) return;
  window.dispatchEvent(new CustomEvent('orbit:messages-cleared', { detail: { chatType: type, chatId: id, kept } }));
  toast(t('Chat geleert', 'Chat cleared'));
}

const joinNames = names => names.map(name => t(`„${name}“`, `“${name}”`)).join(', ').replace(/, ([^,]*)$/, t(' und $1', ' and $1'));
/** What deleting an Orbi removes: its chat, routines (cascade) and computer files (cleanup_bot), and its place in every group. */
function botDeleteText(bot, orders = []) {
  const groups = store.get().groups.filter(group => group.members.includes(bot.id));
  const left = group => group.members.length - 1; // members left after this Orbi goes
  const empty = groups.filter(group => left(group) < 1), single = groups.filter(group => left(group) === 1);
  let text = can('liveScreen')
    ? t(`${bot.name}, der Chat mit ${bot.name}, die Routinen und der Arbeitsrechner mit allen Dateien werden entfernt.`, `${bot.name}, the chat with ${bot.name}, the routines and the work computer with all its files will be removed.`)
    : t(`${bot.name}, der Chat mit ${bot.name}, die Routinen und alle Dateien von ${bot.name} werden entfernt.`, `${bot.name}, the chat with ${bot.name}, the routines and all of ${bot.name}'s files will be removed.`);
  if (groups.length) text += t(` ${bot.name} verlässt ${groups.length === 1 ? 'die Gruppe' : 'die Gruppen'} ${joinNames(groups.map(group => group.name))}.`, ` ${bot.name} leaves the ${groups.length === 1 ? 'group' : 'groups'} ${joinNames(groups.map(group => group.name))}.`);
  if (empty.length) text += empty.length === 1 ? t(` Die Gruppe ${joinNames([empty[0].name])} ist danach leer.`, ` The group ${joinNames([empty[0].name])} will be empty afterwards.`) : t(` Die Gruppen ${joinNames(empty.map(group => group.name))} sind danach leer.`, ` The groups ${joinNames(empty.map(group => group.name))} will be empty afterwards.`);
  if (single.length) text += single.length === 1 ? t(` Die Gruppe ${joinNames([single[0].name])} hat danach nur noch ein Mitglied.`, ` The group ${joinNames([single[0].name])} will have only one member left.`) : t(` Die Gruppen ${joinNames(single.map(group => group.name))} haben danach nur noch ein Mitglied.`, ` The groups ${joinNames(single.map(group => group.name))} will have only one member left.`);
  // The server keeps no primary Orbi once it is gone (db.delete_bot only removes the row).
  if (bot.primary && store.get().bots.length > 1) text += t(' Danach hast du keinen Koordinator. Wähle einen neuen unter Bearbeiten.', ' After that you have no coordinator. Pick a new one under Edit.');
  // Their history goes with the Orbi (orders cascade), also while the money may still move.
  const open = orders.filter(order => ['approved', 'paying', 'waiting_3ds', 'unknown'].includes(order.status));
  if (open.length) {
    const shops = joinNames([...new Set(open.map(order => order.shop || order.origin))]);
    text += open.length === 1
      ? t(` Achtung: Die Bestellung bei ${shops} ist noch offen oder unklar. Sie verschwindet hier mit, auch wenn das Geld abgeht. Prüf danach Bank oder Bestellmail.`, ` Careful: the order at ${shops} is still open or unclear. It disappears here too, even if the money is taken. Check your bank or the order mail afterwards.`)
      : t(` Achtung: ${open.length} Bestellungen (${shops}) sind noch offen oder unklar. Sie verschwinden hier mit, auch wenn das Geld abgeht. Prüf danach Bank oder Bestellmails.`, ` Careful: ${open.length} orders (${shops}) are still open or unclear. They disappear here too, even if the money is taken. Check your bank or the order mails afterwards.`);
  }
  return `${text} ${t('Das lässt sich nicht rückgängig machen.', "This can't be undone.")}`;
}

/** Figma 03_13a (Orbi), 03_13b (group from the menu), 03_13c (group from the editor). */
export async function deleteTarget(type, id, fromEditor = false) {
  const target = type === 'group' ? groupById(id) : botById(id);
  if (!target) return;
  closeMenus();
  const group = type === 'group', name = target.name;
  // A list that cannot be read never stands in the way of deleting.
  // A slow one does not hold the question back either: it opens, and its button waits for the full text.
  let orders = [];
  const reading = group ? null : api(`bots/${id}/orders`, 'GET', undefined, true).then(list => { orders = list; }, () => {});
  const known = await Promise.race([Promise.resolve(reading).then(() => true), new Promise(resolve => setTimeout(resolve, 150))]);
  const onOpen = layer => {
    if (known) return;
    const yes = layer.querySelector('[data-yes]');
    setBusy(yes);
    reading.then(() => { layer.querySelector('p[id^="dialog-text"]').textContent = botDeleteText(target, orders); setBusy(yes, false); });
  };
  const run = () => api(`${group ? 'groups' : 'bots'}/${id}`, 'DELETE');
  const yes = await question(group ? {
    run, title: t(`${name} löschen?`, `Delete ${name}?`),
    text: t(`${fromEditor ? 'Die Gruppe und ihr Chat werden entfernt.' : `Die Gruppe ${name} und ihr Chat werden entfernt.`} Die Orbis bleiben. Das lässt sich nicht rückgängig machen.`, `${fromEditor ? 'The group and its chat will be removed.' : `The group ${name} and its chat will be removed.`} The Orbis stay. This can't be undone.`),
    confirm: t('Löschen', 'Delete'),
  } : {
    run, onOpen, title: t(`${name} löschen?`, `Delete ${name}?`),
    text: botDeleteText(target, orders),
    confirm: t('Löschen', 'Delete'),
  });
  if (!yes) return false;
  // The live event (botDeleted/groupDeleted) updates the list and picks the next chat.
  toast(group ? t('Gruppe gelöscht', 'Group deleted') : t('Orbi gelöscht', 'Orbi deleted'));
  return true;
}

/** Figma 03_13h/03_13i (menu, 400 px) and 04.07/04.16 (computer dialog, 460 px). */
async function computerAction(bot, kind, fromDialog = false) {
  if (!bot) return false;
  const wipe = kind === 'wipe';
  const name = bot.name;
  // One text and one button style per action; only the dialog's title differs between the two entry points.
  const options = wipe
    ? { title: fromDialog ? t('Arbeitsrechner löschen?', 'Delete the work computer?') : t(`Arbeitsrechner von ${name} löschen?`, `Delete ${name}'s work computer?`), text: t(`Der Arbeitsrechner von ${name} wird mit allen Dateien darauf entfernt. Der Chat und die Dateien aus euren Chats bleiben. ${name} bekommt bei Bedarf einen neuen. Das lässt sich nicht rückgängig machen.`, `${name}'s work computer will be removed with all the files on it. The chat and the files from your chats stay. ${name} gets a new one when needed. This can't be undone.`), confirm: t('Löschen', 'Delete') }
    : { title: fromDialog ? t('Arbeitsrechner zurücksetzen?', 'Reset the work computer?') : t(`Arbeitsrechner von ${name} zurücksetzen?`, `Reset ${name}'s work computer?`), text: t(`Der Arbeitsrechner von ${name} geht zurück auf den Anfangszustand. Programme darauf gehen verloren, Dateien und der Chat bleiben.`, `${name}'s work computer goes back to its initial state. Programs on it are lost; files and the chat stay.`), confirm: t('Zurücksetzen', 'Reset') };
  closeMenus();
  try {
    if (!await question({ ...options, wide: fromDialog, run: () => api(`bots/${bot.id}/${kind}`, 'POST', {}) })) return false;
    toast(wipe ? t('Arbeitsrechner gelöscht', 'Work computer deleted') : t('Arbeitsrechner zurückgesetzt', 'Work computer reset'));
    return true;
  } catch (error) { toast(germanError(error), true); return false; }
}

async function addToGroup(bot, group) {
  if (group.members.includes(bot.id)) return;
  if (group.members.length >= 6) return toast(t('Eine Gruppe kann höchstens sechs Orbis haben.', 'A group can have six Orbis at most.'), true);
  const members = [...group.members, bot.id];
  putGroup({ id: group.id, members }); // shown at once, taken back when the server refuses
  try { putGroup(await api(`groups/${group.id}`, 'PATCH', { members })); }
  catch (error) {
    // Only this Orbi goes again: another window may have changed or deleted the group meanwhile.
    const now = groupById(group.id);
    if (now) putGroup({ id: now.id, members: now.members.filter(id => id !== bot.id) });
    throw error;
  }
  closeMenus();
  toast(t(`${bot.name} ist jetzt in ${group.name}`, `${bot.name} is now in ${group.name}`));
}

/** Figma 03_01/03_03 (Orbi) and 03_13d (group), as the HeroUI Context Menu: a header with the figure and name, rows with a short
 *  explanation, red rows for what deletes; "Zur Gruppe hinzufügen" and (Orbi) "Löschen oder zurücksetzen" are submenus
 *  (the chevron marks them, so no "…"; core/context-menu.css keeps the menu wide enough for that label).
 *  `position` is the pointer `{ x, y }` (right click) or `{ anchor }` (the chat's "…" button: centred under it). */
export function showContextMenu(type, id, position, extra = null) {
  const bot = type === 'bot' ? botById(id) : null, group = type === 'group' ? groupById(id) : null;
  const target = bot || group;
  if (!target || closeMenuAt(position.anchor)) return;
  closeMenus();
  const key = `${type}:${id}`, pin = pinned(key), archived = isArchived(store.get().archived, key);
  const row = (id_, icon, label, description = '', extra = {}) => ({ id: id_, icon: svg(icon, 16), label, description, ...extra });
  // An archived chat is in no sidebar place, so it has nothing to pin: its first row brings it back.
  const place = archived ? [row('archive', 'undo', t('Wiederherstellen', 'Restore'), t('Zurück in die Seitenleiste', 'Back into the sidebar'))] : [
    row('pin', 'pin', pin ? t('Nicht mehr anheften', 'Unpin') : t('Anheften', 'Pin'), t('Oben in der Seitenleiste festhalten', 'Keep at the top of the sidebar')),
    row('archive', 'folder', t('Archivieren', 'Archive'), t('Aus der Seitenleiste nehmen, bleibt in der Suche. Eine neue Nachricht holt ihn zurück.', 'Out of the sidebar, stays in search. A new message brings it back.')),
  ];
  const groups = store.get().groups;
  const remove = bot && row('delete', 'trash', t(`${bot.name} löschen`, `Delete ${bot.name}`), t('Orbi, Chat, Routinen und Dateien weg', 'Orbi, chat, routines and files gone'), { danger: true });
  const groupItems = bot ? [
    ...groups.map(item => {
      const member = item.members.includes(bot.id), first = botById(item.members[0]);
      return { id: `group:${item.id}`, label: item.name, icon: first ? orbOf(first, 16) : groupFigure(16), disabled: member, description: member ? t('Schon dabei', 'Already in it') : '' };
    }),
    ...(groups.length ? [{ type: 'separator' }] : []),
    row('new-group', 'plus', t('Neue Gruppe …', 'New group …')),
  ] : [];
  const items = bot ? [
    ...place,
    ...(extra?.items || []),
    row('edit', 'pen', t('Bearbeiten', 'Edit')),
    row('groups', 'plus', t('Zur Gruppe hinzufügen', 'Add to group'), '', { items: groupItems }),
    row('pause', bot.paused ? 'play' : 'pause', bot.paused ? t('Fortsetzen', 'Resume') : t('Pausieren', 'Pause'), bot.paused ? t('Nimmt wieder Aufgaben an', 'Takes on tasks again') : t('Nimmt keine neuen Aufgaben an', 'Takes on no new tasks')),
    { type: 'separator' },
    row('clear', 'message', t('Chat leeren', 'Clear chat'), t('Nachrichten weg, der Orbi bleibt', 'Messages gone, the Orbi stays'), { danger: true }),
    // Without a computer of its own there is nothing to reset: the row deletes the Orbi itself.
    !can('liveScreen') ? remove : row('destroy', 'trash', t('Löschen oder zurücksetzen', 'Delete or reset'), t('Seinen Arbeitsrechner oder den ganzen Orbi', 'Its work computer or the whole Orbi'), { danger: true, items: [ // the rarer destructive items (Orbi only)
      row('reset', 'reset', t('Arbeitsrechner zurücksetzen', 'Reset work computer'), t('Installierte Programme weg, Dateien bleiben', 'Installed programs gone, files stay'), { danger: true }),
      row('wipe', 'disk', t('Arbeitsrechner löschen', 'Delete work computer'), t('Alle Dateien auf seinem Arbeitsrechner weg', 'All files on its work computer gone'), { danger: true }),
      remove,
    ] }),
  ] : [
    ...place,
    row('edit', 'pen', t('Gruppe bearbeiten', 'Edit group')),
    { type: 'separator' },
    row('clear', 'message', t('Chat leeren', 'Clear chat'), t('Nachrichten weg, die Gruppe bleibt', 'Messages gone, the group stays'), { danger: true }),
    row('delete', 'trash', t('Gruppe löschen', 'Delete group'), t('Gruppe und Chat weg, die Orbis bleiben', 'Group and chat gone, the Orbis stay'), { danger: true }),
  ];
  const run = async action => {
    try {
      if (action === 'pin') window.dispatchEvent(new CustomEvent('orbit:toggle-pin', { detail: { key } }));
      else if (action === 'archive') window.dispatchEvent(new CustomEvent('orbit:archive', { detail: { key, archive: !archived } }));
      else if (action === 'edit') bot ? openEditor(bot) : openGroupEditor(group);
      else if (action === 'pause') {
        const paused = !bot.paused;
        putBot({ id, paused }); // shown at once, taken back when the server refuses
        try { await api(`bots/${id}/pause`, 'POST', { paused }); } catch (error) { if (botById(id)) putBot({ id, paused: !paused }); throw error; }
        toast(bot.paused ? t(`${bot.name} macht weiter`, `${bot.name} is resuming`) : t(`${bot.name} ist pausiert`, `${bot.name} is paused`));
      }
      else if (action === 'clear') await clearChat(type, id);
      else if (action === 'reset' || action === 'wipe') await computerAction(bot, action);
      else if (action === 'delete') await deleteTarget(type, id);
      else if (action === 'new-group') openGroupEditor(null, bot.id);
      else if (action.startsWith('cat')) extra?.onAction(action);
      else if (action.startsWith('group:')) await addToGroup(bot, groupById(action.slice(6)));
    } catch (error) { toast(germanError(error), true); }
  };
  const anchor = position.anchor, levels = [];
  contextMenu = openContextMenu(anchor || { x: position.x, y: position.y }, {
    items, placement: anchor ? 'bottom center' : 'bottom start', offset: anchor ? 8 : 2,
    label: t(`Menü für ${target.name}`, `Menu for ${target.name}`),
    onAction: action => { contextMenu = null; run(action); },
    onClose: () => { contextMenu = null; for (const el of levels) el.removeAttribute('id'); }, // the fading copy gives its id up at once
    onMenuOpen: (el, parent) => {
      levels.push(el);
      if (!parent) { // the root: id and a header with the figure, name and job
        el.id = 'orbisMenu';
        el.classList.add('oo-menu');
        const head = `<div class="oo-header">${bot ? orbOf(bot, 28) : groupOrb(group, 28)}<span><b>${esc(target.name)}</b><small>${esc(bot ? bot.job || (bot.primary ? t('Koordinator', 'Coordinator') : 'Orbi') : `${liveMembers(group).length} ${liveMembers(group).length === 1 ? 'Orbi' : 'Orbis'}`)}</small></span></div><div class="context-menu__separator" role="separator"></div>`;
        el.insertAdjacentHTML('afterbegin', head);
      } else {
        el.id = 'orbisSubmenu';
        el.classList.add('oo-menu', 'oo-submenu');
        if (parent.id === 'destroy') el.insertAdjacentHTML('afterbegin', `<p class="oo-explain">${t(`Der Arbeitsrechner ist ${esc(bot.name)}s eigener Computer auf deinem Server, mit seinen Programmen und Dateien.`, `The work computer is ${esc(bot.name)}'s own computer on your server, with its programs and files.`)}</p>`);
      }
      mountAll(el);
    },
  });
}

/* ------------------------------------------------------------------ Orbi editor (03_08, 03_09, 03_13f, 03_13g) */
let editorState = null;
const switchCard = (id, title, text) => `<div class="oo-switch"><span><b>${title}</b><small>${text}</small></span>${switchHtml({ ariaLabel: title, inputAttrs: { id }, className: 'oo-switch-control' })}</div>`;

/** Look and name sit side by side (look left, name and job right): a "tab" only says where focus starts. */
function editorTab(tab) {
  if (editorState) editorState.tab = tab;
}

/** Another Orbi (not this one) already has this name, ignoring upper and lower case. */
const nameTaken = name => store.get().bots.find(bot => bot.id !== editorState?.botId && bot.name.trim().toLowerCase() === name.toLowerCase());
const duplicateText = name => t(`${name} gibt es schon. Wähle einen anderen Namen.`, `${name} already exists. Pick another name.`);

function renderEditorLook() {
  if (!editorState) return;
  const { figure, color } = editorState, shown = themed(color);
  const colorAttr = shown ? `data-color="${esc(shown)}"` : '';
  $('#orbiEditorAvatar').innerHTML = orb(figure, 112, `data-state="blick" data-follow ${colorAttr}`); // the big preview shows the new figure or colour
  const forms = $('#orbiForms'), swatches = $('#orbiSwatches');
  if (!forms.firstElementChild) { // first time: build the choices; afterwards only the chosen mark moves, so its transition can play
    const cell = shape => `<button type="button" role="radio" aria-checked="false" aria-label="${shapeName(shape)}" title="${shapeName(shape)}" data-shape="${esc(shape)}">${orb(shape, 30, colorAttr)}</button>`;
    forms.innerHTML = `<div>${FORMS.slice(0, 8).map(cell).join('')}</div><div>${FORMS.slice(8).map(cell).join('')}</div>`;
    swatches.innerHTML = PALETTE.map(([name, light]) => `<button type="button" role="radio" aria-checked="false" aria-label="${COLOR_NAMES[name]}" title="${COLOR_NAMES[name]}" data-color="${light}"><i class="oo-color-${name}"></i></button>`).join('');
    forms.dataset.shown = shown || '';
  } else if (forms.dataset.shown !== (shown || '')) { // a new colour: only the small figures inside the cells are drawn again
    forms.querySelectorAll('[data-shape]').forEach(button => { button.innerHTML = orb(button.dataset.shape, 30, colorAttr); });
    forms.dataset.shown = shown || '';
  }
  const mark = (button, on) => { button.classList.toggle('on', on); button.setAttribute('aria-checked', String(on)); };
  forms.querySelectorAll('[data-shape]').forEach(button => mark(button, button.dataset.shape === figure));
  swatches.querySelectorAll('[data-color]').forEach(button => mark(button, shown === themed(button.dataset.color)));
  mountAll($('#orbiEditor'));
}

let editorCtl = null;
function closeEditor() { editorCtl?.close(false); }
const setSwitch = (selector, on) => {
  const input = $(selector);
  input.checked = !!on;
  input.setAttribute('aria-checked', String(!!on));
  input.closest('.switch')?.toggleAttribute('data-selected', !!on);
};
const isOn = selector => $(selector).checked;

/** A new Orbi starts with a friendly, unused name, so "Anlegen" works in one click. */
const NAME_IDEAS = ['Mira', 'Juno', 'Nika', 'Lio', 'Noa', 'Romy', 'Kian', 'Milo', 'Lina', 'Elin', 'Jona', 'Mika', 'Lumi', 'Nora', 'Iris', 'Nami', 'Jade', 'Ari', 'Luca', 'Leni'];
const suggestName = () => {
  const taken = new Set(store.get().bots.map(bot => bot.name.toLowerCase()));
  const free = NAME_IDEAS.filter(name => !taken.has(name.toLowerCase()));
  if (free.length) return free[Math.floor(Math.random() * free.length)];
  let suffix = 2;
  while (taken.has(`mira ${suffix}`)) suffix++;
  return `Mira ${suffix}`;
};

/** The program of a new Orbi: the server's default if it is signed in, else the first usable one, else the default. */
async function pickHarness(fallback) {
  const auth = await loadAuth() || {};
  const usable = id => auth[id]?.state === 'ok' || auth[id]?.via === 'key';
  return usable(fallback) ? fallback : HARNESS_ORDER.find(usable) || fallback;
}

export function openEditor(bot = null, tab = 'customize') {
  closeMenus(); closeEditor();
  if (tab === 'form') tab = 'formular';
  if (tab === 'personalisieren') tab = 'customize';
  const look = bot ? lookOf(bot) : freeLook(store.get().bots);
  const server = store.get().serverState;
  const coordinator = store.get().bots.find(item => item.primary && item.id !== bot?.id);
  // The model and the approval level are chosen in the chat (model picker, plus), never here: an edit must not reset them.
  // `before` is what the form starts with: an edit sends only what was changed here, so it never undoes another window's change.
  const before = bot && { name: bot.name, job: bot.job || '', primary: !!bot.primary, figure: look.shape, color: look.color };
  editorState = { botId: bot?.id || null, before, figure: look.shape, color: look.color, harness: server.defaultHarness || server.harnesses?.[0], tab };
  if (!bot) { const state = editorState; state.ready = pickHarness(state.harness).then(harness => { state.harness = harness; }); }
  const pick = (title, id, label) => `<div class="${label}" id="${id}" role="radiogroup" aria-label="${title}"></div>`;
  editorCtl = modal({
    title: bot ? t(`${bot.name} bearbeiten`, `Edit ${bot.name}`) : t('Neuer Orbi', 'New Orbi'), form: true, className: 'wide oo-editor', start: tab === 'customize' ? '#orbiName' : '.oo-shapes [aria-checked="true"]',
    body: `<div class="oo-columns">
    <div data-editor-page="formular" class="oo-form"><div id="orbiEditorAvatar" class="oo-orbi-avatar"></div>${pick(t('Form', 'Shape'), 'orbiForms', 'oo-shapes')}${pick(t('Farbe', 'Color'), 'orbiSwatches', 'oo-colors')}</div>
    <div data-editor-page="customize" class="oo-customize">
      <label class="fld" id="orbiNameField"><span>Name</span><input class="field" id="orbiName" maxlength="40" aria-required="true" placeholder="${t('Zum Beispiel: Mira', 'For example: Mira')}" autocomplete="off" aria-describedby="orbiNameError"><small class="oo-name-error" id="orbiNameError" role="alert"></small></label>
      <label class="fld"><span>${t('Aufgabe (optional)', 'Job (optional)')}</span><textarea class="field" id="orbiJob" rows="3" maxlength="500" placeholder="${t('Zum Beispiel: Hilft mir bei Mails und Terminen', 'For example: Helps me with emails and appointments')}"></textarea></label>
      <div class="oo-coordinator">
        ${switchCard('orbiPrimary', t('Koordinator', 'Coordinator'), t('Nimmt Aufgaben an, die an keinen bestimmten Orbi gehen.', 'Receives tasks that are not addressed to a specific Orbi.'))}
        ${coordinator ? `<p class="oo-coordinator-warning" id="orbiCoordinatorWarning" role="status" hidden>${svg('alert', 14)}<span>${esc(t(`Beim Speichern übernimmt dieser Orbi die Rolle von ${coordinator.name}.`, `When you save, this Orbi takes over from ${coordinator.name}.`))}</span></p>` : ''}
      </div>
    </div>
    </div>
    <p class="dialog-error" id="orbiEditorError" role="alert"></p>`,
    foot: `<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button type="submit" class="btn primary" id="orbiSave">${bot ? t('Speichern', 'Save') : t('Anlegen', 'Create')}</button>`,
    onClose: () => { editorState = null; editorCtl = null; },
    onOpen: layer => {
      layer.id = 'orbiEditor';
      $('#orbiForms').onclick = event => { const button = event.target.closest('[data-shape]'); if (!button) return; editorState.figure = button.dataset.shape; renderEditorLook(); };
      $('#orbiSwatches').onclick = event => { const button = event.target.closest('[data-color]'); if (!button) return; editorState.color = button.dataset.color || null; renderEditorLook(); };
      $('#orbiPrimary').addEventListener('change', ({ currentTarget: input }) => {
        setSwitch('#orbiPrimary', input.checked);
        if (!coordinator) return;
        $('#orbiCoordinatorWarning').hidden = !input.checked;
        if (input.checked) input.setAttribute('aria-describedby', 'orbiCoordinatorWarning');
        else input.removeAttribute('aria-describedby');
      });
      layer.onsubmit = saveEditor;
      $('#orbiName').addEventListener('input', () => {
        const name = $('#orbiName').value.trim();
        nameError(name && nameTaken(name) ? duplicateText(name) : '');
      });
      $('#orbiName').value = bot?.name || suggestName(); $('#orbiJob').value = bot?.job || '';
      if (!bot) { // typing replaces the suggestion; a click alone would put the caret behind it
        const field = $('#orbiName');
        field.addEventListener('focus', () => field.select());
        field.addEventListener('mousedown', event => { event.preventDefault(); field.focus(); field.select(); }, { once: true });
        if (document.activeElement === field) field.select();
      }
      setSwitch('#orbiPrimary', bot ? bot.primary : !coordinator);
      renderEditorLook(); editorTab(tab);
    },
  });
}

/** Figma 03_10: "Koordinator an Nova übertragen?" with both figures. */
function confirmPrimary(next, other) {
  const job = other.job ? t(`dein Orbi für ${other.job}`, `your Orbi for ${other.job}`) : t('in deinem Team', 'on your team');
  return question({
    title: t(`Koordinator an ${next.name} übertragen?`, `Hand over the coordinator role to ${next.name}?`),
    body: `<div class="oo-from-to">${orbOf(other, 48)}${svg('arrowright', 16)}${orbOf(next, 48)}</div>`,
    text: t(`${next.name} nimmt neue Aufgaben an und verteilt sie. ${other.name} bleibt ${job} und kann jederzeit wieder Koordinator werden.`, `${next.name} takes on new tasks and hands them out. ${other.name} stays ${job} and can become the coordinator again at any time.`),
    confirm: t('Koordinator übertragen', 'Hand over coordinator'), kind: 'primary',
  });
}

/** The name error sits right under the name field and marks it. */
function nameError(message) {
  $('#orbiNameError').textContent = message;
  $('#orbiNameField').classList.toggle('error', !!message);
  $('#orbiName').setAttribute('aria-invalid', String(!!message));
}

async function saveEditor(event) {
  event.preventDefault();
  if (!editorState || $('#orbiSave').disabled) return;
  const state = editorState;
  const name = $('#orbiName').value.trim();
  if (!name || nameTaken(name)) { nameError(name ? duplicateText(name) : t('Gib deinem Orbi einen Namen.', 'Give your Orbi a name.')); editorTab('customize'); $('#orbiName').focus(); return; }
  nameError('');
  const existing = botById(editorState.botId);
  // Deleted in another window meanwhile: saving must not bring it back as a new one.
  if (editorState.botId && !existing) { showFailure($('#orbiEditorError'), t('Diesen Orbi gibt es nicht mehr. Er wurde inzwischen gelöscht.', 'This Orbi no longer exists. It was deleted in the meantime.')); return; }
  const primary = isOn('#orbiPrimary');
  const other = store.get().bots.find(bot => bot.primary && bot.id !== existing?.id);
  if (primary && other && !existing?.primary && !state.before?.primary) {
    const look = { id: existing?.id || 'new', name, figure: editorState.figure, color: editorState.color };
    if (!await confirmPrimary(look, other)) return;
  }
  const button = $('#orbiSave'), line = $('#orbiEditorError'), ctl = editorCtl; // the dialog may be closed while it saves
  setBusy(button); line.textContent = '';
  // An edit sends no program, model or effort: those were chosen in the chat and stay as they are.
  const body = { name, job: $('#orbiJob').value.trim(), primary };
  // Older servers keep the look only in this browser (legacy localStorage).
  if (store.get().bots.some(bot => Object.hasOwn(bot, 'figure'))) Object.assign(body, { figure: editorState.figure, color: editorState.color });
  const legacyLook = !('figure' in body);
  if (state.before) for (const key of Object.keys(body)) if (body[key] === state.before[key]) delete body[key];
  try {
    let saved;
    if (existing && !Object.keys(body).length) saved = existing;
    else if (existing) saved = await api(`bots/${existing.id}`, 'PATCH', { ...body, confirm: true, version: existing.version }, true);
    else {
      await state.ready;
      saved = await api('bots', 'POST', { ...body, confirm: true, harness: state.harness }, true);
      // From here on a retry patches this Orbi instead of creating a second one with the same name.
      putSavedBot(saved); state.botId = saved.id;
    }
    if (legacyLook) saveLegacyLook(saved, { shape: state.figure, color: state.color });
    putSavedBot(saved);
    ctl.close(false); await selectChat('bot', saved.id);
    toast(existing ? t('Orbi gespeichert', 'Orbi saved') : t(`${saved.name} ist jetzt in deinem Team`, `${saved.name} is now on your team`));
  } catch (error) { showFailure(line, germanError(error)); setBusy(button, false); }
}

/* ------------------------------------------------------------------ group editor (03_11, 03_12, 03_13e) */
let groupState = null, groupCtl = null, groupMembers = null;
export function openGroupEditor(group = null, preselected = null) {
  closeMenus(); groupCtl?.close(false);
  if (store.get().bots.length < 2) return toast(t('Für eine Gruppe brauchst du mindestens zwei Orbis. Lege zuerst einen weiteren Orbi an.', 'A group needs at least two Orbis. Create another Orbi first.'), true);
  // `before`: an edit sends only what was changed here, like the Orbi editor.
  const before = group && { name: group.name, members: [...group.members], instruction: group.instruction || '' };
  groupState = { groupId: group?.id || null, before, members: group ? [...group.members] : preselected ? [preselected] : [] };
  groupCtl = modal({
    title: group ? t(`${group.name} bearbeiten`, `Edit ${group.name}`) : t('Neue Gruppe', 'New group'), form: true, className: 'medium oo-group-editor', start: '#orbisGroupName',
    body: `<label class="fld" id="orbisGroupNameField"><span>Name</span><input class="field" id="orbisGroupName" required maxlength="60" placeholder="${t('Zum Beispiel: Reiseplanung', 'For example: Trip planning')}" autocomplete="off" aria-describedby="orbisGroupNameError"><small id="orbisGroupNameError" role="alert"></small></label>
      <div class="oo-member-heading"><b>${t('Mitglieder', 'Members')}</b><span class="oo-preview" id="orbisGroupPreview" aria-hidden="true"></span><p class="dialog-hint" id="orbisGroupHint" aria-live="polite"></p></div>
      <div id="orbisGroupMembers"></div>
      <label class="fld"><span>${t('Auftrag der Gruppe (optional)', 'Group instruction (optional)')}</span><textarea class="field" id="orbisGroupInstruction" rows="3" maxlength="4000" placeholder="${t('Zum Beispiel: Ihr plant unsere Reisen. Romy sucht, Kai prüft die Preise.', 'For example: You plan our trips. Romy searches, Kai checks the prices.')}"></textarea></label>
      <p class="dialog-error" id="orbisGroupError" role="alert"></p>`,
    foot: `<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button class="btn primary" type="submit" id="orbisGroupSave">${group ? t('Speichern', 'Save') : t('Gruppe anlegen', 'Create group')}</button>`,
    onClose: () => { groupMembers?.destroy(); groupMembers = null; groupState = null; groupCtl = null; },
    onOpen: layer => {
      layer.id = 'orbisGroupEditor';
      groupMembers = createCheckboxButtonGroup({
        id: 'orbisGroupMembers', className: 'oo-members', ariaLabel: t('Orbis in der Gruppe', 'Orbis in the group'),
        items: [], onChange: members => { groupState.members = members; renderGroupMembers(); },
      });
      $('#orbisGroupMembers').replaceWith(groupMembers.el);
      groupMembers.el.setAttribute('aria-describedby', 'orbisGroupHint');
      layer.onsubmit = saveGroup;
      $('#orbisGroupName').addEventListener('input', () => { if ($('#orbisGroupName').value.trim()) groupNameError(''); });
      $('#orbisGroupName').value = group?.name || ''; $('#orbisGroupInstruction').value = group?.instruction || '';
      renderGroupMembers();
    },
  });
}

function renderGroupMembers() {
  if (!groupState) return;
  const chosen = groupState.members.map(botById).filter(Boolean);
  groupState.members = chosen.map(bot => bot.id); // a deleted Orbi drops out of the choice
  $('#orbisGroupPreview').innerHTML = chosen.slice(0, 6).map(bot => `<span title="${esc(bot.name)}">${orbOf(bot, 20)}</span>`).join('');
  const allBots = store.get().bots;
  const items = allBots.map(bot => ({ value: bot.id, label: bot.name, title: bot.name, description: bot.job || (bot.primary ? t('Koordinator', 'Coordinator') : null), icon: orbOf(bot, 28), className: 'oo-member', attrs: { 'data-member': bot.id } }));
  const cards = [...groupMembers.el.querySelectorAll(':scope > .oo-member')];
  if (cards.length !== items.length || items.some((item, index) => cards[index].dataset.member !== item.value)) groupMembers.setItems(items, groupState.members);
  else groupMembers.setValue(groupState.members);
  groupMembers.el.querySelectorAll(':scope > .oo-member').forEach(button => {
    const checked = groupState.members.includes(button.dataset.member);
    button.disabled = !checked && groupState.members.length >= 6;
    if (button.disabled) button.dataset.disabled = 'true'; else delete button.dataset.disabled;
  });
  const valid = groupState.members.length >= 2 && groupState.members.length <= 6;
  const hint = $('#orbisGroupHint');
  hint.textContent = t(`Wähle zwei bis sechs Orbis. Gewählt: ${groupState.members.length}`, `Pick two to six Orbis. Selected: ${groupState.members.length}`); // one text, always; red only after a wrong save
  hint.classList.toggle('is-error', !valid && !!groupState.wrongCount);
  groupMembers.el.setAttribute('aria-invalid', String(!valid && !!groupState.wrongCount));
  if (valid) groupState.wrongCount = false;
  mountAll($('#orbisGroupEditor'));
}

/** The name error sits right under the group's name field and marks it, like the Orbi editor's (nameError). */
function groupNameError(message) {
  $('#orbisGroupNameError').textContent = message;
  $('#orbisGroupNameField').classList.toggle('error', !!message);
  $('#orbisGroupName').setAttribute('aria-invalid', String(!!message));
}

async function saveGroup(event) {
  event.preventDefault();
  if (!groupState) return;
  // Both checks run before either stops the save, so everything missing is marked at once; the focus goes to the first one.
  const name = $('#orbisGroupName').value.trim();
  const wrongCount = groupState.members.length < 2 || groupState.members.length > 6;
  groupNameError(name ? '' : t('Gib der Gruppe einen Namen.', 'Give the group a name.'));
  if (wrongCount) { groupState.wrongCount = true; renderGroupMembers(); }
  if (!name) { $('#orbisGroupName').focus(); return; }
  if (wrongCount) { groupMembers.el.querySelector('button:enabled')?.focus(); return; }
  const id = groupState.groupId;
  const button = $('#orbisGroupSave');
  if (button.disabled) return; // a double click or a second Enter must not create the group twice
  const line = $('#orbisGroupError'), ctl = groupCtl, { before } = groupState;
  if (id && !groupById(id)) { showFailure(line, t('Diese Gruppe gibt es nicht mehr. Sie wurde inzwischen gelöscht.', 'This group no longer exists. It was deleted in the meantime.')); return; }
  const body = { name, members: groupState.members, instruction: $('#orbisGroupInstruction').value.trim() };
  if (before) for (const key of Object.keys(body)) if (JSON.stringify(body[key]) === JSON.stringify(before[key])) delete body[key];
  setBusy(button); line.textContent = '';
  try {
    const saved = await api(id ? `groups/${id}` : 'groups', id ? 'PATCH' : 'POST', { ...body, ...(id ? {} : { welcome: true }) }, true); // a new group introduces itself
    putGroup(saved); ctl.close(true); await selectChat('group', saved.id); toast(t('Gruppe gespeichert', 'Group saved'));
  } catch (error) { showFailure(line, germanError(error)); }
  finally { setBusy(button, false); }
}

/* ------------------------------------------------------------------ right panel */
const dayOf = value => { const date = new Date(value); date.setHours(0, 0, 0, 0); return date.getTime(); };
const daysAgo = value => Math.round((dayOf(Date.now()) - dayOf(value)) / 864e5);
/** Whose panel it is, as the API names it: "bots/<id>" or "groups/<id>". */
let panelOwner = null;
/* The library: sorting and filters stay on this device; the search and "show more" belong to one Orbi or group. */
const FILE_PREFS = 'orbit.files.v2', PAGE = 10, MORE = 50;
const SORTS = { date: t('Datum', 'Date'), name: t('Name', 'Name'), type: t('Art', 'Kind'), size: t('Größe', 'Size') };
const ORDERS = {
  date: [t('Neueste zuerst', 'Newest first'), t('Älteste zuerst', 'Oldest first')],
  name: [t('Z bis A', 'Z to A'), t('A bis Z', 'A to Z')],
  type: [t('Z bis A', 'Z to A'), t('A bis Z', 'A to Z')],
  size: [t('Größte zuerst', 'Largest first'), t('Kleinste zuerst', 'Smallest first')],
}; // [descending, ascending]
const TIMES = { today: t('Heute', 'Today'), week: t('Letzte 7 Tage', 'Last 7 days'), older: t('Älter', 'Older') };
const KINDS = { dokumente: t('Dokumente', 'Documents'), bilder: t('Bilder', 'Images'), links: t('Links', 'Links') };
const filePrefs = { key: 'date', desc: true, time: null, kind: null };
try {
  const saved = JSON.parse(localStorage.getItem(FILE_PREFS));
  // Who had sorted the earlier list view keeps that order.
  const old = saved ? null : JSON.parse(localStorage.getItem('orbit.files.v1'));
  const sort = saved || old?.[old.view === 'list' ? 'list' : 'grid'];
  if (Object.hasOwn(SORTS, sort?.key) && typeof sort.desc === 'boolean') { filePrefs.key = sort.key; filePrefs.desc = sort.desc; }
  if (Object.hasOwn(TIMES, saved?.time)) filePrefs.time = saved.time;
  if (Object.hasOwn(KINDS, saved?.kind)) filePrefs.kind = saved.kind;
} catch {}
const nativeFiles = () => hasNative() ? { invoke: nativeInvoke, toast } : null;
let filePanel = null;
let library = { owner: null, query: '', shown: {} };

const filterIcon = '<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" d="M2 4h12M4 8h8M6 12h4"/></svg>';

/** A change of sorting or filter: stored, and the list starts again with its first rows. */
function changeFiles() {
  try { localStorage.setItem(FILE_PREFS, JSON.stringify(filePrefs)); } catch {}
  library.shown = {};
  renderFileTools();
  renderFiles();
}

/** The dot on the filter button and one removable chip per active filter. */
function renderFileTools() {
  const active = [['time', TIMES[filePrefs.time]], ['kind', KINDS[filePrefs.kind]]].filter(([, label]) => label);
  const button = $('#orbFileFilter');
  button.toggleAttribute('data-active', !!active.length);
  button.title = active.length ? t(`Sortieren und filtern (Filter aktiv: ${active.map(([, label]) => label).join(', ')})`, `Sort and filter (active: ${active.map(([, label]) => label).join(', ')})`) : t('Sortieren und filtern', 'Sort and filter');
  button.setAttribute('aria-label', button.title);
  const chips = $('#orbFileChips');
  chips.hidden = !active.length;
  chips.innerHTML = active.map(([field, label]) => `<button type="button" data-file-clear="${field}" aria-label="${t(`Filter „${label}“ entfernen`, `Remove filter “${label}”`)}">${label}${svg('x', 12)}</button>`).join('');
}

function openFileMenu({ currentTarget: button }) {
  if (closeMenuAt(button)) return;
  const option = (id, label) => ({ id, label });
  const section = (title, entries) => ({ type: 'section', title, selectionMode: 'single', items: entries });
  const active = filePrefs.time || filePrefs.kind;
  button.setAttribute('aria-expanded', 'true');
  openContextMenu(button, {
    label: t('Sortieren und filtern', 'Sort and filter'), placement: 'bottom end',
    selectedKeys: [`sort:${filePrefs.key}`, `order:${filePrefs.desc ? 'desc' : 'asc'}`, `time:${filePrefs.time}`, `kind:${filePrefs.kind || 'all'}`],
    items: [
      { id: 'sort', label: t('Sortieren nach', 'Sort by'), items: [section('', Object.entries(SORTS).map(([id, label]) => option(`sort:${id}`, label)))] },
      { id: 'order', label: t('Reihenfolge', 'Order'), items: [section('', (filePrefs.key === 'name' || filePrefs.key === 'type' ? ['asc', 'desc'] : ['desc', 'asc']).map(id => option(`order:${id}`, ORDERS[filePrefs.key][id === 'desc' ? 0 : 1])))] },
      { id: 'filter', label: t('Filter hinzufügen', 'Add filter'), items: [
        section(t('Zeitraum', 'Time'), Object.entries(TIMES).map(([id, label]) => option(`time:${id}`, label))),
        section(t('Art', 'Kind'), [option('kind:all', t('Alle', 'All')), ...Object.entries(KINDS).map(([id, label]) => option(`kind:${id}`, label))]),
      ] },
      ...(active ? [{ type: 'separator' }, option('clear', t('Filter entfernen', 'Remove filters'))] : []),
    ],
    onAction: action => {
      const [field, value] = String(action).split(':');
      if (field === 'sort') {
        if (value === filePrefs.key) return;
        filePrefs.key = value; filePrefs.desc = value === 'date' || value === 'size';
      } else if (field === 'order') filePrefs.desc = value === 'desc';
      else if (field === 'time') filePrefs.time = filePrefs.time === value ? null : value; // the chosen one again removes it
      else if (field === 'kind') filePrefs.kind = value === 'all' || filePrefs.kind === value ? null : value;
      else if (field === 'clear') { filePrefs.time = null; filePrefs.kind = null; }
      else return;
      changeFiles();
    },
    onClose: () => button.setAttribute('aria-expanded', 'false'),
  });
}

function buildPanel() {
  const right = $('.right');
  if (!right || $('#orbisPanelAvatar')) return;
  const settingsLabel = t('Einstellungen', 'Settings');
  right.innerHTML = `<div class="oo-panel-header"><button type="button" class="oo-round" id="orbisPanelSettings" aria-label="${settingsLabel}" title="${settingsLabel}">${svg('settings', 16)}</button>${closeButton({ attrs: `id="closeRight" title="${t('Schließen', 'Close')}"` })}</div>
    <div class="oo-orbi-header">
      <div class="oo-orbi-follow" data-follow-host><button type="button" class="edit" id="editAv" aria-label="${t('Orbi bearbeiten', 'Edit Orbi')}" title="${t('Orbi bearbeiten', 'Edit Orbi')}"><span id="orbisPanelAvatar"></span><span class="oo-edit-indicator">${svg('pen', 14)}</span></button></div>
      <h3 data-curname>OrbitBot</h3>
    </div>
    <div class="oo-tab-row">
      ${segmentHtml({ id: 'tabs', className: 'oo-tabs', role: 'tablist', size: 'sm', label: t('Bereiche', 'Sections'), items: PANEL_TABS.map(([id, label]) => ({ id, label, attrs: { 'data-t': id } })), selectedKey: 'activity' })}
      <button type="button" id="orbFileFilter" aria-haspopup="menu" aria-expanded="false">${filterIcon}</button>
    </div>
    <div class="oo-content">
      <div class="pane oo-overview" data-p="activity">
        <section class="oo-section" id="orbAbout" hidden><div class="oo-section-header"><span>${t('Über', 'About')}</span></div>
          <div class="oo-about"><p id="orbAboutText"></p><button type="button" id="orbAboutMore" aria-controls="orbAboutText" aria-expanded="false"></button></div></section>
        <section class="oo-section" id="orbRoutines"></section>
        <section class="oo-section"><div class="oo-lines">
          <button type="button" class="oo-line" id="orbisComputerCard"><i class="oo-tile">${svg('screen', 18)}</i><span class="oo-row-text"><b>${t('Arbeitsrechner', 'Work computer')}</b><small><i class="oo-dot" id="orbisComputerDot"></i><span id="orbisComputerSummary"></span></small></span><span class="oo-line-end" id="orbisComputerTile">${t('Bildschirm', 'Screen')}</span>${svg('chevr', 16)}</button>
          <button type="button" class="oo-line" data-this-mac id="orbisThisMac" hidden><i class="oo-tile">${svg('desktop', 18)}</i><span class="oo-row-text"><b>${t('Arbeitsrechner', 'Work computer')}</b><small>${t('Dieser Mac, ohne Live-Bildschirm', 'This Mac, no live screen')}</small></span>${svg('chevr', 16)}</button>
          <button type="button" class="oo-line" data-this-mac id="orbisBrowserRow" hidden><i class="oo-tile">${svg('globe', 18)}</i><span class="oo-row-text"><b>Browser</b><small><i class="oo-dot off" id="orbisBrowserDot"></i><span id="orbisBrowserText"></span></small></span>${svg('chevr', 16)}</button>
        </div></section>
      </div>
      <div class="pane oo-group" data-p="group" hidden>
        <div class="card" id="orbisGroupList"></div>
        <button type="button" class="btn" id="orbisGroupEdit">${t('Gruppe bearbeiten', 'Edit group')}</button>
      </div>
      <div class="pane oo-library" data-p="bibliothek" hidden>
        <label class="oo-search">${svg('search', 14)}<input type="search" id="orbFileSearch" placeholder="${t('Suchen', 'Search')}" aria-label="${t('Dateien suchen', 'Search files')}" autocomplete="off" spellcheck="false"></label>
        <div class="oo-chips" id="orbFileChips" hidden></div>
        <p class="sr-only" id="orbFileCount" role="status"></p>
        <div class="oo-files" id="orbFiles"></div>
      </div>
    </div>`;
  $('#tabs')._segment = hydrateSegment($('#tabs'), { onSelectionChange: tab => nav.setPanel(tab) });
  $('#orbFileFilter').onclick = openFileMenu;
  $('#orbFileSearch').oninput = event => { library.query = event.currentTarget.value; library.shown = {}; renderFiles(); };
  $('#orbFileChips').onclick = event => {
    const chip = event.target.closest('[data-file-clear]');
    if (!chip) return;
    filePrefs[chip.dataset.fileClear] = null;
    changeFiles();
    ($('#orbFileChips button') || $('#orbFileFilter')).focus({ preventScroll: true });
  };
  renderFileTools();
  const files = $('#orbFiles');
  const fileOf = id => filePanel?.files?.find(file => String(file.id) === id);
  const openFile = id => {
    const preview = () => {
      const list = filePanel.visible.filter(file => file.mediaType !== 'inode/directory' && !file.onlyOnMac);
      openFilePreview({ files: list, index: list.findIndex(file => String(file.id) === id), native: nativeFiles() });
    };
    // The original of a file that lies on the user's Mac opens there (ADR 43).
    if (!openOnMac(filePanel.visible.find(file => String(file.id) === id), { ...nativeFiles() || { toast }, preview })) preview();
  };
  const saveFile = file => {
    if (!file) return;
    const link = document.createElement('a');
    link.href = `/api/attachments/${encodeURIComponent(file.id)}`; link.download = file.name;
    document.body.append(link); link.click(); link.remove();
  };
  const rowMenu = createContextMenu({
    trigger: files, selector: '.oo-file', label: t('Datei', 'File'),
    items: row => {
      const file = fileOf(row.dataset.fileId);
      if (!file) return [];
      return [{ type: 'section', title: fileInfo(file), items: [
        ...(file.mediaType === 'inode/directory' ? [] : [{ id: 'open', label: t('Öffnen', 'Open'), icon: svg('eye', 16) }]),
        // The original on the Mac needs no download (ADR 43).
        ...(file.mediaType === 'inode/directory' || file.onlyOnMac ? [] : [{ id: 'save', label: t('Auf den Mac laden', 'Download to Mac'), icon: svg('cloudDownload', 16) }]),
        { id: 'delete', label: t('Löschen', 'Delete'), icon: svg('trash', 16), danger: true },
      ] }];
    },
    onAction: (action, _item, row) => action === 'open' ? openFile(row.dataset.fileId) : action === 'save' ? saveFile(fileOf(row.dataset.fileId)) : deleteAttachment(row.dataset.fileId),
  });
  files.onclick = event => {
    const button = event.target.closest('button');
    if (!button) return;
    if (button.hasAttribute('data-file-retry')) loadFiles(panelOwner);
    else if (button.hasAttribute('data-file-reset')) {
      library.query = ''; $('#orbFileSearch').value = ''; filePrefs.time = null; filePrefs.kind = null;
      changeFiles(); $('#orbFileSearch').focus({ preventScroll: true });
    } else if (button.dataset.fileMore) {
      const key = button.dataset.fileMore, before = library.shown[key] || PAGE;
      library.shown[key] = before + MORE;
      renderFiles();
      files.querySelectorAll(`[data-group="${key}"] .oo-file`)[before]?.focus({ preventScroll: true });
    } else if (button.dataset.fileOpen) openFile(button.dataset.fileOpen);
    else if (button.matches(".oo-file")) rowMenu.open(button, button); // a folder has no preview
  };
  $('#orbisComputerCard').onclick = () => openComputer(currentBot()?.id);
  $$('.right [data-this-mac]').forEach(row => { row.onclick = () => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'workspace', anchor: 'this-mac' }, cancelable: true })); });
  $('#orbAboutMore').onclick = () => { aboutOpen = !aboutOpen; fitAbout(); };
  new ResizeObserver(fitAbout).observe($('#orbAboutText'));
  // "Today" moves at midnight; a timer stands still while the computer sleeps, so coming back counts too.
  const midnight = () => {
    const next = new Date(); next.setHours(24, 0, 1, 0);
    setTimeout(() => { renderFiles(); midnight(); }, next - Date.now());
  };
  midnight();
  document.addEventListener('visibilitychange', () => { if (!document.hidden) renderFiles(); });
  // The closed panel waits right of the window: selecting text towards it would push the whole window aside, for good.
  $('.app')?.addEventListener('scroll', ({ currentTarget: app }) => { app.scrollLeft = 0; });
}

// "Über": what the user wrote as the Orbi's job. Five lines, the rest behind "Mehr anzeigen". The memory is not in the panel; it
// stands in Settings > Wissen and in the search.
let aboutOpen = false;
function fitAbout() {
  const text = $('#orbAboutText'), more = $('#orbAboutMore');
  if (!text.clientHeight) return; // the panel is closed
  text.classList.add('is-cut');
  const long = text.scrollHeight > text.clientHeight + 1;
  text.classList.toggle('is-cut', long && !aboutOpen);
  more.hidden = !long;
  more.textContent = aboutOpen ? t('Weniger anzeigen', 'Show less') : t('Mehr anzeigen', 'Show more');
  more.setAttribute('aria-expanded', String(aboutOpen));
}
function renderAbout(bot) {
  const job = (bot.job || '').trim();
  $('#orbAbout').hidden = !job;
  if ($('#orbAboutText').textContent !== job) { aboutOpen = false; $('#orbAboutText').textContent = job; }
  if (job) fitAbout();
}

function selectPanelTab(tab) {
  const bot = currentBot(), group = bot ? null : currentGroup();
  const target = PANEL_ALIAS[tab] || tab;
  const valid = PANES.includes(target) ? target : 'activity';
  const before = PANES.indexOf($('#tabs [data-t][data-selected="true"]')?.dataset.t);
  $('#tabs')._segment?.setSelectedKey(valid);
  if (before >= 0 && before !== PANES.indexOf(valid)) $('.right').dataset.direction = PANES.indexOf(valid) > before ? 'forward' : 'back';
  $$('.right .pane').forEach(pane => { pane.hidden = pane.dataset.p !== (valid === 'activity' && group ? 'group' : valid); });
  // Only the library sorts and filters; the button keeps its place, so the tabs never move.
  $('#orbFileFilter').style.visibility = valid === 'bibliothek' ? '' : 'hidden';
  if (!bot && !group) return;
  if (valid === 'bibliothek') { resetLibrary(panelOwner); if (filePanel?.owner !== panelOwner) loadFiles(panelOwner); }
  else { closeFiles(); if (bot) renderAbout(bot); }
}

const computerName = () => COMPUTER.find(([id]) => id === store.get().serverState.computer)?.[1] || store.get().serverState.computer || t('Arbeitsrechner', 'Work computer');

const currentGroup = () => store.get().currentType === 'group' ? groupById(store.get().current?.id) : undefined;

/** The right panel of a group: its members where an Orbi has its activity, and the library with the files of its chat. */
function renderGroupPanel(group) {
  panelOwner = `groups/${group.id}`;
  const avatar = $('#orbisPanelAvatar'), members = group.members.map(botById).filter(Boolean);
  const look = `${group.id}|${members.map(bot => JSON.stringify(lookOf(bot))).join()}|${dark()}`;
  if (avatar.dataset.look !== look) { avatar.dataset.look = look; avatar.innerHTML = groupFigure(58, group); mountAll(avatar); }
  $$('.right [data-curname]').forEach(el => { el.textContent = group.name; });
  $('#editAv').setAttribute('aria-label', t('Gruppe bearbeiten', 'Edit group')); $('#editAv').title = t('Gruppe bearbeiten', 'Edit group');
  $('#orbisGroupList').innerHTML = members.map(bot => `<div class="row oo-group-row">${orbOf(bot, 28)}<span class="oo-row-text"><b>${esc(bot.name)}</b><small>${esc(bot.job || (bot.primary ? t('Koordinator', 'Coordinator') : 'Orbi'))}</small></span></div>`).join('');
  mountAll($('#orbisGroupList'));
  if (nav.get().panel) selectPanelTab(nav.get().panel);
}

function renderPanel() {
  const bot = currentBot(), group = bot ? null : currentGroup();
  $('#tabs [data-t="activity"] span').textContent = group ? t('Mitglieder', 'Members') : PANEL_TABS[0][1];
  if (group) { renderGroupPanel(group); return; }
  $('#editAv')?.setAttribute('aria-label', t('Orbi bearbeiten', 'Edit Orbi'));
  $('#editAv').title = t('Orbi bearbeiten', 'Edit Orbi');
  if (!bot) { closeFiles(); if (nav.get().panel) nav.setPanel(null); panelOwner = null; return; }
  if (panelOwner !== `bots/${bot.id}`) { panelOwner = `bots/${bot.id}`; aboutOpen = false; }
  const avatar = $('#orbisPanelAvatar'), look = `${JSON.stringify(lookOf(bot))}|${dark()}`;
  if (avatar.dataset.look !== look) { avatar.dataset.look = look; avatar.innerHTML = orbOf(bot, 70, 'data-state="blick" data-follow'); mountAll(avatar); }
  $$('.right [data-curname]').forEach(el => { el.textContent = bot.name; });
  renderBrowser();
  $('#orbisComputerCard').hidden = !can('liveScreen');
  $('#orbisComputerSummary').textContent = bot.working ? t('Arbeitet', 'Working') : t('Bereit', 'Ready');
  $('#orbisComputerCard').title = t(`${computerName()}: Bildschirm ansehen`, `${computerName()}: view screen`);
  $('#orbisComputerDot').className = `oo-dot ${bot.working ? 'ok' : 'off'}`;
  if (nav.get().panel) selectPanelTab(nav.get().panel);
}

/** Straight on the Mac the Orbi has no computer of its own and no screen to watch: one line says so, one whether its browser is
 *  there. Both lead to the settings that explain what is different here and what to install. */
function renderBrowser() {
  $('#orbisThisMac').hidden = $('#orbisBrowserRow').hidden = !onThisMac() || can('liveScreen');
  const state = macBrowser();
  $('#orbisBrowserDot').className = `oo-dot ${state === 'ready' ? 'ok' : 'off'}`;
  $('#orbisBrowserDot').hidden = state === 'loading'; // the ring says it already
  const text = $('#orbisBrowserText');
  if (state === 'loading') { if (!text.querySelector('.loading-ring')) text.innerHTML = loadingText(t('Wird eingerichtet …', 'Being set up …')); } // redrawn often: the ring must not start over
  else text.textContent = { ready: t('Bereit, läuft unsichtbar', 'Ready, runs in the background'), chrome: t('Installiere Google Chrome', 'Install Google Chrome') }[state];
}

function closeFiles() {
  if (!filePanel) return;
  filePanel.stop?.(); filePanel = null;
  $('#orbFiles').replaceChildren();
}

function resetLibrary(owner) {
  if (library.owner === owner) return;
  library = { owner, query: '', shown: {} };
  $('#orbFileSearch').value = '';
}

const collator = new Intl.Collator(lang, { numeric: true, sensitivity: 'base' });
const fileType = file => file.mediaType === 'inode/directory' ? file.mediaType : extensionOf(file.name) || file.mediaType;
const fileDate = file => new Date(file.createdAt).getTime() || 0;
/** Mac file names often arrive decomposed (NFD): both sides are composed before comparing. */
const plain = text => String(text).normalize('NFC').toLocaleLowerCase(lang);
/** Calendar days in the time zone of this device; a file without a date counts as old. */
const fileAge = file => fileDate(file) ? Math.max(0, daysAgo(fileDate(file))) : Infinity;
const IN_TIME = { today: age => age === 0, week: age => age <= 6, older: age => age > 6 };

function fileInfo(file) {
  const folder = file.mediaType === 'inode/directory';
  const count = folder ? t(`${file.files ?? 0} ${file.files === 1 ? 'Datei' : 'Dateien'}`, `${file.files ?? 0} ${file.files === 1 ? 'file' : 'files'}`) : '';
  const when = fileDate(file) ? new Date(file.createdAt).toLocaleString(lang === 'en' ? 'en-GB' : 'de-DE', { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }) : '';
  return [count, fileSizeLabel(file.size), when].filter(Boolean).join(' · ');
}

/** Searches, filters and sorts the whole stock, then cuts it into cards: by day only while sorted by date. */
function fileGroups(files) {
  const { key, desc, time, kind } = filePrefs, query = plain(library.query.trim());
  const visible = files.filter(file => {
    const preview = previewKind(file);
    return (!kind || kind === (preview === 'image' ? 'bilder' : preview === 'link' ? 'links' : 'dokumente'))
      && (!time || IN_TIME[time](fileAge(file))) && (!query || plain(file.name).includes(query));
  }).sort((a, b) => {
    const order = key === 'date' ? fileDate(a) - fileDate(b) : key === 'size' ? a.size - b.size
      : key === 'type' ? collator.compare(fileType(a), fileType(b)) : collator.compare(a.name, b.name);
    return (desc ? -1 : 1) * (order || collator.compare(a.name, b.name) || collator.compare(a.id, b.id));
  });
  if (key !== 'date') return { visible, groups: visible.length ? [{ id: 'all', title: '', files: visible }] : [] };
  const days = { today: [], week: [], older: [] };
  for (const file of visible) { const age = fileAge(file); days[age === 0 ? 'today' : age <= 6 ? 'week' : 'older'].push(file); }
  const groups = Object.entries(days).filter(([, list]) => list.length).map(([id, list]) => ({ id, title: TIMES[id], files: list }));
  return { visible, groups: desc ? groups : groups.reverse() };
}

function renderFiles() {
  if (!filePanel?.files) return;
  const { visible, groups } = fileGroups(filePanel.files);
  filePanel.visible = visible;
  const root = $('#orbFiles'), active = root.contains(document.activeElement) ? document.activeElement : null;
  const nodes = groups.map(group => {
    const section = document.createElement('section');
    section.className = 'oo-group-files'; section.dataset.group = group.id;
    section.innerHTML = `${group.title ? `<h4 id="orbFiles-${group.id}">${group.title}</h4>` : ''}<div class="oo-card"></div>`;
    if (group.title) section.setAttribute('aria-labelledby', `orbFiles-${group.id}`);
    else section.setAttribute('aria-label', t('Dateien', 'Files'));
    const limit = library.shown[group.id] || PAGE, card = section.lastElementChild;
    // Rows are made when they are first shown and kept, so their pictures stay.
    card.append(...group.files.slice(0, limit).map(file => {
      if (!filePanel.rows.has(file.id)) filePanel.rows.set(file.id, fileRow(file));
      return filePanel.rows.get(file.id);
    }));
    if (group.files.length > limit) card.insertAdjacentHTML('beforeend', `<button type="button" class="oo-more" data-file-more="${group.id}">${t('Mehr anzeigen', 'Show more')}</button>`);
    return section;
  });
  root.replaceChildren(...nodes);
  if (!visible.length) {
    const narrowed = filePanel.files.length;
    root.innerHTML = `<div class="oo-empty"><p>${!narrowed ? t('Noch keine Dateien. Was im Chat geteilt wird, erscheint hier.', 'No files yet. What is shared in the chat shows up here.')
      : library.query.trim() ? t(`Keine Datei passt zu „${esc(library.query.trim())}“.`, `No file matches “${esc(library.query.trim())}”.`) : t('Keine Dateien für diesen Filter.', 'No files match this filter.')}</p>${narrowed ? `<button type="button" class="btn small" data-file-reset>${library.query.trim() ? t('Suche und Filter zurücksetzen', 'Reset search and filters') : t('Filter entfernen', 'Remove filters')}</button>` : ''}</div>`;
  }
  const count = library.query.trim() || filePrefs.time || filePrefs.kind ? t(`${visible.length} ${visible.length === 1 ? 'Datei' : 'Dateien'}`, `${visible.length} ${visible.length === 1 ? 'file' : 'files'}`) : '';
  if ($('#orbFileCount').textContent !== count) $('#orbFileCount').textContent = count;
  if (active?.isConnected) active.focus({ preventScroll: true });
  filePanel.stop?.();
  filePanel.stop = observeFileThumbnails(root, visible.filter(file => !file.onlyOnMac), { native: nativeFiles() });
}

function fileRow(file) {
  const folder = file.mediaType === 'inode/directory', name = esc(file.name), id = esc(file.id), info = esc(fileInfo(file));
  const row = document.createElement('button');
  row.type = 'button'; row.className = 'oo-file';
  row.dataset.fileId = file.id;
  if (!folder) row.dataset.fileOpen = file.id;
  row.setAttribute('aria-haspopup', folder ? 'menu' : 'dialog');
  row.title = `${file.name}\n${fileInfo(file)}`;
  row.setAttribute('aria-label', folder ? t(`Ordner ${file.name}`, `Folder ${file.name}`) : t(`${file.name} öffnen`, `Open ${file.name}`));
  row.setAttribute('aria-describedby', `orbFileInfo-${file.id}`);
  row.innerHTML = `<span class="oo-file-image">${fileThumbnailHtml(file)}</span><span class="oo-file-name">${name}</span><span hidden id="orbFileInfo-${id}">${info}</span>`;
  return row;
}

async function loadFiles(owner) {
  if (!owner || nav.get().panel !== 'bibliothek') return;
  const root = $('#orbFiles');
  if (filePanel?.owner !== owner) { closeFiles(); filePanel = { owner, sequence: 0 }; }
  const panel = filePanel, seq = ++panel.sequence;
  root.setAttribute('aria-busy', 'true');
  resetLibrary(owner);
  if (!panel.files) root.innerHTML = `<p class="oo-empty" role="status">${loadingRing()} ${t('Dateien werden geladen …', 'Loading files …')}</p>`;
  try {
    // The pictures the server fetched for cards (card_images.rs names them) belong to their card, not to the files.
    const files = (await api(`${owner}/attachments`, 'GET', undefined, true)).filter(file => !/^karte-[\w-]+\.\w+$/.test(file.name));
    if (seq !== panel.sequence || filePanel !== panel) return;
    panel.rows = new Map([...panel.rows || []].filter(([key]) => files.some(file => file.id === key)));
    panel.files = files;
    renderFiles();
  } catch (error) {
    if (seq !== panel.sequence || filePanel !== panel) return;
    panel.stop?.(); panel.files = null;
    root.innerHTML = `<div class="oo-empty" role="alert"><p>${esc(error.status === 404 ? t('Dateien gibt es auf diesem Server noch nicht.', 'This server does not have files yet.') : germanError(error))}</p><button class="btn small" type="button" data-file-retry>${t('Erneut versuchen', 'Try again')}</button></div>`;
  } finally {
    if (seq === panel.sequence && filePanel === panel) root.removeAttribute('aria-busy');
  }
}

async function deleteAttachment(id) {
  // A card of a file on the Mac is only a pointer: the file itself is never touched.
  const onlyOnMac = filePanel?.files?.find(file => String(file.id) === String(id))?.onlyOnMac;
  // The confirmed row disappears: focus moves to the next file (or the one before, or the search).
  const ids = [...document.querySelectorAll('#orbFiles .oo-file')].map(row => row.dataset.fileId);
  const index = ids.indexOf(String(id)), neighbour = ids[index + 1] ?? ids[index - 1];
  try {
    const yes = await question({ run: () => api(`attachments/${encodeURIComponent(id)}`, 'DELETE'), title: t('Datei löschen?', 'Delete file?'), text: onlyOnMac ? t('Nur der Eintrag wird entfernt. Die Datei bleibt auf deinem Mac.', 'Only the entry is removed. The file stays on your Mac.') : t('Die Datei wird gelöscht. Nachrichten, in denen du sie schon verschickt hast, bleiben, wie sie sind.', 'The file will be deleted. Messages where you already sent it stay as they are.'), confirm: t('Löschen', 'Delete') });
    if (!yes) return;
    toast(t('Datei gelöscht', 'File deleted'));
    await loadFiles(panelOwner);
    const next = neighbour && document.querySelector(`#orbFiles .oo-file[data-file-id="${CSS.escape(neighbour)}"]`);
    (next || $('#orbFileSearch')).focus();
  } catch (error) { toast(germanError(error), true); }
}

/** One row per note; a heading above notes becomes their second line. Settings → Wissen shows them too. */
export function memoryEntries(text) {
  const entries = [];
  let section = '';
  for (const raw of String(text || '').split('\n')) {
    const line = raw.trim();
    if (!line) continue;
    const heading = line.match(/^#{1,6}\s+(.*)$/);
    if (heading) { section = { Job: t('Aufgabe', 'Job'), Rules: t('Regel', 'Rule'), WorkLog: t('Erledigt', 'Done') }[heading[1]] || heading[1]; continue; }
    const title = line.replace(/^([-*+]|\d+[.)])\s+/, '').replace(/[*_`]/g, '');
    if (!/^(noch offen|todo|tbd|-)\.?$/i.test(title)) entries.push({ title, sub: section });
  }
  return entries;
}

/* ------------------------------------------------------------------ computer dialog (04.06, 04.08) */
let rfb = null, screenAuthRfb = null, computerBotId = null;
/** The server owns the takeover (`bot.takeover`), so a reload or a second window shows the true state. */
const taken = bot => !!bot?.takeover;
const screenState = (kind, text = '') => {
  const screen = $('#screen');
  if (!screen) return;
  screen.dataset.state = kind;
  const name = botById(computerBotId)?.name || t('Der Orbi', 'The Orbi');
  screen.innerHTML = kind === 'connect' ? `<span class="oo-connect">${loadingRing(14)}${esc(text || t('Verbinde Bildschirm …', 'Connecting screen …'))}</span>`
    : kind === 'error' ? `<span class="oo-none"><span class="oo-none-orbi" aria-hidden="true">${botById(computerBotId) ? orbOf(botById(computerBotId), 64) : orb('rundi', 64)}</span><small>${esc(text || t(`Gerade ist nichts zu sehen. Sobald ${name} den Computer benutzt, siehst du hier live zu.`, `There is nothing to see right now. As soon as ${name} uses the computer, you can watch live here.`))}</small></span>` : '';
  if (kind === 'error') mountAll(screen);
};
/** The dialog takes the shape of the computer's screen (fallback 16:10). */
const screenRatio = (width, height) => { if (width > 0 && height > 0) $('#orbisComputer')?.style.setProperty('--pc-ratio', String(width / height)); };
/** The picture comes back by itself while the window is open: after a restart of the server or of the
    computer, a dropped line or a sleep. `screenTries` counts failed tries in a row, `screenAsked` stops
    the loop when the screen wants a login (a Mac): only the user can answer that. */
let screenTimer = 0, screenTries = 0, screenAsked = false;
const SCREEN_WAITS = [500, 1000, 2000, 4000, 8000];
function closeScreen() { clearTimeout(screenTimer); screenTries = 0; screenAsked = false; const old = rfb; rfb = null; old?.disconnect(); screenAuthRfb = null; screenAuthCtl?.close(false); }
/** Tries again now if there is no picture (the tab is back, the line is back, the Orbi started to work). */
function wakeScreen(fresh = false) {
  if (!computerCtl || screenAsked || (rfb && !fresh)) return;
  screenTries = 0;
  connectScreen(true);
}

/** noVNC measures the window as it is drawn. While it opens it is drawn smaller, and the picture would stay so: measure again at rest. */
async function fitScreen(session) {
  const moves = document.getAnimations().filter(move => move.effect?.target?.contains?.($('#screen')) && move.effect.getComputedTiming().iterations !== Infinity);
  await Promise.allSettled(moves.map(move => move.finished));
  if (rfb === session) session.scaleViewport = true;
}

function connectScreen(again = false) {
  const bot = botById(computerBotId);
  if (!bot) return;
  clearTimeout(screenTimer);
  if (!window.RFB) { screenState('connect'); screenTimer = setTimeout(connectScreen, 300, again); return; }
  const old = rfb;
  rfb = null;
  old?.disconnect();
  // A try in the background keeps the words that are there, so that nothing flickers.
  if (!again) { screenTries = 0; screenAsked = false; }
  if (!again || $('#screen').dataset.state === 'live') screenState('connect');
  $('#screen .oo-vnc')?.remove();
  const protocol = location.protocol === 'https:' ? 'wss' : 'ws';
  const holder = document.createElement('div');
  holder.className = 'oo-vnc';
  $('#screen').append(holder);
  const session = new window.RFB(holder, `${protocol}://${location.host}/api/bots/${bot.id}/screen`);
  rfb = session; session.scaleViewport = true; session.resizeSession = false; session.viewOnly = !taken(bot);
  // The framebuffer size is the size of noVNC's canvas (its private fields may change with an update).
  const canvasRatio = () => { const canvas = holder.querySelector('canvas'); if (canvas) screenRatio(canvas.width, canvas.height); };
  session.addEventListener('connect', () => {
    if (rfb !== session) return;
    screenTries = 0; screenAsked = false;
    $('#screen').dataset.state = 'live';
    $('#screen').querySelectorAll('.oo-connect, .oo-none').forEach(old => { old.remove(); });
    session.viewOnly = !taken(botById(computerBotId));
    if (!session.viewOnly) session.focus();
    canvasRatio();
    fitScreen(session);
  });
  session.addEventListener('desktopname', canvasRatio);
  session.addEventListener('credentialsrequired', event => { screenAsked = true; askScreenAuth(session, event.detail.types); });
  session.addEventListener('disconnect', () => {
    if (rfb !== session) return;
    rfb = null;
    const wasLive = $('#screen').dataset.state === 'live';
    if (screenAsked) { screenState('error', t('Nicht verbunden. Schließ das Fenster und öffne es neu, um dich noch einmal anzumelden.', 'Not connected. Close the window and open it again to sign in once more.')); return; }
    screenTries += 1;
    if (wasLive || screenTries === 1) screenState('connect', wasLive ? t('Verbindung unterbrochen. Verbinde neu …', 'Connection lost. Reconnecting …') : '');
    else if (screenTries === 3) screenState('error');
    screenTimer = setTimeout(connectScreen, SCREEN_WAITS[Math.min(screenTries, SCREEN_WAITS.length) - 1], true);
  });
}

/** Screen (VNC) credentials are asked per connection and never stored. */
let screenAuthCtl = null;
function askScreenAuth(session, types) {
  screenAuthCtl?.close(false);
  screenAuthRfb = session;
  screenAuthCtl = modal({
    title: t('Anmeldung für den Bildschirm', 'Sign-in for the screen'), form: true, start: types.includes('username') ? '#screenAuthUser' : '#screenAuthPassword',
    body: `<p>${t('Nur für diese Verbindung. Die Zugangsdaten werden nicht gespeichert.', 'Only for this connection. The login details are not saved.')}</p>
      ${types.includes('username') ? `<label class="fld"><span>${t('Benutzername auf dem Mac', 'Username on the Mac')}</span><input class="field" id="screenAuthUser" autocomplete="username"></label>` : ''}
      <label class="fld"><span>${t('Passwort', 'Password')}</span><input class="field" id="screenAuthPassword" type="password" autocomplete="current-password" required></label>`,
    foot: `<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button type="submit" class="btn primary">${t('Verbinden', 'Connect')}</button>`,
    onClose: () => { screenAuthRfb = null; screenAuthCtl = null; },
    onOpen: (layer, ctl) => {
      layer.id = 'screenAuth';
      layer.onsubmit = event => {
        event.preventDefault();
        screenAuthRfb?.sendCredentials({ username: $('#screenAuthUser')?.value || '', password: $('#screenAuthPassword').value });
        ctl.close(true);
      };
    },
  });
}

let computerCtl = null, computerWorked = false;
/** Hands the control back for a window that is closed. A failure is said: the Orbi stays paused until the user lets it go on. */
async function giveBack(id) {
  try { await api(`bots/${id}/takeover`, 'POST', { on: false }, true); putBot({ id, takeover: false }); }
  catch (error) { toast(germanError(error), true); }
}
function buildComputer() {
  computerCtl = modal({
    title: t('Arbeitsrechner', 'Work computer'), className: 'free oo-computer-dialog',
    body: `<div class="oo-computer-content">
      <div class="oo-screen" id="screen"></div>
      <div class="oo-computer-footer"><div class="oo-computer-words"><span class="oo-status"><i class="oo-dot" id="pcDot"></i><span id="pcState"></span></span><p class="oo-takeover-help" id="takeoverHelp"></p></div>
        <span class="oo-computer-buttons"><button type="button" class="btn primary" id="takeoverBtn" title="${t('Du steuerst selbst, der Orbi wartet so lange', 'You take control, the Orbi waits meanwhile')}" aria-describedby="takeoverHelp">${t('Selbst steuern', 'Take control')}</button><button type="button" class="btn primary" id="finishTakeover" hidden>${t('Zurückgeben', 'Give back')}</button></span></div>
    </div>`,
    onClose: () => {
      const bot = botById(computerBotId);
      computerCtl = null;
      closeScreen();
      // Closing the window must not leave the Orbi paused in takeover: give the control back.
      if (taken(bot)) giveBack(bot.id);
    },
    onOpen: layer => {
      layer.id = 'orbisComputer';
      $('#takeoverBtn').onclick = async () => {
        const bot = botById(computerBotId);
        if (!bot) return;
        setBusy($('#takeoverBtn'));
        try {
          await api(`bots/${bot.id}/takeover`, 'POST', { on: true });
          putBot({ id: bot.id, takeover: true });
          // Closed (or on to another Orbi) before the answer came: nobody is steering this one.
          if (!computerCtl || computerBotId !== bot.id) { await giveBack(bot.id); return; }
          renderComputer(); if (rfb) rfb.focus(); else wakeScreen();
        } catch (error) { toast(germanError(error), true); }
        finally { setBusy($('#takeoverBtn'), false); }
      };
      $('#finishTakeover').onclick = async () => {
        const bot = botById(computerBotId);
        if (!bot) return;
        setBusy($('#finishTakeover'));
        try { await api(`bots/${bot.id}/takeover`, 'POST', { on: false }); putBot({ id: bot.id, takeover: false }); renderComputer(); }
        catch (error) { toast(germanError(error), true); }
        finally { setBusy($('#finishTakeover'), false); }
      };
    },
  });
}

function renderComputer() {
  const bot = botById(computerBotId);
  if (!bot || !computerCtl) return;
  const mine = taken(bot);
  if (rfb) rfb.viewOnly = !mine;
  // The Orbi starts to work: its computer may be up now.
  if (bot.working && !computerWorked) wakeScreen();
  computerWorked = !!bot.working;
  $('#pcDot').className = `oo-dot ${mine ? 'needs' : bot.working ? 'ok' : 'off'}`;
  $('#pcState').textContent = mine ? t('Du steuerst', 'You are in control')
    : bot.working ? bot.status ? `${bot.name}: ${serverText(bot.status)}` : t(`${bot.name} arbeitet`, `${bot.name} is working`) : t(`${bot.name} ist bereit`, `${bot.name} is ready`);
  $('#takeoverBtn').hidden = mine;
  $('#takeoverBtn').title = t(`Du steuerst selbst, ${bot.name} wartet so lange`, `You take control, ${bot.name} waits meanwhile`);
  $('#takeoverHelp').textContent = mine ? t(`${bot.name} ist pausiert und macht weiter, wenn du zurückgibst.`, `${bot.name} is paused and carries on when you give control back.`) : t(`Steuerst du selbst, wartet ${bot.name} so lange.`, `While you control it, ${bot.name} waits.`);
  $('#finishTakeover').hidden = !mine;
}

export function openComputer(botId = currentBot()?.id) {
  const bot = botById(botId);
  if (!bot || !can('liveScreen')) return;
  closeMenus();
  if (computerCtl && computerBotId !== bot.id) computerCtl.close(false); // another Orbi's computer: close this one first (hands its control back)
  computerBotId = bot.id;
  if (!computerCtl) buildComputer();
  computerWorked = !!bot.working;
  renderComputer();
  connectScreen();
}

let migrationDone = false;
/** Hands the old browser-owned looks to the server once (POST /api/migrations/browser), then forgets them. */
async function migrateLooks() {
  const bots = store.get().bots;
  if (migrationDone || !bots.some(bot => Object.hasOwn(bot, 'figure'))) return;
  migrationDone = true;
  if (localStorage.getItem('orbi-look') === null) return;
  const looks = Object.fromEntries(Object.entries(legacyLooks).map(([id, look]) => [id, { shape: look?.shape || look?.figure, color: look?.color || null }]));
  try {
    await api('migrations/browser', 'POST', { looks }, true);
    localStorage.removeItem('orbi-look');
    legacyLooks = {};
    await reloadState();
  } catch {} // shortcut: one try per page load; the old key stays for the next load.
}

let initialized = false;
export function initOrbis() {
  if (initialized) return;
  initialized = true;
  buildPanel();
  store.subscribe(() => { renderPanel(); renderComputer(); migrateLooks(); });
  nav.subscribe((state, previous) => {
    if (!state.panel) closeFiles();
    if (state.panel === 'computer') {
      // Figma 04.06: the computer is a dialog. Callers that still ask for the old "computer"
      // panel get the dialog (synchronously, so #takeoverBtn exists right away).
      openComputer(currentBot()?.id);
      const back = previous.panel === 'computer' ? null : previous.panel;
      queueMicrotask(() => nav.setPanel(back));
      return;
    }
    if (state.panel !== previous.panel && state.panel) {
      selectPanelTab(state.panel);
      // A former panel name is replaced by the tab that now shows it.
      if (PANEL_ALIAS[state.panel]) queueMicrotask(() => nav.setPanel(PANEL_ALIAS[state.panel]));
    }
  });
  document.addEventListener('keydown', event => {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'n' && !document.querySelector('.ob')) {
      event.preventDefault();
      if (!document.querySelector('.modal.open')) openEditor(null); // an open dialog keeps what was typed into it
    }
  }, true);
  const press = (selector, action) => $(selector).addEventListener('click', event => { event.preventDefault(); action(); });
  const editHere = () => (currentBot() ? openEditor(currentBot()) : currentGroup() && openGroupEditor(currentGroup()));
  press('#editAv', editHere);
  press('#orbisPanelSettings', editHere);
  press('#orbisGroupEdit', editHere);
  press('#closeRight', () => {
    const held = document.activeElement === $('#closeRight');
    nav.setPanel(null);
    if (held) $('#pill').focus({ preventScroll: true }); // back to the button that opens it
  });
  window.addEventListener('orbit:open-orbi-editor', event => openEditor(event.detail?.botId ? botById(event.detail.botId) : null, event.detail?.tab));
  window.addEventListener('orbit:open-group-editor', event => openGroupEditor(event.detail?.groupId ? groupById(event.detail.groupId) : null, event.detail?.botId));
  window.addEventListener('orbit:theme', () => renderPanel());
  window.addEventListener('orbit:resync', () => { loadFiles(panelOwner); if (nav.get().panel) renderPanel(); wakeScreen(); });
  window.addEventListener('online', () => wakeScreen());
  document.addEventListener('visibilitychange', () => { if (!document.hidden) wakeScreen(); });
  // After a sleep the old line may look alive for minutes and show a still picture.
  let tick = Date.now();
  setInterval(() => { const now = Date.now(), slept = now - tick > 90_000; tick = now; if (slept && !document.hidden) wakeScreen(true); }, 4000);
  onServerEvent(value => {
    // An upload names its Orbi inside the attachment ({type:'attachment', attachment:{botId}}), a deletion at the top.
    if (value.type === 'attachmentDeleted' && value.attachmentId) forgetThumbnails(value.attachmentId);
    const botId = value.type === 'attachment' ? value.attachment?.botId : value.type === 'attachmentDeleted' ? value.botId : null;
    // A file belongs to a group from the message that shows it; a deleted one may belong to any member.
    const message = value.type === 'groupMessage' ? value.message : null, known = id => filePanel?.files?.some(file => file.id === id);
    const inGroup = message ? panelOwner === `groups/${message.groupId}` && message.attachments?.some(file => !known(file.id))
      : value.type === 'messagesCleared' ? value.chatType === 'group' && panelOwner === `groups/${value.chatId}`
        : value.type === 'attachmentDeleted' && panelOwner?.startsWith('groups/') && known(value.attachmentId);
    if (botId && panelOwner === `bots/${botId}` || inGroup) loadFiles(panelOwner);
  });
  renderPanel();
}

initOrbis();
