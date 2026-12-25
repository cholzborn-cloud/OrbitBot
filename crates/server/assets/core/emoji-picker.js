// HeroUI Emoji Picker (ADR 19): searchable emoji grid with category bar, skin tones and recent emoji.
// Anatomy (HeroUI parts): button.emoji-picker__trigger > span.emoji-picker__value, then
// .emoji-picker__popover > .emoji-picker__content > [search field + .emoji-picker__skin-tone-picker]
// + .emoji-picker__grid (role=listbox) > .emoji-picker__item (role=option) | .emoji-picker__empty,
// + .emoji-picker__footer (category bar). Skin tones: .emoji-picker__skin-tone-options > .emoji-picker__skin-tone-option.
// Keyboard (React Aria Autocomplete): focus stays in the search input; arrows move a virtual focus
// (data-focused + aria-activedescendant) through the grid, Up/Down by one row; Home/End; Enter picks; Escape closes.
// Three ways in: createEmojiPicker() (trigger + popover), openEmojiPicker(anchor) (popover at any button),
// mountEmojiPicker(container) (inline panel, e.g. inside the message menu). Styles: core/emoji-picker.css.
import { t } from './i18n.js';
import { svg } from './icons.js';
import { openPopover, isKeyboardModality, listNavigation, pressStates } from './popover.js';
import { closeButton, composing, esc } from './ui.js';

