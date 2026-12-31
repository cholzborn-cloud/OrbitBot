// Shared UI helpers. The full guide (variables, classes, building blocks) is at the top of
// orbitbot.css; this file builds the same Figma building blocks from JavaScript:
//   button({ text, art: 'primaer'|'still'|'gefahr', groesse: 'gross'|'klein', icon })  -> <button class="btn …">
//   pillTabs({ items: [{ value, label }], value, onChange })                         -> .tabs (Alle / Verbunden)
//   filterChips({ items, value, onChange })                                          -> .filter chips
//   searchField({ placeholder, value, onInput })                                     -> .search-field
//   field({ label, value, placeholder, hint, size: 'large'|'small', multiline })     -> label.fld > input.field
//   dropdown({ id, options, value, label, onChange }) / dropdownHtml(...)  the ONE dropdown (replaces every <select>) -> <orbit-dropdown>
//   selectField(...), switchControl({ checked, label, onChange })                    -> label + dropdown / .toggle
//   statusDot('ok'|'fertig'|'braucht'|'gefahr'|'aus'), statusText(kind, text), avatar(name, gross) -> markup
//   modal({ title, text, body, foot, className, form, … })  the ONE dialog (layer + card)  -> { layer, card, close(value), closed }
//   confirmDialog({ title, text, confirm, cancel, danger, run })                     -> Promise<boolean> (a modal with two buttons; `run` is the work after "yes")
//   germanError(error, fallback, name)  any error -> one short German sentence (toasts, field errors)
//   placePop(pop, target, up | { up, side, parent }) / closePops()  menus (.pop); layoutGlide(change)  sidebar/panel glide.
import { svg } from './icons.js';
import { knownServerLine, lang, serverText, t } from './i18n.js';
import { anchorPoint, closeAllPopovers, isKeyboardModality } from './popover.js';
import { createCellSelect, cellSelectHtml } from './cell-select.js';
import { createSwitch } from './cell-switch.js';
import { createSegment } from './segment.js';

export const $ = selector => document.querySelector(selector);
export const $$ = selector => [...document.querySelectorAll(selector)];
export const esc = value => String(value ?? '').replace(/[&<>"']/g, character => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
})[character]);
/** Escaped text in which each mail address is one `.address` box (a page's stylesheet makes it an inline block): the line
 *  breaks before the address when it fits on a line of its own, else right after its "@" ("anna.berg@" / "example.com"),
 *  never at a random letter. `overflow-wrap: anywhere` stays the last resort for a part that still does not fit. */
export const escAddress = value => esc(value).replace(/([^\s@]+)@([^\s@]+)/g, '<span class="address">$1@<wbr>$2</span>');
/** Escaped text for a table cell: a file name, path or address breaks after "_", "/", "\\" or "@", never with a hyphen that is not part of it. */
export const escName = value => String(value ?? '').split(/(\s+)/).map(word => /\S[_/\\@]\S|\w\.[a-z]\w/i.test(word)
  ? `<span class="as-is">${word.split(/(?<=[_/\\@])/).map(esc).join('<wbr>')}</span>` : esc(word)).join('');

// ---------------------------------------------------------------- German errors