// ---------------------------------------------------------------- data
// One line per category: "emoji english name|deutscher name", entries split by ";". A * after the emoji
// marks one that takes a skin tone.
const DATA = [
  ['smileys', 'Smileys', 'Smileys', '😀', `😀 grinning face|grinsen;😃 grinning big eyes|freuen;😄 grinning smiling eyes|lachen;😁 beaming face|strahlen;😆 squinting laugh|kichern;😅 sweat smile|erleichtert;🤣 rolling on the floor laughing|kugeln vor lachen;😂 tears of joy|tränen lachen;🙂 slightly smiling|lächeln;🙃 upside down|kopfüber;🫠 melting face|schmelzen;😉 winking|zwinkern;😊 smiling eyes|verlegen;😇 halo|engel;🥰 smiling hearts|verliebt herzen;😍 heart eyes|verliebt;🤩 star struck|begeistert;😘 blowing a kiss|kuss;😗 kissing|küssen;☺️ smiling|lächeln;😚 kissing closed eyes|küsschen;😙 kissing smiling eyes|pfeifen;🥲 smiling tear|gerührt;😋 savoring food|lecker;😛 tongue|zunge;😜 winking tongue|frech;🤪 zany|verrückt;😝 squinting tongue|albern;🤑 money mouth|geld;🤗 hugging|umarmung;🤭 hand over mouth|kichern hand;🫢 open eyes hand over mouth|erstaunt;🫣 peeking eye|spähen;🤫 shushing|psst;🤔 thinking|denken;🫡 saluting|salut;🤐 zipper mouth|schweigen;🤨 raised eyebrow|skeptisch;😐 neutral|neutral;😑 expressionless|ausdruckslos;😶 no mouth|sprachlos;🫥 dotted line face|unsichtbar;😏 smirking|schief grinsen;😒 unamused|genervt;🙄 rolling eyes|augen rollen;😬 grimacing|grimasse;🤥 lying|lügen;🫨 shaking face|zittern;😌 relieved|erleichtert;😔 pensive|nachdenklich;😪 sleepy|müde;🤤 drooling|sabbern;😴 sleeping|schlafen;😷 medical mask|maske;🤒 thermometer|krank;🤕 head bandage|verletzt;🤢 nauseated|übel;🤮 vomiting|kotzen;🤧 sneezing|niesen;🥵 hot|heiß;🥶 cold|kalt;🥴 woozy|benommen;😵 dizzy|schwindelig;🤯 exploding head|überrascht;🤠 cowboy|cowboy;🥳 partying|feiern;🥸 disguised|verkleidet;😎 sunglasses|cool;🤓 nerd|nerd;🧐 monocle|prüfen;😕 confused|verwirrt;🫤 diagonal mouth|unsicher;😟 worried|besorgt;🙁 slightly frowning|enttäuscht;😮 open mouth|staunen;😯 hushed|still;😲 astonished|erstaunt;😳 flushed|rot werden;🥺 pleading|bitte;🥹 holding back tears|tränen zurückhalten;😦 frowning open mouth|bestürzt;😧 anguished|gequält;😨 fearful|ängstlich;😰 anxious sweat|nervös;😥 sad relieved|enttäuscht erleichtert;😢 crying|traurig;😭 loudly crying|weinen;😱 screaming|schreien;😖 confounded|verwirrt;😣 persevering|durchhalten;😞 disappointed|enttäuscht;😓 downcast sweat|niedergeschlagen;😩 weary|erschöpft;😫 tired|kaputt;🥱 yawning|gähnen;😤 steam from nose|triumph;😡 pouting|wütend;😠 angry|sauer;🤬 cursing|fluchen;😈 smiling horns|teufel;👿 angry horns|böse;💀 skull|totenkopf;💩 pile of poo|kacke;🤡 clown|clown;👻 ghost|geist;👽 alien|außerirdisch;🤖 robot|roboter`],
  ['people', 'People', 'Menschen', '👋', `👋* waving hand|winken;🤚* raised back of hand|hand;✋* raised hand|hand hoch;🖖* vulcan salute|vulkanier;👌* ok hand|ok;🤌* pinched fingers|italienisch;🤏* pinching hand|bisschen;✌️* victory hand|frieden;🤞* crossed fingers|daumen drücken;🫰* hand with index finger and thumb crossed|herz finger;🤟* love you gesture|liebe dich;🤘* horns|rock;🤙* call me|ruf an;👈* pointing left|links;👉* pointing right|rechts;👆* pointing up|oben;👇* pointing down|unten;☝️* index pointing up|zeigen;👍* thumbs up|daumen hoch gut;👎* thumbs down|daumen runter schlecht;✊* raised fist|faust;👊* oncoming fist|faustschlag;🤛* left fist|faust links;🤜* right fist|faust rechts;👏* clapping hands|klatschen applaus;🙌* raising hands|hurra;🫶* heart hands|herz hände;👐* open hands|offene hände;🤲* palms up|bitten;🤝 handshake|handschlag;🙏* folded hands|danke bitte beten;✍️* writing hand|schreiben;💅* nail polish|nagellack;🤳* selfie|selfie;💪* flexed biceps|stark muskeln;👀 eyes|augen schauen;👁️ eye|auge;👅 tongue|zunge;👄 mouth|mund;🧠 brain|gehirn;👶* baby|baby;🧒* child|kind;👦* boy|junge;👧* girl|mädchen;🧑* person|person;👨* man|mann;👩* woman|frau;🧓* older person|ältere person;🙋* person raising hand|melden;🤷* person shrugging|schulterzucken;🤦* person facepalming|facepalm;🙇* person bowing|verbeugen;💁* person tipping hand|info;🙆* person gesturing ok|ok geste;🙅* person gesturing no|nein geste;🧑‍💻 technologist|programmierer;🧑‍🏫 teacher|lehrer;🧑‍🎓 student|schüler student;🧑‍🍳 cook|koch;🧑‍🚀 astronaut|astronaut;🏃* person running|rennen;🚶* person walking|gehen;💃* woman dancing|tanzen;🕺* man dancing|tanzen;🧘* person in lotus position|yoga;🛌 person in bed|bett;👫 couple|paar;👪 family|familie`],
  ['nature', 'Animals & Nature', 'Tiere & Natur', '🐶', `🐶 dog face|hund;🐱 cat face|katze;🐭 mouse|maus;🐹 hamster|hamster;🐰 rabbit|hase;🦊 fox|fuchs;🐻 bear|bär;🐼 panda|panda;🐨 koala|koala;🐯 tiger|tiger;🦁 lion|löwe;🐮 cow|kuh;🐷 pig|schwein;🐸 frog|frosch;🐵 monkey|affe;🙈 see no evil|nichts sehen;🙉 hear no evil|nichts hören;🙊 speak no evil|nichts sagen;🐔 chicken|huhn;🐧 penguin|pinguin;🐦 bird|vogel;🦆 duck|ente;🦉 owl|eule;🦄 unicorn|einhorn;🐝 honeybee|biene;🦋 butterfly|schmetterling;🐌 snail|schnecke;🐞 lady beetle|marienkäfer;🐢 turtle|schildkröte;🐍 snake|schlange;🐙 octopus|krake;🐬 dolphin|delfin;🐳 whale|wal;🦈 shark|hai;🐘 elephant|elefant;🦒 giraffe|giraffe;🐎 horse|pferd;🌵 cactus|kaktus;🌲 evergreen tree|tanne;🌳 tree|baum;🌴 palm tree|palme;🌱 seedling|keimling;🍀 four leaf clover|kleeblatt glück;🍁 maple leaf|ahornblatt;🍂 fallen leaves|herbst;🌷 tulip|tulpe;🌹 rose|rose;🌻 sunflower|sonnenblume;🌸 cherry blossom|kirschblüte;💐 bouquet|blumenstrauß;🌞 sun with face|sonne;🌙 crescent moon|mond;⭐ star|stern;🌟 glowing star|leuchtender stern;⚡ high voltage|blitz;🔥 fire|feuer;🌈 rainbow|regenbogen;☀️ sun|sonne;⛅ sun behind cloud|wolkig;🌧️ rain|regen;❄️ snowflake|schnee;🌊 water wave|welle meer;💧 droplet|tropfen`],
  ['food', 'Food & Drink', 'Essen & Trinken', '🍎', `🍎 red apple|apfel;🍐 pear|birne;🍊 tangerine|mandarine;🍋 lemon|zitrone;🍌 banana|banane;🍉 watermelon|wassermelone;🍇 grapes|trauben;🍓 strawberry|erdbeere;🫐 blueberries|blaubeeren;🍒 cherries|kirschen;🍑 peach|pfirsich;🥭 mango|mango;🍍 pineapple|ananas;🥥 coconut|kokosnuss;🥝 kiwi|kiwi;🍅 tomato|tomate;🥑 avocado|avocado;🥦 broccoli|brokkoli;🥕 carrot|karotte;🌽 corn|mais;🥔 potato|kartoffel;🥐 croissant|croissant;🍞 bread|brot;🥨 pretzel|brezel;🧀 cheese|käse;🥚 egg|ei;🍳 cooking|braten;🥞 pancakes|pfannkuchen;🥓 bacon|speck;🍔 hamburger|burger;🍟 french fries|pommes;🍕 pizza|pizza;🌭 hot dog|hotdog;🥪 sandwich|sandwich;🌮 taco|taco;🍝 spaghetti|nudeln;🍜 noodles|ramen;🍣 sushi|sushi;🍦 ice cream|eis;🍩 doughnut|donut;🍪 cookie|keks;🎂 birthday cake|geburtstag torte;🍰 cake|kuchen;🧁 cupcake|cupcake;🍫 chocolate|schokolade;🍬 candy|bonbon;🍿 popcorn|popcorn;☕ coffee|kaffee;🍵 tea|tee;🧃 juice box|saft;🥤 cup with straw|becher;🍺 beer|bier;🍻 clinking beer|prost;🥂 clinking glasses|anstoßen;🍷 wine|wein;🍹 tropical drink|cocktail;🍾 champagne|sekt;🧊 ice|eiswürfel`],
  ['activity', 'Activities', 'Aktivitäten', '⚽', `⚽ soccer ball|fußball;🏀 basketball|basketball;🏈 american football|football;⚾ baseball|baseball;🎾 tennis|tennis;🏐 volleyball|volleyball;🏓 ping pong|tischtennis;🏸 badminton|badminton;🥅 goal net|tor;⛳ golf|golf;🏹 bow and arrow|bogen;🎣 fishing|angeln;🥊 boxing glove|boxen;🎽 running shirt|laufen;🛹 skateboard|skateboard;⛸️ ice skate|schlittschuh;🎿 skis|ski;🏆 trophy|pokal sieg;🥇 gold medal|gold erster;🥈 silver medal|silber zweiter;🥉 bronze medal|bronze dritter;🏅 sports medal|medaille;🎖️ military medal|orden;🎉 party popper|party konfetti;🎊 confetti ball|konfetti;🎈 balloon|ballon;🎁 gift|geschenk;🎄 christmas tree|weihnachtsbaum;🎃 jack o lantern|kürbis;🎆 fireworks|feuerwerk;✨ sparkles|funkeln;🎮 video game|spiel;🎲 die|würfel;🧩 puzzle|puzzle;♟️ chess pawn|schach;🎯 bullseye|ziel treffer;🎨 palette|malen kunst;🎬 clapper board|film;🎤 microphone|mikrofon;🎧 headphone|kopfhörer;🎸 guitar|gitarre;🎹 keyboard|klavier;🥁 drum|trommel;🎻 violin|geige;🎵 musical note|musik note`],
  ['travel', 'Travel & Places', 'Reisen & Orte', '🚗', `🚗 car|auto;🚕 taxi|taxi;🚌 bus|bus;🚎 trolleybus|oberleitungsbus;🏎️ racing car|rennwagen;🚓 police car|polizei;🚑 ambulance|krankenwagen;🚒 fire engine|feuerwehr;🚚 truck|lastwagen;🚲 bicycle|fahrrad;🛴 scooter|roller;🏍️ motorcycle|motorrad;🚂 locomotive|lok;🚆 train|zug;🚇 metro|ubahn;✈️ airplane|flugzeug;🛫 departure|abflug;🛬 arrival|ankunft;🚀 rocket|rakete;🛸 flying saucer|ufo;🚁 helicopter|hubschrauber;⛵ sailboat|segelboot;🚢 ship|schiff;⚓ anchor|anker;🗺️ world map|karte;🧭 compass|kompass;🏔️ snow capped mountain|berg;🏕️ camping|zelten;🏖️ beach|strand;🏝️ island|insel;🏠 house|haus;🏡 house with garden|garten haus;🏢 office building|büro;🏥 hospital|krankenhaus;🏫 school|schule;🏰 castle|schloss;🗼 tokyo tower|turm;🗽 statue of liberty|freiheitsstatue;⛪ church|kirche;🌍 globe europe africa|erde welt;🌆 cityscape at dusk|stadt;🌃 night with stars|nacht;🎡 ferris wheel|riesenrad;🎢 roller coaster|achterbahn;⛽ fuel pump|tankstelle;🚦 traffic light|ampel;🚧 construction|baustelle`],
  ['objects', 'Objects', 'Gegenstände', '💡', `💡 light bulb|idee glühbirne;🔦 flashlight|taschenlampe;🕯️ candle|kerze;📱 mobile phone|handy;💻 laptop|laptop computer;🖥️ desktop computer|bildschirm;⌨️ keyboard|tastatur;🖱️ computer mouse|maus;🖨️ printer|drucker;💾 floppy disk|diskette speichern;📷 camera|kamera;🎥 movie camera|filmkamera;📺 television|fernseher;📻 radio|radio;⏰ alarm clock|wecker;⌛ hourglass|sanduhr;⏱️ stopwatch|stoppuhr;📅 calendar|kalender;📆 tear off calendar|termin;🗓️ spiral calendar|planer;📝 memo|notiz;✏️ pencil|bleistift;🖊️ pen|stift;📌 pushpin|pin;📎 paperclip|büroklammer;✂️ scissors|schere;📁 file folder|ordner;📂 open folder|offener ordner;📄 page|dokument seite;📊 bar chart|diagramm;📈 chart increasing|steigend;📉 chart decreasing|fallend;📋 clipboard|klemmbrett;📚 books|bücher;📖 open book|buch lesen;🔖 bookmark|lesezeichen;🏷️ label|etikett;✉️ envelope|brief;📧 e mail|email;📦 package|paket;🔑 key|schlüssel;🔒 locked|schloss zu;🔓 unlocked|offen;🔨 hammer|hammer;🔧 wrench|schraubenschlüssel;⚙️ gear|zahnrad einstellungen;🧰 toolbox|werkzeugkasten;🧲 magnet|magnet;🧪 test tube|reagenzglas;🔬 microscope|mikroskop;🔭 telescope|teleskop;💊 pill|tablette;🩺 stethoscope|stethoskop;💰 money bag|geld;💳 credit card|karte bezahlen;💎 gem|diamant;🛒 shopping cart|einkaufen;🎒 backpack|rucksack;👓 glasses|brille;🧸 teddy bear|teddy;🔔 bell|glocke;📣 megaphone|megafon;🗑️ wastebasket|papierkorb`],
  ['symbols', 'Symbols', 'Symbole', '🔣', `❤️ red heart|herz liebe;🧡 orange heart|orangenes herz;💛 yellow heart|gelbes herz;💚 green heart|grünes herz;💙 blue heart|blaues herz;💜 purple heart|lila herz;🖤 black heart|schwarzes herz;🤍 white heart|weißes herz;🤎 brown heart|braunes herz;💔 broken heart|gebrochenes herz;❤️‍🔥 heart on fire|feuriges herz;💕 two hearts|zwei herzen;💖 sparkling heart|funkelndes herz;💯 hundred points|hundert;💥 collision|knall;💫 dizzy|schwindel stern;💬 speech balloon|sprechblase;💭 thought balloon|gedanke;💤 zzz|schlafen;✅ check mark button|erledigt haken;☑️ check box|abhaken;✔️ check mark|haken;❌ cross mark|kreuz falsch;❎ cross mark button|nein;➕ plus|plus;➖ minus|minus;❓ question mark|frage;❗ exclamation mark|ausrufezeichen;‼️ double exclamation|wichtig;⚠️ warning|warnung;🚫 prohibited|verboten;⛔ no entry|kein zutritt;🔴 red circle|rot;🟠 orange circle|orange;🟡 yellow circle|gelb;🟢 green circle|grün;🔵 blue circle|blau;🟣 purple circle|lila;⚫ black circle|schwarz;⚪ white circle|weiß;🔺 red triangle|dreieck;🔷 blue diamond|raute;♻️ recycling|recycling;🆗 ok button|ok;🆕 new button|neu;🆒 cool button|cool;🔝 top arrow|top;🔄 counterclockwise arrows|neu laden;🔁 repeat|wiederholen;▶️ play button|abspielen;⏸️ pause button|pause;⏹️ stop button|stopp;➡️ right arrow|pfeil rechts;⬅️ left arrow|pfeil links;⬆️ up arrow|pfeil hoch;⬇️ down arrow|pfeil runter;🔗 link|link;#️⃣ keycap number sign|raute;🔢 input numbers|zahlen;🔣 input symbols|symbole;ℹ️ information|info;🕐 one oclock|uhr`],
  ['flags', 'Flags', 'Flaggen', '🏁', `🏁 chequered flag|zielflagge;🚩 triangular flag|fahne;🏳️ white flag|weiße flagge;🏴 black flag|schwarze flagge;🏳️‍🌈 rainbow flag|regenbogenflagge;🇩🇪 germany|deutschland;🇦🇹 austria|österreich;🇨🇭 switzerland|schweiz;🇪🇺 european union|europa;🇬🇧 united kingdom|großbritannien;🇺🇸 united states|usa;🇫🇷 france|frankreich;🇮🇹 italy|italien;🇪🇸 spain|spanien;🇳🇱 netherlands|niederlande;🇵🇱 poland|polen;🇯🇵 japan|japan;🇨🇳 china|china;🇧🇷 brazil|brasilien;🇺🇦 ukraine|ukraine`],
];

const parse = text => text.split(';').map(entry => {
  const space = entry.indexOf(' '), head = entry.slice(0, space), [en, de = ''] = entry.slice(space + 1).split('|');
  const tone = head.endsWith('*');
  return { emoji: tone ? head.slice(0, -1) : head, name: t(de || en, en), keywords: `${en} ${de}`.toLocaleLowerCase(), tone };
});

/** The built-in categories: [{ id, label, icon, emojis: [{ emoji, name, keywords, tone }] }]. */
export const EMOJI_CATEGORIES = Object.freeze(DATA.map(([id, en, de, icon, text]) => ({ id, label: t(de, en), icon, emojis: parse(text) })));

/** Skin tones as in HeroUI EMOJI_SKIN_TONES: id, label, modifier and the swatch emoji. */
export const EMOJI_SKIN_TONES = Object.freeze([
  ['default', t('Standard', 'Default'), ''], ['light', t('Hell', 'Light'), '🏻'], ['medium-light', t('Mittelhell', 'Medium-light'), '🏼'],
  ['medium', t('Mittel', 'Medium'), '🏽'], ['medium-dark', t('Mitteldunkel', 'Medium-dark'), '🏾'], ['dark', t('Dunkel', 'Dark'), '🏿'],
].map(([id, label, modifier]) => ({ id, label, modifier, emoji: `✋${modifier}` })));