const GERMAN = /[äöüß]|\b(der|die|das|nicht|ist|und|kein|keine|bitte|wurde|konnte|ein|eine|zu|mit|für|wird)\b/i;
const TECHNICAL = /[{}[\]<>_`]|\/[\w.-]+\/|\b\d{3}\b|https?:|json|os error|\b(error|failed|invalid|exception|null|undefined)\b/i;

/** German sentence per machine-readable error `code` (the server sends `{ error, code }`; core/app.js puts `code` on the Error).
 *  A function gets (name, English text) for sentences that name the plugin or refine by the text. */
const ERROR_CODES = {
  setup_retry_unavailable: t('Dieser Server kann die Einrichtung nicht selbst neu starten. Wähle in der Mac-App „OrbitBot → Server wechseln …“ und richte ihn noch einmal ein.', 'This server cannot start the setup again by itself. In the Mac app, choose “OrbitBot → Change server …” and set it up once more.'),
  // Folders (ADR 27)
  folder_name_invalid: t('Der Ordnername ist nicht gültig.', 'The folder name is not valid.'),
  folder_path_invalid: t('Eine Datei im Ordner hat einen Pfad, der nicht erlaubt ist.', 'A file in the folder has a path that is not allowed.'),
  folder_empty: t('Im Ordner ist keine Datei, die gesendet werden kann.', 'The folder has no file that can be sent.'),
  folder_too_many_files: t('Der Ordner hat mehr als 1000 Dateien. Wähle einen kleineren Ordner.', 'The folder has more than 1000 files. Choose a smaller folder.'),
  folder_too_large: t('Der Ordner ist größer als 500 MB. Wähle einen kleineren Ordner.', 'The folder is larger than 500 MB. Choose a smaller folder.'),
  folder_path_exists: t('Im Ordner kommt eine Datei doppelt vor. Versuch es noch einmal.', 'A file appears twice in the folder. Try again.'),
  folder_still_writing: t('Der Ordner wird noch hochgeladen. Warte kurz.', 'The folder is still uploading. Wait a moment.'),
  card_used: t('Diese Freigabe wurde schon verwendet. Versuch es noch einmal.', 'This approval was already used. Try again.'),
  batch_item: t('Ein Punkt der Sammelkarte passt nicht.', 'One item of the card does not fit.'),
  batch_items_required: t('Die Karte hat nicht gesagt, was erlaubt werden soll. Lade die Seite neu.', 'The card did not say what to allow. Reload the page.'),
  batch_item_unknown: t('Diesen Punkt gibt es auf der Karte nicht. Lade die Seite neu.', 'That item is not on the card. Reload the page.'),
  command_asks: t('Der abgelehnte Befehl fragt dich selbst, sobald der Orbi den Grund nennt.', 'The refused command asks you itself once the Orbi gives the reason.'),
  batch_relayed: t('Im Auftrag eines anderen Orbis gibt es keine Sammelkarte.', 'There is no batch card for another Orbi’s order.'),
  batch_why: t('Beim Löschen fehlt, was gelöscht wird und warum.', 'A deletion is missing what is deleted and why.'),
  categories_changed: t('Die Kategorien wurden gerade woanders geändert. Versuch es noch einmal.', 'The categories were just changed somewhere else. Try again.'),
  folder_busy: t('Es werden gerade zu viele Ordner hochgeladen. Warte kurz und versuch es noch einmal.', 'Too many folders are uploading right now. Wait a moment and try again.'),
  upload_unknown: t('Das Hochladen des Ordners wurde beendet. Wähle den Ordner noch einmal.', 'The folder upload has ended. Choose the folder again.'),
  attachment_is_folder: t('Ein Ordner lässt sich nicht herunterladen.', 'A folder cannot be downloaded.'),
  preview_not_html: t('Nur eine HTML-Datei lässt sich als Seite öffnen.', 'Only an HTML file opens as a page.'),
  preview_frame_only: t('Diese Vorschau öffnet sich nur in OrbitBot.', 'This preview only opens inside OrbitBot.'),
  draft_attachment_folder: t('Ein Ordner kann nicht mit einer Nachricht nach außen gehen. Sende einzelne Dateien.', 'A folder cannot go out with a message. Send single files.'),
  relayed_private: t('Ein anderer Orbi hat darum gebeten. Das geht erst, wenn du es im Chat erlaubst.', 'Another Orbi asked for this. It only works once you allow it in the chat.'),
  outside_run: t('Das hat eine Mail oder ein Dienst von außen angestoßen. Andere Chats bleiben dabei zu.', 'A mail or an outside service started this. Other chats stay closed for it.'),
  nudge_only_reads: t('Beim Nachhaken schaut dein Orbi nur nach und fragt. Schreib ihm, wenn er etwas tun soll.', 'When your Orbi checks in, it only looks and asks. Write to it if it should do something.'),
  // Input and state
  bad_request: t('Da stimmt noch etwas nicht. Schau kurz drüber und versuch es noch einmal.', 'Something is not quite right yet. Take a quick look and try again.'),
  unprocessable: t('Da stimmt noch etwas nicht. Schau kurz drüber und versuch es noch einmal.', 'Something is not quite right yet. Take a quick look and try again.'),
  version_required: t('Das wurde gerade woanders geändert. Versuch es noch einmal.', 'This was just changed somewhere else. Try again.'),
  stale_version: t('Das wurde gerade woanders geändert. Versuch es noch einmal.', 'This was just changed somewhere else. Try again.'),
  conflict: t('Das wurde gerade woanders geändert. Versuch es noch einmal.', 'This was just changed somewhere else. Try again.'),
  too_large: t('Die Datei ist zu groß.', 'The file is too large.'),
  unsupported_media_type: t('Dieser Dateityp wird nicht unterstützt.', 'This file type is not supported.'),
  name_required: t('Bitte gib einen Namen ein.', 'Please enter a name.'),
  name_taken: t('Dieser Name ist schon vergeben.', 'This name is already taken.'),
  vault_url_invalid: t('Die Website-Adresse stimmt nicht.', 'The website address is not valid.'),
  vault_totp_invalid: t('Der Authenticator-Schlüssel stimmt nicht.', 'The authenticator key is not valid.'),
  retry_not_possible: t('Ein neuer Versuch geht gerade nicht.', 'A retry is not possible right now.'),
  text_required: t('Bitte schreib einen Text.', 'Please write some text.'),
  text_too_long: t('Der Text ist zu lang für eine Nachricht. Schick ihn als Datei.', 'The text is too long for one message. Send it as a file.'),
  figure_invalid: t('Diese Form gibt es nicht.', 'This shape does not exist.'),
  emoji_invalid: t('Bitte wähle genau ein Emoji.', 'Please choose exactly one emoji.'),
  approval_mode_invalid: t('Diesen Freigabe-Modus gibt es nicht.', 'This approval mode does not exist.'),
  effort_invalid: t('Diese Denkstufe gibt es nicht.', 'This thinking level does not exist.'),
  ids_invalid: t('Diese Nachricht oder Notiz gibt es nicht.', 'This message or note does not exist.'),
  query_invalid: t('Der Suchbegriff ist nicht gültig.', 'The search term is not valid.'),
  at_in_past: t('Der Zeitpunkt muss in der Zukunft liegen.', 'The time must be in the future.'),
  schedule_invalid: t('Der Zeitplan ist nicht gültig.', 'The schedule is not valid.'),
  mail_account_missing: t('Das Postfach ist nicht verbunden. Verbinde es zuerst.', 'The mailbox is not connected. Connect it first.'),
  mail_trigger_invalid: t('Diese Mail-Routine passt so nicht. Prüf Postfach und Filter.', 'This mail routine does not fit. Check the mailbox and the filters.'),
  mail_trigger_unknown: t('Diese Routine startet nicht bei neuer Mail.', 'This routine does not start on a new mail.'),
  mail_event_unknown: t('Diese Mail kenne ich nicht mehr. Antworte direkt im Postfach.', 'I no longer know this mail. Answer in the mailbox.'),
  mail_reply_unavailable: t('Auf diese Mail kann ich nicht im selben Verlauf antworten.', 'I cannot answer this mail in its thread.'),
  routine_incomplete: t('Eine Routine braucht einen Namen, eine Aufgabe und einen Zeitplan.', 'A routine needs a name, a task and a schedule.'),
  routine_check_invalid: t('Dieses Prüf-Skript geht so nicht. Es darf nur nachsehen und passt nicht zu einer Routine, die sich immer meldet.', 'This check script does not work like that. It may only look, and it does not fit a routine that always reports.'),
  routine_model_invalid: t('Dieses Modell passt nicht zu der Routine. Wähle ein anderes.', 'This model does not fit the routine. Choose another one.'),
  routine_next_invalid: t('So kann die Routine nicht weitergeben. Jeder Orbi in der Liste braucht einen Auftrag, und keiner kommt zweimal hintereinander.', 'The routine cannot hand on like that. Every Orbi in the list needs a job, and none comes twice in a row.'),
  ask_self: t('Ein Orbi kann sich nicht selbst fragen.', 'An Orbi cannot ask itself.'),
  answer_the_user: t('Schweigen ist hier keine Antwort.', 'Silence is no answer here.'),
  job_check: t('Erst prüfen, wer zuständig ist.', 'First check who is in charge.'),
  asker_left: t('Der Orbi, der gefragt hat, ist nicht mehr in der Gruppe.', 'The Orbi that asked is no longer in the group.'),
  question_needs_a_card: t('Eine Frage geht nur als Karte.', 'A question has to be a card.'),
  no_running_turn: t('Dafür läuft gerade nichts.', 'Nothing is running for that right now.'),
  answer_looks_unfinished: t('Die Antwort wirkt unfertig.', 'The answer looks unfinished.'),
  answer_waits_for_handoff: t('Ein gefragter Orbi arbeitet noch.', 'An asked Orbi is still working.'),
  wrong_harness: t('Das Programm dieses Orbis passt nicht dazu.', 'This Orbi’s program does not fit.'),
  mac_busy: t('Den Mac bedient gerade ein anderer Orbi. Versuch es in einer Minute noch einmal.', 'Another Orbi is using the Mac right now. Try again in a minute.'),
  bad_app: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  bad_step: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  bad_steps: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  bad_window: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  operate_handed_over: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  operate_invalid: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  operate_secret: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  steps_invalid: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  use_mac_steps: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  use_mac_run: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  name_mac_window: t('Das ging am Mac so nicht.', 'That did not work on the Mac.'),
  mac_changed: t('Das Fenster auf dem Mac hat sich inzwischen geändert.', 'The window on the Mac has changed in the meantime.'),
  operate_busy: t('Dieser Orbi bedient gerade schon ein Fenster auf dem Mac.', 'This Orbi is already using a window on the Mac.'),
  window: t('Das Fenster auf dem Mac ist gerade nicht erreichbar.', 'The window on the Mac cannot be reached right now.'),
  private: t('Diese App ist privat, hier geht nur ein einzelner Schritt mit deiner Freigabe.', 'This app is private: only a single step with your approval works here.'),
  // Busy, answered, gone
  routine_running: t('Diese Routine läuft gerade schon.', 'This routine is already running.'),
  orbi_working: t('Das geht gerade nicht, weil der Orbi noch arbeitet. Halte ihn an oder warte kurz.', 'This is not possible right now because the Orbi is still working. Stop it or wait a moment.'),
  mac_full: t('Auf dem Mac ist kaum noch Platz. Die Datei wurde nicht kopiert.', 'The Mac is nearly full. The file was not copied.'),
  changed: t('Die Datei hat sich gerade geändert. Versuch es noch einmal.', 'The file has just changed. Try again.'),
  orbi_gone: t('Diesen Orbi gibt es nicht mehr.', 'This Orbi no longer exists.'),
  orbi_there: t('Die Datei gehört einem Orbi und wird nicht gelöscht.', 'The file belongs to an Orbi and is not deleted.'),
  // Only an Orbi gets these two, never the app
  card_without_photo: t('Bei der Karte fehlt ein Bild.', 'The card has no picture.'),
  pay_card_is_the_answer: t('Die Bezahlkarte ist schon die Antwort.', 'The pay card is already the answer.'),
  // Brain
  summary_no_model: t('Für die Zusammenfassung brauchst du Claude (Sonnet) oder Codex (Sol). Melde dich unter „Programme“ an.', 'The summary needs Claude (Sonnet) or Codex (Sol). Sign in under “Programs”.'),
  summary_failed: t('Die Zusammenfassung hat nicht geklappt. Versuch es gleich noch einmal.', 'The summary did not work. Try again in a moment.'),
  summary_timeout: t('Die Zusammenfassung hat zu lange gedauert. Versuch es noch einmal.', 'The summary took too long. Try again.'),
  memory_busy: t('Der Orbi arbeitet gerade. Versuch es gleich noch einmal.', 'The Orbi is working right now. Try again in a moment.'),
  memory_entry_gone: t('Diesen Eintrag gibt es nicht mehr.', 'This entry is gone.'),
  summary_busy: t('Die Zusammenfassung wird gerade schon erstellt.', 'The summary is already being created.'),
  summary_interrupted: t('Die Zusammenfassung wurde unterbrochen. Starte sie neu.', 'The summary was interrupted. Start it again.'),
  brain_offline: t('Brain gerade nicht erreichbar. Öffne OrbitBot auf dem Mac.', 'Brain is not reachable right now. Open OrbitBot on the Mac.'),
  brain_pick_open: t('Auf deinem Mac ist das Ordner-Fenster schon offen. Wähle dort den Ordner oder schließ das Fenster.', 'The folder window is already open on your Mac. Choose the folder there or close the window.'),
  brain_folder_missing: t('Den Brain-Ordner gibt es auf dem Mac nicht mehr. Wähle ihn neu.', 'The brain folder no longer exists on the Mac. Choose it again.'),
  brain_folder_unreadable: t('Der Brain-Ordner ist nicht lesbar. Gib OrbitBot auf dem Mac in den Systemeinstellungen Festplattenvollzugriff.', 'The brain folder cannot be read. Give OrbitBot Full Disk Access in the Mac system settings.'),
  brain_too_large: t('Diese Notiz ist zu groß zum Lesen am Stück. Lies einen Abschnitt mit einer Überschrift.', 'This note is too large to read at once. Read one section by heading.'),
  brain_not_found: t('Diese Notiz gibt es im Brain nicht.', 'This note does not exist in the brain.'),
  brain_heading_not_found: t('Diese Überschrift gibt es in der Notiz nicht.', 'This heading does not exist in the note.'),
  brain_hidden_values: t('In dieser Notiz steht ein Wert aus dem Tresor, den der Orbi nicht sieht. Ändere die Stelle selbst.', 'This note holds a value from the vault that the Orbi cannot see. Change that part yourself.'),
  brain_exists: t('Diese Notiz gibt es schon.', 'This note already exists.'),
  own_app: t('Ein Orbi darf OrbitBot selbst nicht bedienen. Freigaben, Chats und Einstellungen gehören dir.', 'An Orbi may not operate OrbitBot itself. Approvals, chats and settings are yours.'),
  brain_use_botctl: t('Notizen im Brain-Ordner ändert ein Orbi nur über das Brain, mit Sicherung.', 'An Orbi changes notes in the brain folder only through the brain, with a backup.'),
  brain_memory_mode: t('Kein Brain-Ordner verbunden. Wissen kommt wie bisher ins Gedächtnis.', 'No brain folder connected. Knowledge goes into memory as before.'),
  brain_bad_path: t('Dieser Pfad liegt nicht im Brain-Ordner.', 'This path is not inside the brain folder.'),
  group_empty: t('Füge zuerst einen Orbi zur Gruppe hinzu.', 'Add an Orbi to the group first.'),
  group_paused: t('Übersprungen: Die Orbis dieser Gruppe sind pausiert. Setz sie fort und versuch es dann noch einmal.', 'Skipped: the Orbis of this group are paused. Resume them, then try again.'),
  group_working: t('Das geht gerade nicht, weil die Gruppe noch arbeitet. Halte sie an oder warte kurz.', 'This is not possible right now because the group is still working. Stop it or wait a moment.'),
  deletion_in_progress: t('Das wird gerade gelöscht.', 'This is being deleted right now.'),
  already_answered: t('Das wurde schon entschieden.', 'This has already been decided.'),
  client_id_reused: t('Die Nachricht hat sich seit dem ersten Versuch geändert. Sende sie erneut.', 'The message changed since the first try. Send it again.'),
  already_decided: t('Das wurde schon entschieden.', 'This has already been decided.'),
  answers_only: t('Eine Antwort kann keine Dateien oder Bezüge enthalten.', 'An answer cannot contain files or references.'),
  handoff_no_attachments: t('Die Antwort auf eine Übergabe kann keine Dateien enthalten.', 'The answer to a handoff cannot contain files.'),
  app_route_unknown: t('Diese Stelle der App gibt es nicht.', 'This part of the app does not exist.'),
  app_forbidden: t('Das darf ein Orbi in der App nicht.', 'An Orbi may not do this in the app.'),
  app_body_too_long: t('Die Anfrage an die App ist zu lang.', 'The request to the app is too long.'),
  delegation_limit: t('Diese Aufgabe wurde schon zu oft weitergegeben.', 'This task has already been passed on too many times.'),
  mission_not_here: t('Diesen Auftrag gibt es in diesem Chat nicht.', 'This task does not exist in this chat.'),
  no_mission: t('Gerade läuft kein Auftrag.', 'No task is running right now.'),
  mission_not_found: t('Diesen Auftrag gibt es nicht.', 'This task does not exist.'),
  chat_invalid: t('Dieser Chat ist nicht gültig.', 'This chat is not valid.'),
  no_plan: t('Dieser Auftrag hat noch keinen Plan.', 'This task has no plan yet.'),
  no_run: t('Gerade läuft kein Zug, in dem ein Plan entstehen kann.', 'No turn is running in which a plan could be made.'),
  plan_exists: t('Es gibt schon einen Plan. Ändere ihn oder starte einen neuen.', 'A plan already exists. Change it or start a new one.'),
  stale_plan: t('Der Plan hat sich inzwischen geändert. Lies ihn neu und versuch es noch einmal.', 'The plan has changed in the meantime. Read it again and try once more.'),
  mission_open: t('Der Auftrag ist noch nicht fertig.', 'The task is not finished yet.'),
  mission_state: t('Das geht in diesem Zustand des Auftrags nicht.', 'This is not possible in the task’s current state.'),
  mission_invalid: t('Diese Angaben zum Auftrag passen nicht.', 'These task details do not fit.'),
  step_not_found: t('Diesen Schritt gibt es nicht.', 'This step does not exist.'),
  step_state: t('Das geht in diesem Zustand des Schritts nicht.', 'This is not possible in the step’s current state.'),
  step_invalid: t('Diese Angaben zum Schritt passen nicht.', 'These step details do not fit.'),
  steps_required: t('Ein Plan braucht mindestens einen Schritt.', 'A plan needs at least one step.'),
  done_when_required: t('Ein Plan braucht eine Angabe, wann er fertig ist.', 'A plan needs to say when it is done.'),
  reason_required: t('Bitte nenn einen Grund.', 'Please give a reason.'),
  action_invalid: t('Diese Aktion passt hier nicht.', 'This action does not fit here.'),
  proof_kind_invalid: t('Diese Art von Beleg gibt es nicht.', 'This kind of proof does not exist.'),
  draft_already_handled: t('Dieser Entwurf wurde schon gesendet oder verworfen.', 'This draft has already been sent or discarded.'),
  connect_card_not_failed: t('Für diese Karte gibt es gerade keinen neuen Link.', 'There is no new link for this card right now.'),
  card_invalid: t('Die Karte passt nicht zu ihrem Typ und wurde nicht gezeigt.', 'The card does not fit its type and was not shown.'),
  card_kind_reserved: t('Diese Karte kann nur OrbitBot selbst zeigen.', 'Only OrbitBot itself can show this card.'),
  card_image_not_attachment: t('Ein Bild der Karte ist keine eigene Datei des Orbis und wurde nicht gezeigt.', 'A picture of the card is not a file of the Orbi and was not shown.'),
  cart_full: t('Der Warenkorb ist voll: Mehr als 30 verschiedene Artikel passen nicht hinein.', 'The cart is full: it holds at most 30 different items.'),
  cart_invalid: t('Der Artikel im Warenkorb ist unvollständig oder ungültig.', 'The cart item is incomplete or invalid.'),
  card_products_unread: t('Die Produktseiten wurden noch nicht gelesen.', 'The product pages have not been read yet.'),
  cart_item_changed: t('Die Karte hat sich geändert. Sieh dir den Artikel noch einmal an.', 'The card has changed. Have another look at the item.'),
  cart_too_dear: t('Artikel über 50.000 € gehen nicht in den Warenkorb.', 'Items above €50,000 cannot go into the cart.'),
  cart_other_currency: t('Im Warenkorb liegt schon etwas in einer anderen Währung.', 'The cart already holds something in another currency.'),
  cart_choose_variant: t('Wähle zuerst auf der Produktseite, was du möchtest.', 'Choose on the product page first.'),
  cart_sold_out: t('Das ist gerade ausverkauft.', 'This is sold out right now.'),
  cart_no_price: t('Zu diesem Artikel steht kein fester Preis in der Karte. Öffne ihn im Shop.', 'This item has no fixed price in the card. Open it in the shop.'),
  cart_item_not_found: t('Diesen Artikel gibt es im Warenkorb nicht mehr.', 'This item is no longer in the cart.'),
  gift_late: t('Das Geschenk käme nach dem Wunschtermin an. Es wurde nichts bestellt.', 'The gift would arrive after the deadline. Nothing was ordered.'),
  order_invalid: t('Die Bestellung ist unvollständig oder ungültig und wurde nicht angelegt.', 'The order is incomplete or invalid and was not created.'),
  order_not_found: t('Diese Bestellung gibt es nicht.', 'This order does not exist.'),
  order_expired: t('Die Bezahlkarte ist abgelaufen. Frag den Orbi noch einmal.', 'The pay card has expired. Ask the Orbi again.'),
  pay_card_expired: t('Die Karte ist abgelaufen. Nimm eine andere Karte.', 'The card has expired. Use another card.'),
  pay_card_gone: t('Diese gespeicherte Karte lässt sich nicht verwenden. Wähl eine andere oder gib sie neu ein.', 'This saved card cannot be used. Choose another one or enter it again.'),
  pay_address_gone: t('Diese Adresse gibt es nicht mehr. Wähl eine andere.', 'This address no longer exists. Choose another one.'),
  pay_address_invalid: t('Die Adresse ist nicht vollständig. Bitte prüfen.', 'The address is not complete. Please check it.'),
  form_already_filled: t('Das ist schon gespeichert. Du kannst das Fenster schließen.', 'This is already saved. You can close the window.'),
  form_name_taken: t('Unter diesem Namen liegt schon etwas im Tresor. Ändere es dort, oder lösch es dort und speicher hier noch einmal.', 'The vault already holds something under this name. Change it there, or delete it there and save here again.'),
  form_incomplete: t('Es fehlt noch etwas. Fülle alle Felder ohne „(optional)“ aus.', 'Something is still missing. Fill in every field without “(optional)”.'),
  storage_full: t('Der Speicher des Servers ist voll. Schaff dort Platz und versuch es dann noch einmal.', 'The server’s disk is full. Free some space there and try again.'),
  orbi_stopping: t('Der Orbi hält gerade noch an. Versuch es gleich noch einmal.', 'The Orbi is still stopping. Try again in a moment.'),
  pay_invalid: t('Die Kartendaten stimmen nicht. Bitte prüfen.', 'The card details are not right. Please check them.'),
  secret_kind: t('Für diesen Eintrag gibt es keine Formularwerte.', 'This entry has no form values.'),
  secret_not_found: t('Diesen Eintrag gibt es nicht mehr.', 'This entry no longer exists.'),
  order_state: t('Die Bestellung hat gerade einen anderen Stand. Es wurde nichts geändert.', 'The order is in a different state. Nothing was changed.'),
  payment_running: t('Gerade wird eine Bestellung bezahlt. Versuch es danach noch einmal.', 'An order is being paid right now. Try again afterwards.'),
  payment_busy: t('Eine andere Bestellung ist noch nicht fertig bezahlt. Schließ sie ab oder versuch es gleich noch einmal.', 'Another order is not paid completely yet. Finish it or try again in a moment.'),
  parcel_invalid: t('Die Sendungsnummer ist ungültig.', 'The tracking number is invalid.'),
  parcel_not_found: t('Dieses Paket gibt es nicht.', 'This parcel does not exist.'),
  price_mismatch: t('Der Betrag weicht von der Freigabe ab. Die Bestellung gilt nicht als bezahlt.', 'The amount differs from the approval. The order is not booked as paid.'),
  shop_not_here: t('Einkaufen geht nur im Einzelchat.', 'Shopping works only in the direct chat.'),
  shop_origin_mismatch: t('Die Adresse gehört nicht zum Shop der Bestellung. Es wurde nichts bestellt.', 'The address does not belong to the shop of the order. Nothing was ordered.'),
  use_order: t('Käufe laufen über eine Bestellung mit Freigabekarte. Es wurde nichts gekauft.', 'Purchases go through an order with an approval card. Nothing was bought.'),
  watch_invalid: t('Die Beobachtung braucht eine Preisgrenze oder „wieder da“.', 'A watch needs a price limit or availability.'),
  watch_limit: t('Es gibt schon 20 Beobachtungen. Lösch zuerst eine.', 'There are already 20 watches. Delete one first.'),
  watch_over: t('Diese Beobachtung ist beendet. Lösch sie und lass deinen Orbi eine neue anlegen.', 'This watch is over. Delete it and have your Orbi make a new one.'),
  watch_not_found: t('Diese Beobachtung gibt es nicht.', 'This watch does not exist.'),
  grant_invalid: t('Das Limit zum Kaufen stimmt nicht: Prüf Beträge, Shop und Laufzeit.', 'The buying limit is not valid: check the amounts, the shop and the duration.'),
  grant_no_recipe: t('Für diesen Shop gibt es noch keine geprüfte Bezahl-Anleitung. Dort bezahlst du jeden Kauf selbst.', 'This shop has no reviewed pay recipe yet. You pay every purchase there yourself.'),
  grant_not_found: t('Für diese Routine gibt es keine Kauf-Erlaubnis.', 'This routine has no permission to buy.'),
  routine_not_found: t('Diese Routine gibt es nicht.', 'This routine does not exist.'),
  watch_url_refused: t('Diese Adresse wird nicht beobachtet: nur https und nur öffentliche Seiten.', 'This address is not watched: https and public pages only.'),
  watch_page_unreadable: t('Diese Seite lässt sich nicht beobachten.', 'This page cannot be watched.'),
  place_not_found: t('Diesen Ort habe ich nicht gefunden.', 'That place was not found.'),
  place_unavailable: t('Die Ortssuche antwortet gerade nicht.', 'The place search is not answering right now.'),
  place_busy: t('Zu viele Ortssuchen auf einmal. Versuch es gleich noch einmal.', 'Too many place searches at once. Try again in a moment.'),
  weather_unavailable: t('Der Wetterdienst antwortet gerade nicht.', 'The weather service is not answering right now.'),
  map_unavailable: t('Die Karte ist gerade nicht erreichbar.', 'The map is not available right now.'),
  map_out_of_range: t('Diesen Kartenausschnitt gibt es nicht.', 'This part of the map does not exist.'),
  logo_not_found: t('Für diese Seite gibt es kein Logo.', 'This site has no logo.'),
  logo_domain: t('Ein Logo braucht eine einfache Adresse wie example.com.', 'A logo needs a plain address like example.com.'),
  card_not_answerable: t('Diese Karte lässt sich hier nicht beantworten.', 'This card cannot be answered here.'),
  composio_wrapper_refused: t('OrbitBot führt Composios eigene Werkzeuge nicht aus.', 'OrbitBot does not run Composio’s own tools.'),
  draft_field_fixed: t('Dieses Feld lässt sich hier nicht ändern. Verwirf den Entwurf und bitte den Orbi um einen neuen.', 'This field cannot be changed here. Discard the draft and ask the Orbi for a new one.'),
  draft_too_long: t('Das ist zu viel für eine Nachricht: höchstens 500 Empfänger je Feld, 500 Zeichen je Adresse, 1.000 im Betreff und 100.000 im Text. Es wurde nichts gesendet.', 'This is too much for one message: at most 500 recipients per field, 500 characters per address, 1,000 in the subject and 100,000 in the text. Nothing was sent.'),
  draft_attachment_unknown: t('Diese Datei gehört nicht zu diesem Chat.', 'This file does not belong to this chat.'),
  draft_attachments_unsupported: (_name, text) => /nur eine Datei/i.test(text)
    ? t('Diese Aktion kann nur eine Datei senden. Entferne die übrigen und sende noch einmal.', 'This action can send only one file. Remove the others and send again.')
    : t('Diese Aktion kann keine Anhänge senden. Entferne die Dateien und sende noch einmal.', 'This action cannot send attachments. Remove the files and send again.'),
  draft_attachment_missing: t('Eine angehängte Datei gibt es nicht mehr. Entferne sie und sende noch einmal.', 'An attached file no longer exists. Remove it and send again.'),
  draft_attachment_changed: t('Eine angehängte Datei wurde nach dem Anhängen geändert. Es wurde nichts gesendet. Entferne sie, häng sie neu an und sende noch einmal.', 'An attached file was changed after it was attached. Nothing was sent. Remove it, attach it again and send again.'),
  draft_attachment_upload_failed: t('Eine Datei ließ sich nicht hochladen. Versuch es noch einmal.', 'A file could not be uploaded. Try again.'),
  draft_not_found: t('Diesen Entwurf gibt es nicht mehr.', 'This draft no longer exists.'),
  unknown_orbi: t('Diesen Orbi gibt es nicht mehr.', 'This Orbi no longer exists.'),
  send_refused: t('Der Dienst hat die Nachricht abgelehnt, sie ging nicht raus. Prüf die Empfänger und das verbundene Konto.', 'The service refused the message, it was not sent. Check the recipients and the connected account.'),
  no_sender: (_name, text) => /mail account/i.test(text)
    ? t('Es ist noch kein Mail-Konto verbunden. Verbinde Gmail oder Outlook unter Einstellungen → Plugins und drück dann auf Senden.', 'No mail account is connected yet. Connect Gmail or Outlook under Settings → Plugins, then press Send.')
    : t('Dafür ist kein Plugin verbunden, das senden kann. Kopiere den Text oder verbinde ein passendes Plugin.', 'No plugin that can send this is connected. Copy the text or connect a matching plugin.'),
  not_found: t('Das gibt es nicht mehr.', 'This no longer exists.'),
  account_not_found: t('Dieses Konto wurde nicht gefunden.', 'This account was not found.'),
  // Rules and permissions
  allow_rule_not_possible: t('Für Geld, Löschen, Nachrichten, Veröffentlichen und Konto-Einstellungen gibt es kein „Immer erlauben“. Nutze „Zuerst fragen“.', 'Money, deleting, messages, publishing and account settings have no “Always allow”. Use “Ask first”.'),
  primary_orbi_protected: t('Den Koordinator kannst du nicht löschen.', 'You cannot delete the coordinator.'),
  primary_confirm_needed: t('Das ist der Koordinator. Bestätige, dass die Rolle wechseln soll.', 'This is the coordinator. Confirm that the role should change.'),
  not_allowed: t('Das wurde nicht erlaubt.', 'This was not allowed.'),
  forbidden: t('Das ist dir hier gerade nicht erlaubt.', 'You are not allowed to do this here right now.'),
  cross_site: t('Das kam nicht von OrbitBot, deshalb hab ich es nicht ausgeführt.', 'That did not come from OrbitBot, so I did not run it.'),
  unauthorized: t('Du bist hier nicht mehr angemeldet. Lade die Seite neu oder starte OrbitBot neu.', 'You are no longer signed in here. Reload the page or restart OrbitBot.'),
  method_not_allowed: t('Das ist hier nicht möglich.', 'This is not possible here.'),
  speech_off: t('Spracheingabe ist auf diesem Server aus. Installiere sie in der Einrichtung.', 'Voice input is off on this server. Install it in the setup.'),
  // Plugins, Composio, MCP
  plugin_needs_own_app: name => t(`${name} braucht eine eigene App beim Anbieter. Lege sie im Composio-Konto an und verbinde dann erneut.`, `${name} needs its own app at the provider. Create it in your Composio account and connect again.`),
  composio_key_invalid: t('Das sieht nicht wie ein Composio-Schlüssel aus.', 'This does not look like a Composio key.'),
  composio_key_rejected: t('Composio hat diesen Schlüssel abgelehnt. Kopiere ihn unter „API Keys“ noch einmal ganz.', 'Composio rejected this key. Copy it again in full from “API Keys”.'),
  composio_key_missing: t('Der Composio-Schlüssel fehlt oder gilt nicht mehr.', 'The Composio key is missing or no longer valid.'),
  composio_refused: (_name, text) => /api key|40[13]|vault entry/i.test(text)
    ? t('Composio hat diesen Schlüssel abgelehnt. Kopiere ihn unter „API Keys“ noch einmal ganz.', 'Composio rejected this key. Copy it again in full from “API Keys”.') : t('Composio hat die Anfrage abgelehnt. Prüfe den Schlüssel und versuch es noch einmal.', 'Composio refused the request. Check the key and try again.'),
  composio_not_found: (name, text) => /account/i.test(text) ? t('Dieses Konto wurde nicht gefunden.', 'This account was not found.') : t(`${name} gibt es bei Composio nicht.`, `${name} does not exist at Composio.`),
  composio_unreachable: t('Composio ist gerade nicht erreichbar. Versuch es gleich noch einmal.', 'Composio is not reachable right now. Try again in a moment.'),
  no_sign_in_link: t('Composio hat keinen Anmeldelink geliefert. Versuch es noch einmal.', 'Composio did not return a sign-in link. Try again.'),
  mcp_name_invalid: t('Der Name darf nur Buchstaben, Ziffern, Bindestriche und einzelne Unterstriche enthalten, keinen Unterstrich am Ende, und nicht „composio“ heißen.', 'The name may only contain letters, digits, hyphens and single underscores, no underscore at the end, and cannot be “composio”.'),
  header_invalid: t('Jede Zusatzangabe braucht einen Namen und einen gespeicherten Schlüssel.', 'Every extra header needs a name and a saved key.'),
  mcp_tool_failed: t('Dort kommt keine passende Antwort. Prüf den Befehl oder die Adresse.', 'There is no usable answer there. Check the command or the address.'),
  mcp_failed: t('Dort kommt keine passende Antwort. Prüf den Befehl oder die Adresse.', 'There is no usable answer there. Check the command or the address.'),
  https_required: t('Eine Adresse muss mit https:// beginnen.', 'An address must start with https://.'),
  command_required: t('Gib einen Befehl oder eine Adresse ein.', 'Enter a command or an address.'),
  // Learning (step 7)
  teach_needs_screen: t('Vormachen geht nur mit dem Live-Bildschirm. Den gibt es hier nicht.', 'Showing a task only works with the live screen. There is none here.'),
  recording_active: t('Du zeigst Orbi gerade schon etwas. Tipp erst auf „Fertig“.', 'You are already showing Orbi something. Tap Done first.'),
  skill_invalid: t('Die Fähigkeit ist unvollständig. Orbi muss sie noch einmal aufschreiben.', 'The skill is incomplete. Orbi has to write it down again.'),
  import_too_long: t('Der Text ist zu lang. Schick höchstens 200 Zeilen mit je 300 Zeichen.', 'The text is too long. Send at most 200 lines of 300 characters.'),
  onepassword_invalid: t('Der Schlüssel für 1Password sieht nicht richtig aus. Kopier ihn noch einmal.', 'The 1Password key does not look right. Copy it again.'),
  // Upstream and server
  upstream_failed: t('Der Dienst ist gerade nicht erreichbar. Versuch es gleich noch einmal.', 'The service is not reachable right now. Try again in a moment.'),
  unavailable: t('Der Dienst ist gerade nicht erreichbar. Versuch es gleich noch einmal.', 'The service is not reachable right now. Try again in a moment.'),
  send_unclear: t('Unklar, ob gesendet. Schau erst in deinen Gesendet-Ordner, bevor du es noch einmal sendest.', 'Unclear whether it was sent. Check your Sent folder before you send it again.'),
  mailbox_unclear: t('Noch nicht gesendet: Du hast mehrere Postfächer verbunden. Unter „Von“ steht, von welchem die Nachricht rausgeht. Passt das, sende noch einmal.', 'Not sent yet: you have connected several mailboxes. “From” says which one the message goes out from. If that is right, send again.'),
  mailbox_gone: t('Dieses Postfach ist nicht mehr verbunden. Verbinde es unter Einstellungen → Plugins neu und sende dann noch einmal.', 'This mailbox is not connected any more. Connect it again under Settings → Plugins, then send again.'),
  file_only_on_mac: t('Diese Datei liegt nur auf deinem Mac. Öffne sie in der OrbitBot-App auf dem Mac.', 'This file is only on your Mac. Open it in the OrbitBot app on the Mac.'),
  check_image_only: t('Das Bild ist nur zur Kontrolle und wurde nicht gesendet.', 'The picture is only a check and was not sent.'),
  file_already_shown: t('Diese Datei steht schon im Chat.', 'This file is already in the chat.'),
  not_saved: t('Der Server konnte die Nachricht nicht speichern. Versuch es noch einmal.', 'The server could not save the message. Try again.'),
  turn_over: t('Diese Arbeit wurde gerade beendet.', 'This work was just ended.'),
  orbi_deleted: t('Dieser Orbi wird gerade gelöscht.', 'This Orbi is being deleted.'),
  upstream_timeout: t('Das hat zu lange gedauert. Versuch es noch einmal.', 'That took too long. Try again.'),
  timeout: t('Das hat zu lange gedauert. Versuch es noch einmal.', 'That took too long. Try again.'),
  upstream_rate_limited: t('Das Limit ist gerade voll. Versuch es später noch einmal.', 'The limit is full for now. Try again later.'),
  rate_limited: t('Das Limit ist gerade voll. Versuch es später noch einmal.', 'The limit is full for now. Try again later.'),
  internal: t('Da ist etwas schiefgelaufen. Versuch es gleich noch einmal.', 'Something went wrong. Try again in a moment.'),
};

/** Codes that only name the kind of failure; a known server text says more. */
const GENERIC_CODES = new Set(['bad_request', 'unprocessable']);
/** Marks a rule that names a concrete input problem; only these apply to a generic code. */
const INPUT = 'input';
/** The Tresor without its key: above its page and for whatever needs an entry. */
export const VAULT_UNREADABLE = t('Der Tresor lässt sich nicht lesen, weil sein Schlüssel fehlt oder nicht passt. Leg die Datei vault.key aus deiner Sicherung in den Datenordner zurück und starte OrbitBot neu. Ist der Schlüssel verloren, lösch die Einträge im Tresor und trag sie neu ein.', 'The vault cannot be read because its key is missing or does not fit. Put the file vault.key from your backup back into the data folder and restart OrbitBot. If the key is lost, delete the entries in the vault and enter them again.');

/**
 * One short German sentence for any error (Error, server text or string). The server sends a machine-readable `code`
 * next to its English text: the code is looked up first. Without a known code the English text is matched by the rules
 * below, plain German passes, the rest becomes `fallback`. `name` is the plugin or Orbi the error is about.
 */

/** True for a fixed German line of the server that a person can read as it is: no path, code or system error in it. */
export const plainServerLine = text => knownServerLine(text) && GERMAN.test(text) && !TECHNICAL.test(text);

export function germanError(error, fallback = t('Das hat nicht geklappt. Versuch es noch einmal.', 'That did not work. Try again.'), name = t('Dieses Plugin', 'This plugin')) {
  const known = ERROR_CODES[error?.code];
  // A generic code (bad_request) says less than a known input text ("Name is required"): there the rules marked
  // INPUT come first and the code's own sentence is the fallback. The broad rules (network, server, not found …)
  // stay off, so a 400 that only mentions such a word still reads as an input problem.
  const generic = GENERIC_CODES.has(error?.code);
  if (known && !generic) return typeof known === 'function' ? known(name, String(error?.message ?? '')) : known;
  const text = String(error?.message ?? error ?? '').trim();
  if (!text) return known || fallback;
  const server = serverText(text); // a fixed German line of the server, in English
  if (server !== text) return server;
  const rules = [
    [/The vault cannot be read/, VAULT_UNREADABLE, INPUT],
    [/Could not decrypt the vault entry|Invalid vault (?:nonce|payload)/, t('Dieser Tresor-Eintrag ist beschädigt und nicht mehr lesbar. Lösch ihn im Tresor und trag ihn neu ein.', 'This vault entry is damaged and can no longer be read. Delete it in the vault and enter it again.'), INPUT],
    [/^Unklar, ob gesendet\./, ERROR_CODES.send_unclear], // a draft card without a code
    [/cannot use this model|model .{0,60}(not recognized|not found|does not exist)/i, t('Dieses Modell gibt es in diesem Programm gerade nicht. Wähle unten im Chat ein anderes Modell.', 'This program does not offer this model right now. Choose another model at the bottom of the chat.')],
    [/failed to fetch|networkerror|load failed|network|offline|unreachable|ECONNREFUSED/i, t('Gerade klappt die Verbindung nicht. Prüf kurz dein Netz und versuch es gleich noch einmal.', 'The connection is not working right now. Check your network and try again in a moment.')],
    [/group is working/i, t('Das geht gerade nicht, weil die Gruppe noch arbeitet. Halte sie an oder warte kurz.', 'This is not possible right now because the group is still working. Stop it or wait a moment.')],
    [/is working|already running|queued/i, t('Das geht gerade nicht, weil der Orbi noch arbeitet. Halte ihn an oder warte kurz.', 'This is not possible right now because the Orbi is still working. Stop it or wait a moment.')],
    // "busy" comes from programs and the system (a sign-in, a locked file) and says nothing about an Orbi.
    [/\bbusy\b/i, t('Gerade ist noch etwas anderes im Gange. Versuch es gleich noch einmal.', 'Something else is still going on. Try again in a moment.')],
    [/stale|version is required|conflict/i, t('Das wurde gerade woanders geändert. Versuch es noch einmal.', 'This was just changed somewhere else. Try again.')],
    [/already decided/i, t('Das wurde schon entschieden.', 'This has already been decided.')],
    [/timed? ?out|zeitlimit/i, t('Das hat zu lange gedauert. Versuch es noch einmal.', 'That took too long. Try again.')],
    [/not included in your|buy credits/i, t('Dieses Modell ist in deinem Abo gerade nicht enthalten. Wähle unten im Chat ein anderes Modell.', 'This model is not included in your plan right now. Choose another model at the bottom of the chat.')],
    [/usage limit|weekly usage|rate.?limit|(hit|reached) your( [\w-]+){0,3} limit|quota|\b429\b/i, t('Das Limit ist gerade voll. Versuch es später noch einmal.', 'The limit is full for now. Try again later.')],
    [/payload too large|\b413\b|too large/i, t('Die Datei ist zu groß.', 'The file is too large.')],
    [/couldn'?t start|no such file|ENOENT|spawn|harness not found|uses another harness/i, t('Dieser Orbi startet gerade nicht. Schau unter Einstellungen → Programme nach.', 'This Orbi is not starting right now. Check Settings → Programs.')],
    [/at must be in the future/i, t('Der Zeitpunkt muss in der Zukunft liegen.', 'The time must be in the future.'), INPUT],
    [/cron|schedule|\bat must\b|cron or at/i, t('Der Zeitplan ist nicht gültig.', 'The schedule is not valid.')],
    [/name.*(exist|taken|duplicate|unique)|already exists/i, t('Dieser Name ist schon vergeben.', 'This name is already taken.'), INPUT],
    [/name is required|name and members are required/i, t('Bitte gib einen Namen ein.', 'Please enter a name.'), INPUT],
    [/^unknown attachment$/i, t('Eine angehängte Datei gibt es nicht mehr. Entferne sie und sende noch einmal.', 'An attached file no longer exists. Remove it and send again.'), INPUT],
    [/text is required/i, t('Bitte schreib einen Text.', 'Please write some text.'), INPUT],
    [/instruction/i, t('Bitte schreib einen Text.', 'Please write some text.')],
    [/invalid figure/i, t('Diese Form gibt es nicht.', 'This shape does not exist.'), INPUT],
    [/emoji must be/i, t('Bitte wähle genau ein Emoji.', 'Please choose exactly one emoji.'), INPUT],
    [/primary Orbi/i, t('Den Koordinator kannst du nicht löschen.', 'You cannot delete the coordinator.')],
    [/q must have/i, t('Der Suchbegriff ist nicht gültig.', 'The search term is not valid.'), INPUT],
    [/needs its own app/i, t(`${name} braucht eine eigene App beim Anbieter. Lege sie im Composio-Konto an und verbinde dann erneut.`, `${name} needs its own app at the provider. Create it in your Composio account and connect again.`)],
    [/rejected this API key/i, t('Composio hat diesen Schlüssel abgelehnt. Kopiere ihn unter „API Keys“ noch einmal ganz.', 'Composio rejected this key. Copy it again in full from “API Keys”.')],
    [/does not look like a Composio API key/i, t('Das sieht nicht wie ein Composio-Schlüssel aus.', 'This does not look like a Composio key.'), INPUT],
    [/vault entry named `composio`|Composio HTTP 40[13]/i, t('Der Composio-Schlüssel fehlt oder gilt nicht mehr.', 'The Composio key is missing or no longer valid.')],
    [/returned no sign-in link/i, t('Composio hat keinen Anmeldelink geliefert. Versuch es noch einmal.', 'Composio did not return a sign-in link. Try again.')],
    [/Connected account not found/i, t('Dieses Konto wurde nicht gefunden.', 'This account was not found.')],
    [/Toolkit not found|Composio HTTP 404/i, t(`${name} gibt es bei Composio nicht.`, `${name} does not exist at Composio.`)],
    [/Composio HTTP 5\d\d|request failed/i, t('Composio ist gerade nicht erreichbar. Versuch es gleich noch einmal.', 'Composio is not reachable right now. Try again in a moment.')],
    [/MCP name needs/i, t('Der Name darf nur Buchstaben, Ziffern, Bindestriche und Unterstriche enthalten.', 'The name may only contain letters, digits, hyphens and underscores.'), INPUT],
    [/require an HTTPS URL/i, t('Eine Adresse muss mit https:// beginnen.', 'An address must start with https://.'), INPUT],
    [/A command is required|command is required/i, t('Gib einen Befehl oder eine Adresse ein.', 'Enter a command or an address.'), INPUT],
    [/Every header needs/i, t('Jede Zusatzangabe braucht einen Namen und einen gespeicherten Schlüssel.', 'Every extra header needs a name and a saved key.'), INPUT],
    [/^MCP |MCP server/i, t('Dort kommt keine passende Antwort. Prüf den Befehl oder die Adresse.', 'There is no usable answer there. Check the command or the address.')],
    [/not allowed/i, t('Das wurde nicht erlaubt.', 'This was not allowed.')],
    [/unauthori|forbidden|\b40[13]\b|token required/i, t('Das ist dir hier gerade nicht erlaubt.', 'You are not allowed to do this here right now.')],
    [/not found|\b404\b/i, t('Das gibt es nicht mehr.', 'This no longer exists.')],
    [/(?:Fehler|Error) 5\d\d|\b50[0-4]\b/i, t('Da ist etwas schiefgelaufen. Versuch es gleich noch einmal.', 'Something went wrong. Try again in a moment.')],
  ];
  const match = rules.find(([pattern, , input]) => (!generic || input === INPUT) && pattern.test(text));
  if (match) return match[1];
  if (generic) return plainServerLine(text) ? text : known; // a finished sentence of the server says more than the code
  if (lang === 'en') return fallback; // German text with no known translation never shows in English
  return GERMAN.test(text) && !TECHNICAL.test(text) && !/^(?:Fehler|Error) \d+$/.test(text) ? text : fallback;
}

export async function copyText(text) {
  // Synchronous copy first: it only works inside the click itself, and the app window's clipboard API can hang.
  const area = document.createElement('textarea');
  area.value = text;
  area.readOnly = true;
  area.className = 'clipboard-fallback';
  const active = document.activeElement;
  document.body.append(area);
  area.select();
  let copied = false;
  try { copied = document.execCommand('copy'); } catch {}
  area.remove();
  if (active?.focus) try { active.focus({ preventScroll: true }); } catch {}
  if (copied) return true;
  if (navigator.clipboard?.writeText) {
    try {
      await Promise.race([navigator.clipboard.writeText(text), new Promise((_, reject) => setTimeout(reject, 1200))]);
      return true;
    } catch {}
  }
  return false;
}

/** The one loading indicator: a small ring that turns (no Orbis). */
/** The origin a caller from outside can use, or null when this page came through a loopback address
 * (the Mac app's SSH tunnel, a local test): 127.0.0.1:<port> only works on this computer. */
export function outsideOrigin(origin = location.origin) {
  let host;
  try { host = new URL(origin).hostname.toLowerCase(); } catch { return null; }
  const loopback = host === 'localhost' || host.endsWith('.localhost') || host === '[::1]' || host === '::1' || /^127\.\d+\.\d+\.\d+$/.test(host) || host === '0.0.0.0';
  return loopback ? null : origin;
}

export const loadingRing = (size = 16) => `<span class="loading-ring loading-ring-${size}" aria-hidden="true"></span>`;
/** THE line of a list or page that still loads: the ring and a sentence. */
export const loadingLine = (text = t('Wird geladen …', 'Loading …')) => `<p class="st-load" role="status">${loadingRing()}${esc(text)}</p>`;
/** The same inside a row, a button or a status line: a small ring and the words. */
export const loadingText = (text = t('Wird geladen …', 'Loading …')) => `<span class="loading-text">${loadingRing(14)}${esc(text)}</span>`;
/** THE band of a list or page that did not load. `retry` and `dismiss` are the data-action names of its buttons. */
export const errorBand = (text, retry = '', dismiss = '') => `<div class="st-error" role="alert">${svg('alert', 16)}<span>${esc(text)}</span>${retry ? `<button type="button" class="btn small" data-action="${retry}">${t('Erneut versuchen', 'Try again')}</button>` : ''}${dismiss ? closeButton({ label: t('Hinweis schließen', 'Close notice'), attrs: `data-action="${dismiss}"`, small: true }) : ''}</div>`;

/** Progress bar for installs: a fraction 0–1 fills it, `null` (unknown) lets a segment run. */
export const loadingBar = () => '<div class="loading-bar indeterminate" role="progressbar" aria-valuemin="0" aria-valuemax="100"><i></i></div>';
export function setBar(bar, share) {
  if (!bar) return;
  const known = typeof share === 'number';
  bar.classList.toggle('indeterminate', !known);
  bar.firstElementChild.style.transform = known ? `scaleX(${Math.min(1, Math.max(0.04, share))})` : '';
  if (known) bar.setAttribute('aria-valuenow', String(Math.round(share * 100)));
  else bar.removeAttribute('aria-valuenow');
}

/** Closes every open menu except `keep` and the menus it hangs from (a submenu keeps its parent open). */
export const closePops = keep => {
  if (!keep) closeAllPopovers(); // the HeroUI overlays (core/popover.js) close with the old menus
  const bleiben = new Set();
  for (let pop = keep; pop; pop = pop._parent) bleiben.add(pop);
  $$('.pop.open:not([inert])').forEach(pop => { if (bleiben.has(pop)) return; fadeOut(pop); pop.classList.remove('open'); });
};

/**
 * Opens a menu (.pop) next to `target`: an element, or a point `{ x, y }` (right-click).
 * Options (or just `true` for "above"): `up` opens above the target, `side: 'right'` opens beside it (a submenu),
 * `parent` is the menu it hangs from (it stays open while the submenu is).
 */
export function placePop(pop, target, options = false) {
  const { up = false, side = '', parent = null } = typeof options === 'boolean' ? { up: options } : options;
  pop._parent = parent;
  typed = ''; // a fresh menu starts a fresh type-ahead
  closePops(pop);
  pop._anchor = target.getBoundingClientRect ? target : null;
  pop.classList.add('open');
  pop.setAttribute('role', 'menu');
  pop.querySelectorAll('button:not(.select__trigger)').forEach(button => button.setAttribute('role', 'menuitem'));
  let rect = target.getBoundingClientRect ? target.getBoundingClientRect() : { left: target.x, right: target.x, top: target.y, bottom: target.y };
  // Beside a menu that may still be scaling in: its laid-out box, not the animated one.
  if (side === 'right' && target.classList?.contains('pop') && target.style.left) rect = { left: parseFloat(target.style.left), right: parseFloat(target.style.left) + target.offsetWidth, top: rect.top, bottom: rect.bottom };
  const width = pop.offsetWidth, height = pop.offsetHeight;
  let left, top;
  if (side === 'right') { // beside the row: right of it, or left when there is no room; its first row lines up with the target
    left = rect.right + 4 + width <= innerWidth - 8 ? rect.right + 4 : rect.left - 4 - width;
    top = rect.top - 6;
  } else {
    left = rect.left;
    const preferredTop = up ? rect.top - height - 8 : rect.bottom + 7;
    top = preferredTop < 8 ? rect.bottom + 7 : preferredTop;
  }
  const x = Math.max(8, Math.min(innerWidth - width - 8, left)), y = Math.max(8, Math.min(innerHeight - height - 8, top));
  pop.style.left = `${x}px`;
  pop.style.top = `${y}px`;
  // Beside its row, else under or over its opener, whichever it ended up (it may have been turned or pushed in).
  const edge = side === 'right' ? (x >= rect.right ? 'right' : 'left') : y + height / 2 < (rect.top + rect.bottom) / 2 ? 'top' : 'bottom';
  pop.style.setProperty('--pop-origin', anchorPoint(rect, edge, x, y, width, height));
  pop.toggleAttribute('data-instant', isKeyboardModality());
  return pop;
}

let typed = '', typedAt = 0;
/** Type-ahead for every menu: a letter jumps to the next row that starts with the typed text. Returns whether it handled the key. */
function typeAhead(event, items) {
  if (event.key.length !== 1 || event.ctrlKey || event.metaKey || event.altKey || event.target.closest?.('input, textarea, [contenteditable]')) return false;
  const now = Date.now();
  if (now - typedAt > 700) typed = '';
  if (event.key === ' ' && !typed) return false; // Space presses the row
  typedAt = now;
  typed += event.key.toLocaleLowerCase();
  event.preventDefault();
  const start = Math.max(0, items.indexOf(document.activeElement)) + (typed.length === 1 ? 1 : 0);
  const order = [...items.slice(start), ...items.slice(0, start)];
  order.find(item => item.textContent.trim().toLocaleLowerCase().startsWith(typed))?.focus();
  return true;
}

/** The one keyboard handler of every menu: arrows, Home/End, Right opens a submenu, Left or Escape leaves it, Tab closes all. */
document.addEventListener('keydown', event => {
  const openPops = $$('.pop.open:not([inert])'); // not the fading ghost copy that fadeOut() leaves for a moment
  if (!openPops.length) return;
  const topmost = openPops[openPops.length - 1];
  // Escape and Left close the topmost submenu first, wherever focus is (it may still sit on the row that opened it).
  const pop = topmost._parent && (event.key === 'Escape' || event.key === 'ArrowLeft') ? topmost
    : openPops.find(item => item.contains(document.activeElement)) || topmost;
  const items = [...pop.querySelectorAll('button:not([disabled])')].filter(item => item.offsetParent !== null);
  const sub = pop._parent && (event.key === 'Escape' || event.key === 'ArrowLeft');
  if (sub) { // back to the parent row
    event.preventDefault();
    const anchor = pop._anchor;
    closePops(pop._parent);
    anchor?.focus?.({ preventScroll: true });
    return;
  }
  if (event.key === 'Escape' || event.key === 'Tab') {
    // Focus goes back to the button that opened the menu (Tab then moves on from there), not to a hidden item.
    const anchor = openPops[0]._anchor;
    if (event.key === 'Escape') event.preventDefault();
    closePops();
    anchor?.focus?.({ preventScroll: true });
    return;
  }
  if (event.key === 'ArrowRight' && document.activeElement?.matches?.('[aria-haspopup]')) {
    event.preventDefault();
    document.activeElement.click();
    const deepest = $$('.pop.open:not([inert])').pop();
    if (deepest && deepest !== pop) deepest.querySelector('button:not([disabled])')?.focus();
    return;
  }
  if (items.length && typeAhead(event, items)) return;
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key) || !items.length) return;
  event.preventDefault();
  const index = items.indexOf(document.activeElement);
  const next = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1
    : event.key === 'ArrowDown' ? (index + 1) % items.length : (index - 1 + items.length) % items.length;
  items[next].focus();
});

const FOCUS_TARGETS = 'button:not([disabled]), input:not([disabled]), textarea:not([disabled]), select:not([disabled]), a[href], iframe, details > summary:first-of-type, [tabindex="0"]';

/** In an inert part (the hidden half of a button that turns into steps) or inside a closed <details>, of which only the summary shows. */
function shutAway(item) {
  if (item.closest('[inert]')) return true;
  for (let details = item.closest('details:not([open])'); details; details = details.parentElement.closest('details:not([open])')) {
    if (!details.querySelector(':scope > summary')?.contains(item)) return true;
  }
  return false;
}

/** Keeps Tab inside a dialog: call it from the dialog's keydown handler for the Tab key. */
export function trapFocus(event, container) {
  // Every Tab is moved here: WebKit (the Mac app) skips buttons on Tab and would leave the dialog mid-way.
  const items = [...container.querySelectorAll(FOCUS_TARGETS)].filter(item => item.offsetParent !== null && item.tabIndex >= 0 && !shutAway(item));
  event.preventDefault();
  if (!items.length) return;
  const before = document.activeElement, step = event.shiftKey ? -1 : 1, index = items.indexOf(before);
  let next = index < 0 ? (event.shiftKey ? items.length - 1 : 0) : (index + step + items.length) % items.length;
  // A target that refuses the focus (visibility: hidden) must not hold Tab: go on, one round at most.
  for (let tried = 0; tried < items.length; tried++, next = (next + step + items.length) % items.length) {
    items[next].focus();
    if (document.activeElement !== before) return;
  }
}

export function field({ label, type = 'text', value = '', placeholder = '', hint = '', size = '', multiline = false, onInput } = {}) {
  const wrapper = document.createElement('label');
  wrapper.className = `fld ${size}`.trim();
  const caption = document.createElement('span');
  caption.textContent = label || '';
  const input = document.createElement(multiline ? 'textarea' : 'input');
  if (!multiline) input.type = type;
  input.className = `field ${size}`.trim();
  input.value = value;
  input.placeholder = placeholder;
  if (onInput) input.addEventListener('input', () => onInput(input.value));
  wrapper.append(caption, input);
  if (hint) {
    const note = document.createElement('small');
    note.textContent = hint;
    wrapper.append(note);
  }
  return wrapper;
}

/** The ONE choice list: HeroUI Cell Select under the existing helper names and select-like contract. */
export const dropdownHtml = options => cellSelectHtml(options);
export const dropdown = options => createCellSelect(options);

export function selectField({ label, options = [], value = '', onChange } = {}) {
  const wrapper = document.createElement('label');
  wrapper.className = 'fld';
  const caption = document.createElement('span');
  caption.textContent = label || '';
  wrapper.append(caption, dropdown({ options: options.map(option => typeof option === 'string' ? [option, option] : option), value, onChange }));
  return wrapper;
}

export function switchControl({ checked = false, label = '', disabled = false, onChange } = {}) {
  return createSwitch({ selected: checked, ariaLabel: label, disabled, onChange }).el;
}

export function button({ text = '', kind = '', size = '', icon = '', type = 'button', onClick } = {}) {
  const element = document.createElement('button');
  element.type = type;
  element.className = ['btn', kind, size].filter(Boolean).join(' ');
  element.innerHTML = `${icon ? svg(icon, 16) : ''}${esc(text)}`;
  if (onClick) element.addEventListener('click', onClick);
  return element;
}

// A double click goes one step only. A card that redraws itself, one that moves up or a dialog that opens puts another
// button under the pointer: the second click must not press what was not there for the first one.
const ONE_STEP = '.btn, .button--primary, .button--danger, .approval-card__dismiss, .dm-mic';
let firstPressed = null;
window.addEventListener('click', event => {
  const control = event.target.closest?.(ONE_STEP);
  if (event.detail <= 1) { firstPressed = control; return; }
  if (control && control !== firstPressed) { event.preventDefault(); event.stopImmediatePropagation(); }
}, true);
// The same for a held Enter: the next question gets the focus on its button, the repeated key must not press it.
window.addEventListener('keydown', event => {
  if (event.repeat && event.key === 'Enter' && event.target.closest?.(`${ONE_STEP}, .approval-card__option-content`)) event.preventDefault();
}, true);

function choiceGroup(role, { items = [], value, onChange, label = '', className = '', size = 'sm' } = {}) {
  const control = createSegment({
    items: items.map(item => typeof item === 'string' ? { id: item, label: item } : { ...item, id: item.id ?? item.value }),
    selectedKey: value, onSelectionChange: onChange, label, className, size, role,
  });
  control.el.setValue = control.setSelectedKey;
  return control.el;
}

/** A field with maxlength drops what goes past it without a word (a pasted 73-character name keeps 60). In every .fld field
 *  (dialogs, setup, settings forms) a note under the field then says so; it goes again once the text is shorter than the limit. */
const LIMITED = 'input:is([type="text"], [type="search"], [type="url"], [type="email"], :not([type])), textarea';
/** The field's own hint or error line (`<small>` right in the .fld label), never the limit note. Every caller that writes a
 *  hint or an error under a field takes its line here, so the note and the line never swap texts. */
export const fieldLine = fld => fld?.querySelector(':scope > small:not(.fld-limit)') || null;
function limitNote(field, cut) {
  const label = field.closest('.fld') || (field.matches('.approval-card__custom-input, .batch-card__custom') ? field.parentElement : null); // the own answer in a card
  if (!label || field.maxLength <= 0) return;
  let note = label.querySelector(':scope > small.fld-limit');
  if (!cut) { note?.remove(); return; }
  if (!note) { note = document.createElement('small'); note.className = 'fld-limit'; note.setAttribute('role', 'status'); field.after(note); } // right under the field, above its hint or error line
  note.textContent = t(`Höchstens ${field.maxLength} Zeichen, der Rest wurde nicht übernommen.`, `${field.maxLength} characters at most; the rest was left out.`);
}
/** Text typed or pasted into an email field: it has no selection API (selectionStart is null), so the cut is checked after the input. */
const insertedText = new WeakMap();
function cutsText(field, text) {
  if (!text || !field.matches?.(LIMITED) || field.maxLength <= 0) return false;
  // An email field has no selection: text for a field that is already full was cut whole. Chromium then fires no input event at
  // all, so the check after the input would never run. A replaced selection makes the field shorter, and input takes the note away.
  if (field.selectionStart == null) { insertedText.set(field, text); return field.value.length >= field.maxLength; }
  const kept = field.value.length - (field.selectionEnd - field.selectionStart);
  return kept + text.length > field.maxLength;
}
/** A limited field: a text input or textarea of LIMITED with a maxlength. */
const isLimited = field => field.matches?.(LIMITED) && field.maxLength > 0;
// Safari and the Mac app (WebKit) cut the text at maxlength before beforeinput: its data is only the part that fits, and text that
// does not fit at all (a key on a full field, an emoji with one slot left) comes with no text. WebKit's textInput, just before it,
// still carries the whole text of a typed key or a paste, so a key that is cut in part is seen there. An empty insertText is only
// ever what maxlength left over, whatever the fill level, so it always means a cut.
// Known gap in WebKit: text from an input method, dictation, the emoji picker or text replacement that is cut only in part reaches
// beforeinput already shortened and sends no textInput. Nothing on the page tells it from text that fits exactly, so no note shows.
document.addEventListener('textInput', event => { if (cutsText(event.target, event.data || '')) limitNote(event.target, true); }, true);
document.addEventListener('beforeinput', event => {
  if (!event.inputType?.startsWith('insert')) return;
  const field = event.target;
  const dropped = event.inputType === 'insertText' && event.data === '' && isLimited(field);
  if (dropped || cutsText(field, event.data ?? event.dataTransfer?.getData('text/plain') ?? '')) limitNote(field, true);
}, true);
document.addEventListener('paste', event => { if (cutsText(event.target, event.clipboardData?.getData('text/plain') || '')) limitNote(event.target, true); }, true);
document.addEventListener('input', event => {
  const field = event.target;
  if (!field.matches?.(LIMITED) || field.maxLength <= 0) return;
  // WebKit follows the empty beforeinput of dropped text with an empty input: nothing changed, so the note stays.
  if (event.inputType === 'insertText' && event.data === '') return;
  const inserted = insertedText.get(field);
  insertedText.delete(field);
  // An email field drops line breaks and outer spaces itself; a text that is still not whole was cut at the limit.
  const whole = inserted?.replace(/[\r\n]/g, '').trim();
  if (whole && field.value.length >= field.maxLength && !field.value.includes(whole)) limitNote(field, true);
  else if (field.value.length < field.maxLength) limitNote(field, false);
}, true);

/** Arrow keys, Home and End move between the tabs of a tablist or the radios of a radiogroup and choose the one reached
 *  (WAI-ARIA tabs and radio group, automatic activation). The chosen one is the single Tab stop (roving tabindex, core/slider.js). */
const CHOICE_ROWS = '[role="tablist"], [role="radiogroup"], .tabs, .filter, .oo-filter'; // every single-choice row
document.addEventListener('keydown', event => {
  if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key) || event.altKey || event.ctrlKey || event.metaKey) return;
  // HeroUI groups move their own focus; a segment drawn as markup without core/segment.js (the Settings pills) is moved here.
  if (event.defaultPrevented || event.target.closest?.('.segment')?._hydrated || event.target.closest?.('.radio-button-group, .checkbox-button-group')) return;
  const item = event.target.closest?.('[role="tab"], [role="radio"], .tabs > button, .filter > button, .oo-filter > button');
  const list = item?.closest(CHOICE_ROWS);
  if (!list) return;
  const horizontalOnly = item.getAttribute('role') !== 'radio' && list.getAttribute('role') !== 'radiogroup';
  if (horizontalOnly && ['ArrowUp', 'ArrowDown'].includes(event.key)) return; // tabs and pills are horizontal; radios also answer to up and down
  const items = [...list.querySelectorAll('[role="tab"], [role="radio"], :scope > button')].filter(element => !element.disabled && element.closest(CHOICE_ROWS) === list && element.offsetParent !== null);
  const index = items.indexOf(item);
  if (index < 0) return;
  event.preventDefault();
  const step = ['ArrowRight', 'ArrowDown'].includes(event.key) ? 1 : -1;
  const next = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1 : (index + step + items.length) % items.length;
  items[next].focus();
  items[next].click();
});

export const pillTabs = options => choiceGroup('tablist', options);
export const filterChips = options => choiceGroup('radiogroup', options);

export function searchFieldHtml({ id = '', placeholder = t('Suchen', 'Search'), value = '', label = '' } = {}) {
  return `<label class="search-field" data-empty="${!value}">${svg('search', 16)}<input${id ? ` id="${esc(id)}"` : ''} type="search" value="${esc(value)}" placeholder="${esc(placeholder)}" aria-label="${esc(label || placeholder)}" autocomplete="off" spellcheck="false">${closeButton({ label: t('Suche leeren', 'Clear search'), className: 'search-field__clear', attrs: 'data-search-clear', small: true })}</label>`;
}

export function searchField({ placeholder = t('Suchen', 'Search'), value = '', onInput } = {}) {
  const holder = document.createElement('template');
  holder.innerHTML = searchFieldHtml({ placeholder, value });
  const wrapper = holder.content.firstElementChild;
  const input = wrapper.querySelector('input');
  input.addEventListener('input', () => { wrapper.dataset.empty = String(!input.value); onInput?.(input.value); });
  wrapper.querySelector('[data-search-clear]').addEventListener('click', () => { input.value = ''; input.dispatchEvent(new Event('input', { bubbles: true })); input.focus(); });
  return wrapper;
}

const STATUS_LABEL = { ok: t('Verbunden', 'Connected'), done: t('Neue Nachricht', 'New message'), needs: t('Braucht dich', 'Needs you'), danger: t('Fehler', 'Error'), off: t('Aus', 'Off') };
export const statusDot = (kind = 'ok') => `<span class="status-dot ${esc(kind)}" role="img" aria-label="${esc(STATUS_LABEL[kind] || kind)}"></span>`;
/** `kind` 'wait': a ring turns where the dot stands, until the state is known. */
export const statusText = (kind, text) => `<span class="status">${kind === 'wait' ? loadingRing(14) : `<span class="status-dot ${esc(kind)}" aria-hidden="true"></span>`}${esc(text)}</span>`;
/** Profile avatar (Figma 05.01, old Orbit app): initials in one of five colours and three fonts. */
export const AVATAR_COLORS = [['blau', t('Blau', 'Blue')], ['gruen', t('Grün', 'Green')], ['rosa', t('Rosa', 'Pink')], ['violett', t('Violett', 'Purple')], ['sand', t('Sand', 'Sand')]]; // the pastels are --avatar-* in tokens.css
// Short names: each font choice shows its own name, set in that font (a bare "Aa" three times was hard to tell apart).
export const AVATAR_FONTS = [['schlicht', t('Schlicht', 'Plain')], ['serifen', t('Serifen', 'Serif')], ['mono', 'Mono']];
/** Up to two initials, letters only ("Alex Example" → "AE"). */
export const initials = name => String(name).split(/\s+/).map(word => [...word].find(ch => /\p{L}/u.test(ch)) || '').filter(Boolean).slice(0, 2).join('').toLocaleUpperCase('de');
export const avatar = (name = '', large = false, look = {}) => {
  const color = AVATAR_COLORS.some(([id]) => id === look.avatarColor) ? ` data-color="${look.avatarColor}"` : '';
  const font = AVATAR_FONTS.some(([id]) => id === look.avatarFont) ? ` data-font="${look.avatarFont}"` : '';
  return `<span class="avatar-circle${large ? ' large' : ''}"${color}${font} aria-hidden="true">${esc(initials(name) || '?')}</span>`;
};

let dialogCounter = 0;

/** Focus goes back to whoever opened a dialog (if it is still there and focus has not moved on to something else). */
const restoreFocus = previous => { if (previous?.isConnected) previous.focus?.({ preventScroll: true }); };

/** Where focus goes when a dialog opens: what the caller marked, else the first field you can use, else the main button, else the card
 *  itself (so Escape works and the close "×" is never what a stray Enter presses). Hidden and disabled things are skipped. */
const startFocus = (card, start) => {
  const usable = selector => [...card.querySelectorAll(selector)].find(item => !item.disabled && !item.closest('[hidden]') && item.offsetParent !== null);
  const marked = start && card.querySelector(start);
  if (marked && !marked.disabled) return marked;
  const found = usable('[autofocus]') || usable('input:not([type="hidden"]), textarea, select, .select__trigger')
    || usable('.dialog-footer .btn.primary') || usable('.dialog-footer .btn');
  if (found) return found;
  card.tabIndex = -1;
  return card;
};

/**
 * The ONE dialog of the app (Figma 03_13a): a dimmed layer with a card (title, close button, content, buttons).
 * Every dialog is built here, so look and keyboard behaviour are the same everywhere: Tab stays inside, Escape and a click
 * on the dimmed area close it (a click outside does not close a `form` dialog, so typed input is never lost), focus returns to the opener.
 *   title    heading (text); `logo` is trusted HTML before it (a brand tile)
 *   text     one calm paragraph under the content; `body` is trusted HTML (fields, lists) above it
 *   foot     trusted HTML of the buttons (`<button class="btn …">`); a `[data-close]` element closes with `false`, `[data-yes]` with `true`
 *   className size and own classes of the card: '' (400 px), 'medium' (520), 'wide' (760), 'free' (as wide as its content)
 *   layerClass extra classes on the dimmed layer; `form: true` makes the layer a <form> (Enter submits; attach `onsubmit` in onOpen)
 *   label    aria-label instead of the visible title; `role` 'dialog' (default) or 'alertdialog'
 *   closable false: no close button, no Escape (a step that must be answered); `start` is a selector for the first focus
 *   leave(layer) plays the dialog's own way out (a promise) instead of the fade; the layer is inert meanwhile and removed after it
 *   onYes(button) takes the click on [data-yes] instead of closing (confirmDialog's `run`)
 *   onOpen(layer, ctl) runs once the dialog is in the page (mount icons, wire fields); onClose(value) runs after it closed.
 * Returns { layer, card, close(value), closed } (`closed` resolves with the value the dialog was closed with).
 */
// WebKit (the Mac app) does not focus a button on click: remember the last pressed control, so a
// dialog opened from it can give the focus back there.
let lastPressed = null;
document.addEventListener('pointerdown', event => { if (!event.target.closest?.('.popover')) lastPressed = event.target.closest?.('button, a[href], [tabindex="0"]') || null; }, true); // a press in a menu leaves the menu's opener as the one to return to

// Settings and the right panel redraw whole pages when an answer arrives. A redraw between press and release takes the pressed
// button away and the browser sends no click at all: its unchanged copy in the same place gets it. Never for anything red, and
// not in the chat, where another card could have moved under the pointer.
const looks = button => {
  const { left, top } = button.getBoundingClientRect(), bare = button.cloneNode(false);
  bare.removeAttribute('tabindex'); // it travels with the focus and says nothing about whether this is the same button
  return { html: bare.outerHTML + button.textContent, left, top };
};
let heldPress = null;
document.addEventListener('pointerdown', event => {
  const button = event.isPrimary && event.button === 0 && event.target.closest?.('button');
  heldPress = button && !button.disabled && !button.matches('.danger') && button.closest('#settingsWindow, .right') ? { button, ...looks(button) } : null;
}, true);
document.addEventListener('pointercancel', () => { heldPress = null; }, true);
document.addEventListener('pointerup', event => {
  const held = heldPress;
  heldPress = null;
  if (!held || held.button.isConnected) return;
  const copy = document.elementFromPoint(event.clientX, event.clientY)?.closest('button');
  if (!copy || copy.disabled) return;
  const now = looks(copy);
  if (now.html !== held.html || Math.abs(now.left - held.left) > 2 || Math.abs(now.top - held.top) > 2) return;
  let clicked = false;
  const seen = () => { clicked = true; };
  copy.addEventListener('click', seen, { once: true, capture: true });
  setTimeout(() => { copy.removeEventListener('click', seen, true); if (!clicked && copy.isConnected && !copy.disabled) copy.click(); });
}, true);

// Buttons whose focus their dialog holds while they are off.
const lentFocus = new WeakSet();

/** A button that waits for the server: a ring takes the place of its words (CSS .btn.busy), the width stays, a second press does nothing. */
export function setBusy(button, on = true) {
  if (!button) return;
  const dialog = button.closest('[aria-modal="true"]'); // a dialog's card, the settings, the setup
  // A disabled button drops the focus to the page, where the dialog hears no Tab: the dialog holds it until the button is back.
  if (on && dialog && button === document.activeElement) {
    lentFocus.add(button);
    dialog.tabIndex = -1;
    dialog.focus({ preventScroll: true });
  }
  button.disabled = on;
  button.classList.toggle('busy', on);
  if (on) button.setAttribute('aria-busy', 'true'); else button.removeAttribute('aria-busy');
  // Only if the person has not gone on to something else meanwhile.
  if (!on && lentFocus.delete(button) && button.isConnected && [dialog, document.body].includes(document.activeElement)) button.focus({ preventScroll: true });
}

/** Work started by something that is no `.btn` (a row, a round button): a ring takes the place of its picture until `work` is over. */
export async function ringWhile(picture, work) {
  if (!picture) return work;
  const ring = Object.assign(document.createElement('span'), { className: 'loading-ring loading-ring-16' });
  ring.setAttribute('aria-hidden', 'true');
  picture.replaceWith(ring);
  try { return await work; } finally { ring.replaceWith(picture); }
}

/** THE X of the app (CSS .close): closes a dialog or panel, dismisses a notice, removes something. `on-card` = 28 px on a card, `small` = 22 px without its disc, for one line of text. */
export const closeButton = ({ label = t('Schließen', 'Close'), attrs = '', className = '', small = false } = {}) =>
  `<button type="button" class="close${small ? ' small' : ''}${className ? ` ${className}` : ''}"${attrs ? ` ${attrs}` : ''} aria-label="${esc(label)}">${svg('x', small ? 14 : 16)}</button>`;

export function modal({ title = '', text = '', body = '', foot = '', logo = '', className = '', layerClass = '', form = false, label = '', role = 'dialog', closable = true, outsideCloses = true, start = '', leave, onOpen, onClose, onYes } = {}) {
  const active = document.activeElement;
  // The pressed control, when focus only sits on something around it (body, the settings window).
  const previous = lastPressed?.isConnected && (!active || active === document.body || active.contains(lastPressed) || active.closest?.('.popover')) ? lastPressed : active;
  const id = ++dialogCounter;
  const layer = document.createElement(form ? 'form' : 'div');
  if (form) layer.noValidate = true;
  layer.className = `modal open ${layerClass}`.trim();
  layer.innerHTML = `<div class="${`dialog ${className}`.trim()}" role="${role}" aria-modal="true" ${label ? `aria-label="${esc(label)}"` : `aria-labelledby="dialog-titel-${id}"`}${text ? ` aria-describedby="dialog-text-${id}"` : ''}>
    <div class="dialog-header">${logo}<h2 id="dialog-titel-${id}" title="${esc(title)}">${esc(title)}</h2>${closable ? closeButton({ className: 'x', attrs: 'data-close' }) : ''}</div>
    ${body}${text ? `<p id="dialog-text-${id}">${esc(text)}</p>` : ''}
    ${foot ? `<div class="dialog-footer">${foot}</div>` : ''}
  </div>`;
  const card = layer.firstElementChild;
  let finish, isClosed = false, releaseTop = () => {};
  const closed = new Promise(resolve => { finish = resolve; });
  function close(value = false) {
    if (isClosed) return;
    isClosed = true;
    document.removeEventListener('keydown', escapeOutside);
    releaseTop();
    if (leave) {
      layer.classList.remove('open');
      layer.inert = true;
      Promise.resolve(leave(layer)).catch(() => {}).then(() => layer.remove());
    } else {
      fadeOut(layer);
      layer.remove();
    }
    restoreFocus(previous);
    onClose?.(value);
    finish(value);
  }
  let locked = false;
  /** A dialog that opened closable and now waits for something that cannot be taken back: no X, no Escape. */
  const lock = on => { locked = !!on; const x = card.querySelector('.dialog-header > .x'); if (x) x.hidden = locked; };
  const ctl = { layer, card, closed, close, lock };
  layer.addEventListener('click', event => {
    const button = event.target.closest('[data-close], [data-yes]');
    if (!button || !layer.contains(button)) return;
    if (onYes && button.hasAttribute('data-yes')) onYes(button); else close(button.hasAttribute('data-yes'));
  });
  const openedAt = performance.now();
  // The second click of a double click on the opener lands outside the new dialog: it must not close it.
  // A form with typed input asks first, so nothing typed is lost by a stray click or key.
  let dirty = false;
  // An error line goes as soon as the user changes a field, in every dialog: it only told what to fix before sending again.
  const hiddenErrors = new Set(card.querySelectorAll('.dialog-error[hidden]'));
  layer.addEventListener('input', () => {
    dirty = true;
    for (const error of card.querySelectorAll('.dialog-error')) {
      if (!error.textContent) continue;
      error.textContent = '';
      if (hiddenErrors.has(error)) error.hidden = true;
    }
  });
  layer.addEventListener('mousedown', event => {
    if (!outsideCloses || !closable || locked || event.target !== layer || performance.now() - openedAt <= 500) return;
    dismiss();
  });
  /** Closed by a click outside or by Escape, not by a button: a form with typed input asks first. */
  function dismiss() {
    // While it saves nothing is lost: the input is on its way, and a failure says so.
    if (!form || !dirty || card.querySelector('.dialog-footer [aria-busy="true"]')) { close(false); return; }
    confirmDialog({ title: t('Eingaben verwerfen?', 'Discard your input?'), text: t('Was du hier eingetragen hast, geht verloren.', 'What you entered here will be lost.'), confirm: t('Verwerfen', 'Discard'), cancel: t('Weiter bearbeiten', 'Keep editing'), danger: true })
      .then(discard => { if (discard) close(false); });
  }
  layer.addEventListener('keydown', event => {
    if (event.key === 'Escape' && closable && !locked) { event.preventDefault(); event.stopPropagation(); dismiss(); }
    else if (event.key === 'Tab') trapFocus(event, card);
  });
  // WebKit counts a field under the sticky title row or buttons as in view and leaves it there (scroll-padding is ignored
  // for that check): bring what takes the focus clear of them.
  if (!card.classList.contains('free')) card.addEventListener('focusin', ({ target }) => {
    if (target !== card && !target.closest('.dialog-header, .dialog-footer')) target.scrollIntoView({ block: 'nearest' });
  });
  // Focus can leave the dialog (a click on its plain background): Escape still closes the topmost one.
  function escapeOutside(event) {
    if (event.key !== 'Escape' || !closable || locked || layer.contains(event.target) || document.querySelector('.pop.open')) return;
    if ([...document.querySelectorAll('.modal.open')].at(-1) !== layer) return;
    event.preventDefault();
    dismiss();
  }
  document.addEventListener('keydown', escapeOutside);
  document.body.append(layer);
  releaseTop = keepTop(layer, card);
  onOpen?.(layer, ctl);
  startFocus(card, start)?.focus({ preventScroll: true });
  return ctl;
}

/**
 * A dialog opens centred, then keeps its top edge: content that changes (another kind of entry, an error line, a growing
 * text field) moves only the bottom edge, so the title and the choice the pointer is on never jump. At the bottom of the
 * window the card stops growing and scrolls its middle (header and buttons stay); only when much more is missing than a
 * short scroll (SCROLL_SLACK) does it move up, just as far as needed. It is centred again when the window changes size. Content that arrives by
 * itself before the person did anything in the dialog (a loading state that fills in) keeps it centred: nothing there is
 * under the pointer yet, and a pinned small loading card would push the real one to the bottom edge. Measured with
 * offsetTop and offsetHeight, so the opening scale (a transform) does not count. Returns the cleanup.
 */
/** How much taller than the room below its top a pinned dialog may get before it moves up instead of scrolling (px). */
const SCROLL_SLACK = 160;
function keepTop(layer, card) {
  if (card.classList.contains('free') || card.classList.contains('anchored')) return () => {};
  const pad = () => parseFloat(getComputedStyle(layer).paddingTop) || 0;
  let height = null, top = 0; // the size and top the card has as long as it is centred (first read once onOpen has filled it)
  let capToken = 0;
  const place = (inObserver = false) => {
    const space = layer.clientHeight - 2 * pad(); // the window, without the layer's margin
    const want = card.scrollHeight; // the whole content, also while the card scrolls it
    const slack = Math.min(SCROLL_SLACK, space * .2);
    // A little more than fits below the pinned top scrolls inside the card; much more moves the card up just as far as needed.
    const at = Math.max(0, Math.min(want - (space - card._top) <= slack ? card._top : space - want, space));
    card.style.marginTop = `${at}px`;
    const cap = `${space - at}px`; // never past the bottom edge of the window
    const token = ++capToken;
    if (card.style.maxHeight === cap) return;
    // Inside the observer a new size of the card itself would loop it ("ResizeObserver loop completed"): one frame later.
    if (inObserver) requestAnimationFrame(() => { if (token === capToken && card._top != null) card.style.maxHeight = cap; });
    else card.style.maxHeight = cap;
  };
  card._place = () => { if (card._top != null) place(); }; // after a change while pinned: the new content decides (a card that already
  // ends at the window's bottom does not change size, so the observer below would not see it)
  card._pinTop = () => { // before a change: from now on the top stays where it is
    if (card._top != null) return;
    card._top = card.offsetTop - pad();
    card.style.alignSelf = 'start';
    place();
  };
  let width = layer.clientWidth, layerHeight = layer.clientHeight, touched = false;
  const touch = () => { touched = true; };
  for (const type of ['pointerdown', 'keydown', 'input']) card.addEventListener(type, touch, true);
  const observer = new ResizeObserver(() => {
    if (layer.clientWidth !== width || layer.clientHeight !== layerHeight) { // the window changed: centre again
      width = layer.clientWidth; layerHeight = layer.clientHeight;
      card._top = null; card.style.alignSelf = ''; card.style.marginTop = ''; card.style.maxHeight = ''; capToken++;
      height = card.offsetHeight; top = card.offsetTop - pad();
      return;
    }
    const next = card.offsetHeight;
    if (height === null) { height = next; top = card.offsetTop - pad(); return; }
    if (Math.abs(next - height) < 1) { if (card._top == null) top = card.offsetTop - pad(); return; }
    if (!touched && card._top == null) { height = next; top = card.offsetTop - pad(); return; } // filled in by itself: stays centred
    height = next;
    if (card._top == null) { card._top = top; card.style.alignSelf = 'start'; } // the layout is already centred anew: pin the top it had
    place(true);
  });
  observer.observe(card);
  observer.observe(layer);
  return () => { observer.disconnect(); for (const type of ['pointerdown', 'keydown', 'input']) card.removeEventListener(type, touch, true); };
}

/**
 * Changes what a dialog shows (`change()` runs once, synchronously) and lets its bottom edge glide to the new height while the
 * top edge stays (keepTop). A second change in the middle of a glide starts from where the edge is drawn now. Without motion it
 * just changes. Use it for a switch between kinds or modes; a field that grows while typing needs no glide.
 */
export function glideHeight(card, change) {
  card._heightGlide?.cancel();
  const from = card.offsetHeight;
  card._pinTop?.();
  change();
  card._place?.();
  const to = card.offsetHeight;
  if (reducedMotion() || Math.abs(to - from) < 1) return;
  const glide = card.animate({ height: [`${from}px`, `${to}px`] }, { duration: ms(DURATION), easing: curve('orbit-ease-out') });
  card._heightGlide = glide;
  // While the card is shorter than what is in it, a scrollbar would flash for those few frames.
  card.classList.add('gliding');
  glide.finished.catch(() => {}).then(() => {
    if (card._heightGlide !== glide) return; // a newer glide has taken over
    card._heightGlide = null;
    card.classList.remove('gliding');
  });
}

/**
 * A list that is drawn anew says what changed: `const play = watchRows(…)` before, `play()` right after the new
 * drawing (same frame). Rows that stay glide to their new place and uncover a new one, or close over a removed one: both run on one
 * curve, so nothing ever overlaps. `root` is a function (the drawing may replace the element); `rows` is a selector, `key(el, index)` names a row. A row
 * inside another watched one only plays its own part of the way. A second change starts from where things are drawn now.
 * `height`: the root is a card of its own, and its bottom edge goes with its last row.
 */
export function watchRows(root, rows, key, { height = false } = {}) {
  const read = () => {
    const box = root(), at = box?.getBoundingClientRect();
    return new Map(box ? [...box.querySelectorAll(rows)].map((el, index) => { const rect = el.getBoundingClientRect(); return [String(key(el, index)), { el, rect, top: rect.top - at.top }]; }) : []);
  };
  const before = reducedMotion() ? null : read(), tall = height && before ? root()?.offsetHeight : 0;
  return () => {
    if (!before?.size) return;
    const after = read(), moved = new Map(), easing = curve('orbit-ease-out'), now = tall ? root()?.offsetHeight : 0;
    if (now && now !== tall) root().animate({ height: [`${tall}px`, `${now}px`] }, { duration: ms(220), easing });
    for (const [id, { el, top }] of after) {
      const parent = el.parentElement?.closest(rows), old = before.get(id);
      if (!old) {
        if (moved.get(parent) !== null) el.animate({ opacity: [0, 1], clipPath: ['inset(0 0 100% 0)', 'inset(0)'] }, { duration: ms(220), easing });
        moved.set(el, null); // what stands inside a new row comes with it
        continue;
      }
      const way = old.top - top;
      moved.set(el, way);
      const own = way - (moved.get(parent) || 0);
      if (Math.abs(own) >= 1) el.animate({ translate: [`0 ${own}px`, '0 0'] }, { duration: ms(220), easing });
    }
    const gone = new Set();
    for (const [id, { el, rect }] of before) {
      if (after.has(id)) continue;
      gone.add(el);
      if (!rect.height || gone.has(el.parentElement?.closest(rows))) continue; // it leaves with the group around it
      const copy = el.cloneNode(true);
      copy.querySelectorAll('[id]').forEach(child => child.removeAttribute('id')); copy.removeAttribute('id');
      copy.setAttribute('aria-hidden', 'true'); copy.setAttribute('inert', '');
      Object.assign(copy.style, { position: 'fixed', zIndex: '1', left: '0', top: '0', width: `${rect.width}px`, height: `${rect.height}px`, margin: '0', boxSizing: 'border-box', pointerEvents: 'none' });
      (root() || document.body).append(copy); // inside, so the same styles apply
      const zero = copy.getBoundingClientRect(); // in a dialog `fixed` counts from the dialog, not from the window
      Object.assign(copy.style, { left: `${rect.left - zero.left}px`, top: `${rect.top - zero.top}px` });
      const drop = () => copy.remove();
      copy.animate({ opacity: [1, 0], clipPath: ['inset(0)', 'inset(0 0 100% 0)'] }, { duration: ms(220), easing, fill: 'forwards' }).finished.then(drop, drop);
    }
  };
}

/** A question with two buttons (Figma 03_13a). A danger dialog starts on "Abbrechen", so a stray Enter cancels instead of deleting.
 *  Resolves true (confirmed) or false. `run` does the work that was confirmed: the dialog stays with a ring in the pressed button until
 *  the server has answered, so a slow one never looks as if nothing happened. The X only hides it (the work goes on); an error of `run`
 *  closes the dialog and rejects. */
export function confirmDialog({ title, text = '', body = '', confirm = t('Bestätigen', 'Confirm'), cancel = t('Abbrechen', 'Cancel'), danger = false, className = '', layerClass = '', onOpen, run } = {}) {
  return new Promise((resolve, reject) => {
    let work = null;
    const ctl = modal({
      title, text, body, className, layerClass, role: 'alertdialog', onOpen,
      start: danger ? '.dialog-footer [data-close]' : '[data-yes]',
      foot: `<button type="button" class="btn quiet" data-close>${esc(cancel)}</button><button type="button" class="btn ${danger ? 'danger' : 'primary'}" data-yes>${esc(confirm)}</button>`,
      onClose: value => { if (!work) resolve(value); },
      onYes: run && (button => {
        if (work) return;
        setBusy(button);
        ctl.card.querySelector('.dialog-footer [data-close]').disabled = true;
        ctl.card.tabIndex = -1;
        ctl.card.focus({ preventScroll: true }); // both buttons are off now: the keyboard stays in the dialog
        work = Promise.resolve().then(run);
        work.then(() => { ctl.close(true); resolve(true); }, error => { ctl.close(false); reject(error); });
      }),
    });
  });
}

// The second click of a double click opens no second browser window, also when the first one redrew the link under it.
document.addEventListener('click', event => { if (event.detail > 1 && event.target.closest?.('a[target="_blank"]')) event.preventDefault(); }, true);

/** One motion for every <details>: the content fades and slides in on open, out on close (the browser opens and closes it at once). */
document.addEventListener('click', event => {
  const summary = event.target.closest?.('details > summary');
  const details = summary?.parentElement;
  if (!details || reducedMotion()) return;
  event.preventDefault();
  const content = [...details.children].filter(child => child !== summary);
  const options = { duration: ms(DURATION * .8), easing: curve('orbit-ease-out') };
  const running = details._reveal;
  details._reveal = null;
  running?.forEach(animation => animation.cancel());
  if (!details.open || running?.closing) { // open (or a closing that is taken back)
    details.open = true;
    details._reveal = content.map(child => child.animate({ opacity: [0, 1], transform: ['translateY(-6px)', 'none'] }, options));
    return;
  }
  const out = content.map(child => child.animate({ opacity: [1, 0], transform: ['none', 'translateY(-6px)'] }, { ...options, duration: ms(150), fill: 'forwards' }));
  out.closing = true;
  details._reveal = out;
  const finish = () => { if (details._reveal !== out) return; details._reveal = null; out.forEach(animation => animation.cancel()); details.open = false; };
  Promise.all(out.map(animation => animation.finished)).then(finish, () => {});
});

export const DURATION = 280;

/** Motion scale from tokens.css (--orbit-tempo: 1 normal, 0 reduced, larger = slow motion). ms(220) = 220 ms at normal speed. */
export const ms = base => { const t = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--orbit-tempo')); return base * (Number.isNaN(t) ? 1 : t); };

/** This key belongs to an input method (Japanese, Chinese …): Enter picks a suggestion there and must not send. WebKit ends the
 *  composition before the key event, so only the key code 229 tells there. */
export const composing = event => event.isComposing || event.keyCode === 229;

/** A CSS motion token as a string (an easing curve, e.g. 'orbit-ease'), so script and stylesheet share one set. */
export const curve = name => getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim() || 'ease'; // 'ease' when the token is not loaded (an empty easing is an error)

/** Fades a menu, dialog or layer out. Call it right before it is closed or removed: a clone plays the exit,
 *  so no state is held back and the real element can close or reopen at once. */
export function fadeOut(element) {
  if (!element?.isConnected || reducedMotion()) return;
  const rect = element.getBoundingClientRect();
  if (!rect.width && !rect.height) return;
  const ghost = element.cloneNode(true);
  ghost.removeAttribute('id'); ghost.querySelectorAll('[id]').forEach(child => child.removeAttribute('id'));
  // cloneNode keeps only the starting values of fields; show what was typed while the ghost fades.
  const real = element.matches('input, textarea, select') ? [element] : [...element.querySelectorAll('input, textarea, select')];
  const copies = ghost.matches('input, textarea, select') ? [ghost] : [...ghost.querySelectorAll('input, textarea, select')];
  real.forEach((field, index) => { if (!copies[index]) return; copies[index].value = field.value; copies[index].checked = field.checked; });
  // A copied frame would load its page once more, a game would start again unseen.
  for (const frame of ghost.querySelectorAll('iframe')) { frame.removeAttribute('src'); frame.style.visibility = 'hidden'; }
  ghost.setAttribute('aria-hidden', 'true'); ghost.setAttribute('inert', '');
  ghost.style.animation = 'none'; ghost.style.pointerEvents = 'none';
  const dialog = ghost.matches('.dialog') ? ghost : ghost.querySelector('.dialog');
  if (dialog) dialog.style.animation = 'none';
  document.body.append(ghost);
  // The copy would play every entrance inside it once more, from invisible: it starts at their end.
  for (const entrance of ghost.getAnimations({ subtree: true })) if (Number.isFinite(entrance.effect?.getComputedTiming().endTime)) entrance.finish();
  const options = { duration: ms(ghost.matches('.pop') ? 80 : 150), easing: ghost.matches('.pop') ? 'ease' : curve('orbit-ease'), fill: 'forwards' };
  const done = ghost.animate({ opacity: [1, 0] }, options);
  if (dialog) dialog.animate({ transform: ['none', 'scale(.97)'] }, options);
  done.finished.then(() => ghost.remove(), () => ghost.remove());
}

/**
 * Changes the window layout (sidebar or details panel opens, closes, changes size) and glides to it WITHOUT animating a
 * layout property of the chat: `aenderung()` runs once and the grid jumps to its final columns; then
 *   - the content of .main (header pill, messages, composer) and the right panel play their move as `translate`
 *     (compositor only; the text is laid out once, at its final width),
 *   - the sidebar card grows or shrinks by its own width (its content stays pinned at the target width, `sb-anim`),
 *     which relayouts only the small sidebar, never the chat.
 * Without motion (a keyboard shortcut, reduced motion, narrow window where the sidebar is an overlay) it just runs `aenderung()`. Returns whether it glided.
 */
export function layoutGlide(change) {
  const side = $('.side'), main = $('.main'), right = $('.right');
  const children = () => [...(main?.children ?? []), $('.panel-resize')].filter(Boolean);
  // A shortcut (⌘B) is used too often to wait for: the layout jumps, and a glide still running stops with it. Read
  // from the event in hand: isKeyboardModality() (popover.js) leaves out keys held with ⌘ or Ctrl on purpose.
  const typed = window.event?.type === 'keydown';
  if (!side || !main || typed || reducedMotion() || getComputedStyle(side).position === 'fixed') {
    side?._glide?.cancel();
    for (const element of main ? [...children(), right].filter(Boolean) : []) { element._glide?.cancel(); element._glide = null; }
    document.body.classList.remove('sb-anim');
    change();
    return false;
  }
  const middle = rect => rect.left + rect.width / 2;
  const before = { side: side.getBoundingClientRect(), main: main.getBoundingClientRect(), right: right?.getBoundingClientRect() };
  // What every element is still shifted by from a move that has not finished (a second toggle in the middle of the first).
  const offset = element => parseFloat(getComputedStyle(element).translate) || 0;
  const alt = new Map([...children(), right].filter(Boolean).map(element => [element, offset(element)]));
  side._glide?.cancel();
  document.body.classList.remove('sb-anim');
  change();
  const to = { side: side.getBoundingClientRect(), main: main.getBoundingClientRect(), right: right?.getBoundingClientRect() };
  const options = { duration: ms(DURATION), easing: curve('orbit-ease-leiste') };
  const shift = (element, dx) => {
    const start = dx + (alt.get(element) || 0);
    element._glide?.cancel(); // only our own earlier glide, never the element's other animations
    element._glide = Math.abs(start) >= .5 ? element.animate({ translate: [`${start}px 0`, '0 0'] }, options) : null;
  };
  const dxMain = middle(before.main) - middle(to.main);
  for (const element of children()) {
    if (element.matches('.panel-resize')) shift(element, right ? before.right.left - to.right.left : 0);
    else shift(element, dxMain);
  }
  if (right) shift(right, before.right.left - to.right.left);
  if (Math.abs(before.side.width - to.side.width) >= .5) {
    document.body.style.setProperty('--sb-target', `${to.side.width}px`);
    document.body.classList.add('sb-anim');
    side._glide = side.animate({ width: [`${before.side.width}px`, `${to.side.width}px`] }, options);
    side._glide.finished.then(() => document.body.classList.remove('sb-anim'), () => {});
  }
  return true;
}

const lessMotion = matchMedia('(prefers-reduced-motion: reduce)'); // one list for all calls, see core/orbi.js
export function reducedMotion() {
  const mode = document.documentElement.dataset.motion;
  return mode === 'reduce' || (mode !== 'allow' && lessMotion.matches);
}

export function measure(root) {
  const positions = new Map();
  root.querySelectorAll('[data-flip]').forEach(element => positions.set(element.dataset.flip, element.getBoundingClientRect()));
  return positions;
}

export function flyTo(root, previous, text = false, { skip, spring } = {}) {
  if (reducedMotion()) return;
  const elements = [...root.querySelectorAll('[data-flip]')];
  elements.forEach(element => element.getAnimations?.().forEach(animation => animation.cancel()));
  for (const element of elements) {
    const id = element.dataset.flip;
    if (skip?.has(id)) continue; // its own entrance
    const old = previous.get(id);
    if (!old) {
      element.animate?.({ opacity: [0, 1] }, { duration: ms(DURATION * .8), delay: ms(80), easing: curve('orbit-ease-out'), fill: 'backwards' });
      continue;
    }
    const current = element.getBoundingClientRect();
    const dx = id === 'chat' ? old.left + old.width / 2 - (current.left + current.width / 2) : old.left - current.left;
    const dy = old.top - current.top;
    const scale = element.hasAttribute('data-flip-scale') && current.width > 0 && current.height > 0;
    const sx = scale ? old.width / current.width : 1, sy = scale ? old.height / current.height : 1;
    if (Math.abs(dx) < .5 && Math.abs(dy) < .5 && Math.abs(sx - 1) < .005 && Math.abs(sy - 1) < .005) continue;
    // What was let go of by hand has momentum: it settles on a spring, over its neighbours.
    const thrown = id === spring;
    element.animate?.([
      { transform: `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})`, ...(thrown ? { zIndex: 2 } : {}) },
      { transform: 'none', ...(thrown ? { zIndex: 2 } : {}) },
    ], { duration: ms(DURATION), easing: curve(thrown ? 'orbit-ease-spring' : 'orbit-ease-out') });
  }
  if (text) root.querySelectorAll('[data-flip-text]').forEach(element => element.animate?.(
    { opacity: [0, 1] }, { duration: ms(220), delay: ms(90), easing: curve('orbit-ease-out'), fill: 'backwards' },
  ));
}

export function ghost(old, root) {
  const rect = old.getBoundingClientRect(), rootRect = root.getBoundingClientRect();
  const ghost = old.cloneNode(true);
  ghost.querySelectorAll('[data-flip], [data-grip]').forEach(element => { element.style.visibility = 'hidden'; });
  ghost.setAttribute('aria-hidden', 'true');
  ghost.setAttribute('inert', '');
  Object.assign(ghost.style, {
    position: 'absolute', left: `${rect.left - rootRect.left}px`, top: `${rect.top - rootRect.top}px`,
    width: `${rect.width}px`, height: `${rect.height}px`, margin: '0', pointerEvents: 'none', zIndex: '3',
  });
  return ghost;
}

export function ghostFadeOut(ghost, root) {
  root.appendChild(ghost);
  const animation = ghost.animate?.({ opacity: [1, 0] }, { duration: ms(150), easing: curve('orbit-ease'), fill: 'forwards' });
  if (animation) animation.finished.then(() => ghost.remove(), () => ghost.remove());
  else ghost.remove();
}

/** A card the server replaced by a newer one for the same thing is never shown. */
export const isReplacedCard = message => ['draft', 'secureForm', 'connect'].includes(message?.card?.kind) && message.card.status === 'replaced';

// ---------------------------------------------------------------- what is wider than its place shows it

/** Boxes that scroll sideways. A table also gets an arrow: its columns can end right at the edge, so that a fade alone says nothing. */
const SIDEWAYS = '.blk-table, .code-block__code, [data-slot="markdown-table"], .markdown__diagram, .markdown__math-block';
const WITH_ARROWS = '.blk-table, [data-slot="markdown-table"]';
/** Sets has-before / has-after (blocks.css fades that side) and shows the arrow to it. */
function markEdges(box) {
  const rest = box.scrollWidth - box.clientWidth, sides = { before: box.scrollLeft, after: rest - box.scrollLeft };
  if (rest >= 8 && !box._arrows && box.matches(WITH_ARROWS)) {
    box._arrows = [-1, 1].map(way => {
      const arrow = document.createElement('button');
      Object.assign(arrow, { type: 'button', className: `mv-round prod-go scroll-go${way > 0 ? ' prod-go--next' : ''}`, tabIndex: -1, hidden: true, innerHTML: svg(way > 0 ? 'chevr' : 'chevl', 15) });
      arrow.setAttribute('aria-hidden', 'true'); // the box itself takes the focus and the arrow keys
      arrow.addEventListener('click', () => box.scrollBy({ left: way * box.clientWidth * .7, behavior: reducedMotion() ? 'auto' : 'smooth' }));
      box.before(arrow);
      return arrow;
    });
  }
  for (const [index, side] of ['before', 'after'].entries()) {
    box.classList.toggle(`has-${side}`, sides[side] > 1); // more than rounding: one hidden letter counts
    if (box._arrows) box._arrows[index].hidden = sides[side] < 8;
  }
}
const edgeSizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(entries => {
  for (const box of new Set(entries.map(entry => entry.target.closest(SIDEWAYS)))) if (box?.isConnected) markEdges(box);
});
function watchEdges(root) {
  for (const box of [...(root.matches(SIDEWAYS) ? [root] : []), ...root.querySelectorAll(SIDEWAYS)]) {
    edgeSizes?.observe(box);
    if (box.firstElementChild) edgeSizes?.observe(box.firstElementChild);
  }
}
// Answers are drawn in many places (chat, preview, settings, a pair's page): one watcher finds the boxes in all of them.
new MutationObserver(records => {
  for (const record of records) for (const node of record.addedNodes) if (node.nodeType === 1 && node.isConnected && !(node instanceof SVGElement)) watchEdges(node);
}).observe(document.documentElement, { subtree: true, childList: true });
document.addEventListener('scroll', event => { if (event.target.matches?.(SIDEWAYS)) markEdges(event.target); }, { capture: true, passive: true });
watchEdges(document.documentElement);