/** The emoji with the skin tone modifier after its first code point (the emoji-variation selector goes). */
export function withSkinTone(emoji, tone, tones = EMOJI_SKIN_TONES) {
  const modifier = tones.find(item => item.id === tone)?.modifier;
  if (!modifier) return emoji;
  const [first, ...rest] = [...emoji];
  return first + modifier + rest.join('').replace(/^️/, '');
}

/** Turns the app's [category, emoji, name] tuples into categories (keeps their own search names). */
export function categoriesFromTuples(tuples) {
  const groups = new Map();
  for (const [category, emoji, name = ''] of tuples) {
    if (!groups.has(category)) groups.set(category, { id: category, label: category, icon: emoji, emojis: [] });
    groups.get(category).emojis.push({ emoji, name: name || emoji, keywords: String(name).toLocaleLowerCase(), tone: false });
  }
  return [...groups.values()];
}

const normalise = categories => categories.map(category => ({
  id: String(category.id), label: category.label ?? category.id, icon: category.icon ?? '',
  emojis: (category.emojis || []).map(item => typeof item === 'string' ? { emoji: item, name: item, keywords: '', tone: false }
    : Array.isArray(item) ? { emoji: item[0], name: item[1] || item[0], keywords: String(item[1] || '').toLocaleLowerCase(), tone: false }
    : { emoji: item.emoji, name: item.name || item.emoji, keywords: item.keywords ?? String(item.name || '').toLocaleLowerCase(), tone: !!item.tone }),
}));

// ---------------------------------------------------------------- recent emoji (this browser)
const RECENT_KEY = 'orbit.emoji.recent', RECENT_MAX = 24;
const readRecent = key => { try { return JSON.parse(localStorage.getItem(key) || '[]').filter(item => typeof item === 'string').slice(0, RECENT_MAX); } catch { return []; } };
const pushRecent = (key, emoji) => { try { localStorage.setItem(key, JSON.stringify([emoji, ...readRecent(key).filter(item => item !== emoji)].slice(0, RECENT_MAX))); } catch {} };

// ---------------------------------------------------------------- the panel
const SIZES = new Set(['sm', 'md', 'lg']);
let uid = 0;

/**
 * Builds the picker content (search, grid, footer). Used by every entry point.
 * Options: size, value, categories | emojis (app tuples), filter(textValue, inputValue), skinTones (bool),
 * skinTone / defaultSkinTone, onSkinToneChange, tones (skin tone list, default EMOJI_SKIN_TONES),
 * footer (false hides the category bar; a Node or HTML string replaces it), recent (bool or storage key),
 * layoutOptions ({ minItemSize, minSpace }: numbers or { width, height }; default 36 × 36 cells, 2 × 2 space),
 * placeholder, onSelect(emoji, item). Returns { el, input, focus, setValue, setSkinTone, refresh, destroy }.
 */
function buildContent(options) {
  const size = SIZES.has(options.size) ? options.size : 'md';
  const id = `emoji-picker-${++uid}`;
  const recentKey = options.recent === false ? null : typeof options.recent === 'string' ? options.recent : RECENT_KEY;
  const categories = normalise(options.categories || (options.emojis ? categoriesFromTuples(options.emojis) : EMOJI_CATEGORIES));
  const filter = options.filter || ((textValue, inputValue) => textValue.toLocaleLowerCase().includes(inputValue.toLocaleLowerCase()));
  let value = options.value ?? options.defaultValue ?? '';
  let tone = options.skinTone ?? options.defaultSkinTone ?? 'default';
  const tones = options.tones?.length ? options.tones : EMOJI_SKIN_TONES;
  const customFooter = options.footer && options.footer !== true ? options.footer : null;
  let query = '', focused = -1, rendered = [], cleanups = [], skinPopover = null;

  const el = document.createElement('div');
  el.className = 'emoji-picker__content';
  el.dataset.slot = 'emoji-picker-content';
  const skinButton = options.skinTones === false ? '' : `<button type="button" class="emoji-picker__skin-tone-picker" data-slot="emoji-picker-skin-tone-picker" aria-expanded="false" aria-label="${esc(t('Hautton wählen', 'Select skin tone'))}"></button>`;
  el.innerHTML = `<div class="search-field search-field--secondary" data-slot="search-field" data-empty="true"><div class="search-field__group" data-slot="search-field-group" role="group">${svg('search', 16).replace('<svg', '<svg class="search-field__search-icon" data-slot="search-field-search-icon" aria-hidden="true"')}<input class="search-field__input" data-slot="search-field-input" type="text" role="combobox" autocomplete="off" spellcheck="false" aria-autocomplete="list" aria-expanded="true" aria-controls="${id}-grid" aria-label="${esc(t('Emoji suchen', 'Search emoji'))}" placeholder="${esc(options.placeholder || t('Emoji suchen …', 'Search emoji...'))}">${closeButton({ label: t('Suche leeren', 'Clear search'), className: 'search-field__clear-button', attrs: 'data-slot="search-field-clear-button" tabindex="-1" hidden', small: true })}${skinButton}</div></div><div class="emoji-picker__grid" data-slot="emoji-picker-grid" id="${id}-grid" role="listbox" aria-label="${esc(t('Emojis', 'Emoji grid'))}" aria-orientation="vertical"></div>${options.footer === false ? '' : customFooter ? '<div class="emoji-picker__footer" data-slot="emoji-picker-footer"></div>' : `<div class="emoji-picker__footer" data-slot="emoji-picker-footer" role="toolbar" aria-label="${esc(t('Kategorien', 'Categories'))}"></div>`}`;
  const field = el.querySelector('.search-field'), input = el.querySelector('input'), clear = el.querySelector('.search-field__clear-button');
  const grid = el.querySelector('.emoji-picker__grid'), skin = el.querySelector('.emoji-picker__skin-tone-picker');
  if (customFooter) { const box = el.querySelector('.emoji-picker__footer'); if (customFooter instanceof Node) box.append(customFooter); else box.innerHTML = customFooter; }
  const footer = customFooter ? null : el.querySelector('.emoji-picker__footer'); // the category bar

  // HeroUI GridLayout: as many cells as fit with the minimum space, the rest spread evenly
  // (floored) between and around them, the row centred; rows keep the minimum space.
  const size2 = value_ => (typeof value_ === 'number' ? { width: value_, height: value_ } : value_ || null);
  const cell = size2(options.layoutOptions?.minItemSize), space = size2(options.layoutOptions?.minSpace) || { width: 2, height: 2 };
  if (cell) { grid.style.setProperty('--emoji-picker-item-width', `${cell.width}px`); grid.style.setProperty('--emoji-picker-item-height', `${cell.height}px`); }
  grid.style.setProperty('--emoji-picker-space-y', `${space.height}px`);
  const spread = () => {
    const width = grid.clientWidth, itemWidth = cell?.width || 36;
    if (!width) return;
    const count = Math.max(1, Math.floor((width - space.width) / (itemWidth + space.width)));
    grid.style.setProperty('--emoji-picker-columns', String(count));
    grid.style.setProperty('--emoji-picker-space-x', `${Math.max(space.width, Math.floor((width - count * itemWidth) / (count + 1)))}px`);
  };
  if (typeof ResizeObserver === 'function') { const observer = new ResizeObserver(spread); observer.observe(grid); cleanups.push(() => observer.disconnect()); }

  const sections = () => {
    const recent = recentKey ? readRecent(recentKey) : [];
    const all = categories.flatMap(category => category.emojis);
    const known = new Map(all.map(item => [item.emoji, item]));
    const list = recent.length ? [{ id: 'recent', label: t('Zuletzt benutzt', 'Recently used'), icon: 'clock', emojis: recent.map(emoji => known.get(emoji) || { emoji, name: emoji, keywords: '', tone: false }) }] : [];
    return [...list, ...categories];
  };

  function paint() {
    const list = sections();
    const items = query
      ? list.filter(category => category.id !== 'recent').flatMap(category => category.emojis.map(item => ({ ...item, category: category.id })))
        .filter(item => filter(`${item.name} ${item.keywords} ${item.emoji}`, query))
      : list.flatMap(category => category.emojis.map(item => ({ ...item, category: category.id })));
    const seen = new Set();
    rendered = items.filter(item => { const key = `${item.category}:${item.emoji}`; if (seen.has(key)) return false; seen.add(key); return true; })
      .map(item => ({ ...item, shown: item.tone ? withSkinTone(item.emoji, tone, tones) : item.emoji }));
    focused = -1;
    input.removeAttribute('aria-activedescendant');
    grid.innerHTML = rendered.length
      ? rendered.map((item, index) => `<div class="emoji-picker__item emoji-picker__item--${size}" data-slot="emoji-picker-item" role="option" id="${id}-o${index}" data-index="${index}" data-key="${esc(item.shown)}" data-category="${esc(item.category)}" aria-selected="${item.shown === value}"${item.shown === value ? ' data-selected="true"' : ''} aria-label="${esc(item.name)}" title="${esc(item.name)}">${esc(item.shown)}</div>`).join('')
      : `<div class="emoji-picker__empty" data-slot="emoji-picker-empty">${esc(options.emptyText || t('Keine Emojis gefunden', 'No emoji found'))}</div>`;
    if (footer) {
      footer.innerHTML = list.map(category => `<button type="button" data-category="${esc(category.id)}" aria-label="${esc(category.label)}" title="${esc(category.label)}" tabindex="-1">${category.icon === 'clock' ? svg('clock', 16) : esc(category.icon)}</button>`).join('');
      syncFooter();
    }
    if (skin) skin.textContent = tones.find(item => item.id === tone)?.emoji || '✋';
  }

  const itemAt = index => grid.children[index]?.classList.contains('emoji-picker__item') ? grid.children[index] : null;
  const columns = () => {
    const first = itemAt(0); if (!first) return 1;
    let count = 0; for (const child of grid.children) { if (child.offsetTop !== first.offsetTop) break; count++; }
    return Math.max(1, count);
  };
  function reveal(item) {
    const bottomInset = footer ? footer.offsetHeight : 0, pad = 4;
    const top = item.offsetTop, bottom = top + item.offsetHeight;
    if (top - pad < grid.scrollTop) grid.scrollTop = top - pad;
    else if (bottom + pad > grid.scrollTop + grid.clientHeight - bottomInset) grid.scrollTop = bottom + pad - grid.clientHeight + bottomInset;
  }
  function focusItem(index, keyboard = true) {
    itemAt(focused)?.removeAttribute('data-focused');
    itemAt(focused)?.removeAttribute('data-focus-visible');
    focused = index;
    const item = itemAt(index);
    if (!item) { input.removeAttribute('aria-activedescendant'); return; }
    item.dataset.focused = 'true';
    if (keyboard) item.dataset.focusVisible = 'true';
    input.setAttribute('aria-activedescendant', item.id);
    if (keyboard) reveal(item);
  }
  function choose(index) {
    const item = rendered[index]; if (!item) return;
    value = item.shown;
    if (recentKey) pushRecent(recentKey, item.shown);
    for (const node of grid.querySelectorAll('[data-selected]')) { node.removeAttribute('data-selected'); node.setAttribute('aria-selected', 'false'); }
    const node = itemAt(index); if (node) { node.dataset.selected = 'true'; node.setAttribute('aria-selected', 'true'); }
    options.onSelect?.(item.shown, item);
  }
  function syncFooter() {
    if (!footer) return;
    let current = '';
    if (!query) {
      const firsts = [...footer.children].map(button => [button.dataset.category, grid.querySelector(`[data-category="${CSS.escape(button.dataset.category)}"]`)]);
      for (const [category, item] of firsts) if (item && item.offsetTop <= grid.scrollTop + 8) current = category;
      current ||= firsts[0]?.[0] || '';
    }
    for (const button of footer.children) {
      if (button.dataset.category === current) { button.dataset.selected = 'true'; button.setAttribute('aria-pressed', 'true'); }
      else { button.removeAttribute('data-selected'); button.setAttribute('aria-pressed', 'false'); }
    }
  }

  const setQuery = text => {
    query = text.trim();
    field.dataset.empty = String(!text);
    clear.hidden = !text;
    paint();
    grid.scrollTop = 0;
    if (query && rendered.length) focusItem(0, false);
  };
  const on = (target, type, fn, opts) => { target.addEventListener(type, fn, opts); cleanups.push(() => target.removeEventListener(type, fn, opts)); };

  on(input, 'input', () => setQuery(input.value));
  on(clear, 'click', () => { input.value = ''; setQuery(''); input.focus(); });
  on(input, 'keydown', event => {
    // The grid owns these keys: a host menu (core/ui.js listens on document) must not move focus with them.
    if (['ArrowDown', 'ArrowUp', 'ArrowLeft', 'ArrowRight', 'Home', 'End', 'PageUp', 'PageDown', 'Enter'].includes(event.key)) event.stopPropagation();
    if (composing(event)) return;
    const count = rendered.length; if (!count) return;
    const cols = columns(), active = focused >= 0;
    let next = null;
    if (event.key === 'ArrowDown') next = active ? Math.min(count - 1, focused + cols) : 0;
    else if (event.key === 'ArrowUp') next = active ? (focused - cols >= 0 ? focused - cols : -1) : null;
    else if (event.key === 'ArrowRight' && active) next = Math.min(count - 1, focused + 1);
    else if (event.key === 'ArrowLeft' && active) next = Math.max(0, focused - 1);
    else if ((event.key === 'Home' || event.key === 'End') && active) next = event.key === 'Home' ? 0 : count - 1;
    else if (event.key === 'PageDown' && active) next = Math.min(count - 1, focused + cols * Math.max(1, Math.floor(grid.clientHeight / 38) - 1));
    else if (event.key === 'PageUp' && active) next = Math.max(0, focused - cols * Math.max(1, Math.floor(grid.clientHeight / 38) - 1));
    else if (event.key === 'Enter' && active) { event.preventDefault(); choose(focused); return; }
    if (next === null) return;
    event.preventDefault();
    if (next < 0) { focusItem(-1); return; }
    focusItem(next);
  });
  // Pointer: hover / press attributes by delegation (no listener per emoji).
  let hovered = null, pressed = null;
  const setHover = item => { if (hovered === item) return; hovered?.removeAttribute('data-hovered'); hovered = item; item?.setAttribute('data-hovered', 'true'); };
  on(grid, 'pointermove', event => { if (event.pointerType === 'mouse') setHover(event.target.closest('.emoji-picker__item')); });
  on(grid, 'pointerleave', () => { setHover(null); pressed?.removeAttribute('data-pressed'); pressed = null; });
  on(grid, 'pointerdown', event => { const item = event.target.closest('.emoji-picker__item'); if (item) { event.preventDefault(); pressed = item; item.dataset.pressed = 'true'; } });
  const release = () => { pressed?.removeAttribute('data-pressed'); pressed = null; };
  on(grid, 'pointerup', release);
  on(grid, 'pointercancel', release);
  on(grid, 'click', event => { const item = event.target.closest('.emoji-picker__item'); if (item) { focusItem(Number(item.dataset.index), false); choose(Number(item.dataset.index)); } });
  on(grid, 'scroll', () => syncFooter(), { passive: true });
  if (footer) {
    on(footer, 'pointerdown', event => { if (event.target.closest('button')) event.preventDefault(); }); // keep focus in the search
    on(footer, 'click', event => {
      const button = event.target.closest('button[data-category]'); if (!button) return;
      if (query) { input.value = ''; setQuery(''); }
      const item = grid.querySelector(`[data-category="${CSS.escape(button.dataset.category)}"]`);
      if (item) { grid.scrollTop = item.offsetTop - 4; focusItem(Number(item.dataset.index), false); }
      syncFooter();
      input.focus({ preventScroll: true });
    });
  }
  if (skin) {
    cleanups.push(pressStates(skin));
    on(skin, 'click', () => {
      if (skinPopover) { skinPopover.close(); return; }
      const row = document.createElement('div');
      row.className = 'emoji-picker__skin-tone-options';
      row.dataset.slot = 'emoji-picker-skin-tone-options';
      row.setAttribute('role', 'listbox');
      row.setAttribute('aria-orientation', 'horizontal');
      row.setAttribute('aria-label', t('Hautton', 'Skin tone'));
      row.innerHTML = tones.map(item => `<button type="button" class="emoji-picker__skin-tone-option" data-slot="emoji-picker-skin-tone-option" role="option" data-id="${item.id}" aria-label="${esc(item.label)}" title="${esc(item.label)}" aria-selected="${item.id === tone}"${item.id === tone ? ' data-selected="true"' : ''}>${item.emoji}</button>`).join('');
      const stops = [...row.children].map(button => pressStates(button));
      const nav = listNavigation(row, {
        itemSelector: '.emoji-picker__skin-tone-option', orientation: 'horizontal', typeahead: false,
        onAction: button => { setSkinTone(button.dataset.id, true); skinPopover?.close(); },
      });
      skinPopover = openPopover(row, skin, {
        keepOthers: true, placement: 'bottom', align: 'end', offset: 4, role: 'dialog', className: 'emoji-picker__skin-tone-popover', label: t('Hautton wählen', 'Select skin tone'),
        onClose: () => { nav.destroy(); for (const stop of stops) stop(); skinPopover = null; setTimeout(() => { if (input.isConnected && !input.closest('[data-exiting="true"]')) input.focus({ preventScroll: true }); }); },
      });
      requestAnimationFrame(() => nav.focusFirst(isKeyboardModality()));
    });
    cleanups.push(() => skinPopover?.close(false));
  }
  function setSkinTone(next, notify = false) {
    if (!tones.some(item => item.id === next) || next === tone) return;
    tone = next;
    const top = grid.scrollTop; paint(); grid.scrollTop = top; syncFooter();
    if (notify) options.onSkinToneChange?.(tone);
  }

  paint();
  return {
    el, input, grid,
    focus: () => input.focus({ preventScroll: true }),
    getValue: () => value,
    setValue(next) { value = next ?? ''; const top = grid.scrollTop; paint(); grid.scrollTop = top; },
    setSkinTone: next => setSkinTone(next),
    refresh: () => paint(),
    reveal: () => { const item = grid.querySelector('[data-selected="true"]'); if (item) reveal(item); syncFooter(); },
    destroy() { for (const fn of cleanups) fn(); cleanups = []; },
  };
}

/**
 * Inline picker inside `container` (no trigger, no popover): the drop-in for chat.js renderEmojiGrid(container, choose).
 * mountEmojiPicker(container, { onSelect: emoji => react(message, emoji) }) → { el, focus, getValue, setValue, setSkinTone, destroy }.
 */
export function mountEmojiPicker(container, options = {}) {
  const size = SIZES.has(options.size) ? options.size : 'md';
  const panel = document.createElement('div');
  panel.className = `emoji-picker__popover emoji-picker__popover--${size} emoji-picker__popover--inline`;
  panel.dataset.slot = 'emoji-picker-popover';
  const content = buildContent({ ...options, onSelect: (emoji, item) => (options.onSelect || options.onChange)?.(emoji, item) });
  panel.append(content.el);
  container.append(panel);
  if (options.autoFocus !== false) requestAnimationFrame(() => content.focus());
  return { el: panel, focus: content.focus, getValue: content.getValue, setValue: content.setValue, setSkinTone: content.setSkinTone, destroy() { content.destroy(); panel.remove(); } };
}

/**
 * Opens the picker as a popover at `anchor` (any button, e.g. the "+" of a reaction row).
 * openEmojiPicker(button, { onSelect: emoji => …, placement: 'top' }) → { el, close }.
 * Picks close the popover unless closeOnSelect is false.
 */
export function openEmojiPicker(anchor, options = {}) {
  const size = SIZES.has(options.size) ? options.size : 'md';
  let entry = null;
  const content = buildContent({
    ...options,
    onSelect(emoji, item) { (options.onSelect || options.onChange)?.(emoji, item); if (options.closeOnSelect !== false) entry?.close(); },
  });
  entry = openPopover(content.el, anchor, {
    placement: options.placement || 'bottom', align: options.align || 'center', offset: options.offset ?? 4, role: 'dialog',
    className: `emoji-picker__popover emoji-picker__popover--${size}`, label: options.label || t('Emoji auswählen', 'Pick an emoji'),
    keepOthers: !!options.keepOthers,
    onClose() { content.destroy(); options.onClose?.(); },
  });
  entry.el.dataset.slot = 'emoji-picker-popover';
  content.reveal();
  requestAnimationFrame(() => content.focus());
  return { el: entry.el, close: restoreFocus => entry.close(restoreFocus), update: entry.update };
}

/** Markup of the trigger (for template strings); wire it with openEmojiPicker on click. */
export function emojiPickerTriggerHtml({ value = '😀', label = t('Emoji', 'Emoji'), disabled = false, attrs = '' } = {}) {
  return `<button type="button" class="emoji-picker__trigger" data-slot="emoji-picker-trigger" aria-haspopup="listbox" aria-expanded="false" aria-label="${esc(label)}"${disabled ? ' disabled aria-disabled="true"' : ''} ${attrs}><span class="emoji-picker__value" data-slot="emoji-picker-value">${esc(value)}</span></button>`;
}

/**
 * Trigger + popover, as HeroUI <EmojiPicker>. Options: everything of the panel plus value / defaultValue,
 * onChange(emoji), label, placement, offset, isDisabled. Returns { el, open, close, getValue, setValue, setDisabled, destroy }.
 */
export function createEmojiPicker(options = {}) {
  const controlled = options.value !== undefined;
  let value = options.value ?? options.defaultValue ?? '😀', popover = null, disabled = !!(options.isDisabled ?? options.disabled);
  const template = document.createElement('template');
  template.innerHTML = emojiPickerTriggerHtml({ value, label: options.label, disabled });
  const el = template.content.firstElementChild;
  const show = () => { el.querySelector('.emoji-picker__value').textContent = value; };
  const stopStates = pressStates(el);
  const open = () => {
    if (popover || disabled) return;
    popover = openEmojiPicker(el, {
      ...options, value,
      onSelect(emoji) { if (!controlled) { value = emoji; show(); } options.onChange?.(emoji); },
      onClose() { popover = null; options.onOpenChange?.(false); },
    });
    options.onOpenChange?.(true);
  };
  const onClick = () => (popover ? popover.close() : open());
  const onKey = event => { if (event.key === 'ArrowDown' || event.key === 'ArrowUp') { event.preventDefault(); open(); } };
  el.addEventListener('click', onClick);
  el.addEventListener('keydown', onKey);
  return {
    el, open,
    close: () => popover?.close(),
    getValue: () => value,
    setValue(next) { value = next; show(); },
    setDisabled(next) { disabled = !!next; el.disabled = disabled; if (disabled) el.setAttribute('aria-disabled', 'true'); else el.removeAttribute('aria-disabled'); },
    destroy() { popover?.close(false); el.removeEventListener('click', onClick); el.removeEventListener('keydown', onKey); stopStates(); },
  };
}
