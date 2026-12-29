// Skills: the skill editor dialog (Figma 03_16-03_18) and delete. The list itself is the page "Skills"
// in the settings (settings.js). Opened from there, from "Neu → Skill" and from search.
import { api, showFailure, toast } from './core/app.js';
import { confirmDialog, germanError, modal, setBusy } from './core/ui.js';
import { t } from './core/i18n.js';

let skillCtl = null, opening = 0;

/** People see the name as they typed it (`title`). Skills without one are stored as "wochenplan-erstellen" and read "Wochenplan erstellen". */
export const skillTitle = skill => {
  if (skill?.title) return skill.title;
  const text = String(skill?.name ?? skill ?? '').replace(/-+/g, ' ').trim();
  return text ? text[0].toUpperCase() + text.slice(1) : '';
};
const slug = title => String(title || '').trim().toLowerCase()
  .replace(/ä/g, 'ae').replace(/ö/g, 'oe').replace(/ü/g, 'ue').replace(/ß/g, 'ss')
  .normalize('NFKD').replace(/[̀-ͯ]/g, '').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40);
const changed = () => window.dispatchEvent(new CustomEvent('orbit:skills-changed'));

export async function openSkillEditor(name = null) {
  skillCtl?.close(false);
  const call = ++opening; // a double click: only the last call opens an editor
  let skill = null;
  try { skill = name ? await api(`skills/${encodeURIComponent(name)}`, 'GET', undefined, true) : null; }
  catch (error) { if (call === opening) toast(germanError(error), true); return; }
  if (call !== opening) return;
  const editingSkill = skill?.name || null;
  skillCtl = modal({
    title: skill ? t('Skill bearbeiten', 'Edit skill') : t('Skill hinzufügen', 'Add skill'), form: true, className: 'medium skill-dialog', start: '#skillName',
    body: `<label class="fld"><span>${t('Name', 'Name')}</span><input class="field" id="skillName" maxlength="60" autocomplete="off" placeholder="${t('Zum Beispiel: Wochenbericht schreiben', 'For example: Write a weekly report')}"></label>
    <label class="fld"><span>${t('Beschreibung', 'Description')}</span><input class="field" id="skillDescription" maxlength="300" autocomplete="off" placeholder="${t('Wofür ist dieser Skill gut?', 'What is this skill good for?')}"></label>
    <label class="fld"><span>${t('Inhalt', 'Content')}</span><textarea class="field skill-code" id="skillBody" maxlength="100000" spellcheck="false" placeholder="${t('Schreibe auf, wie deine Orbis dabei vorgehen sollen.', 'Write down how your Orbis should go about it.')}"></textarea></label>
    <p class="dialog-error" id="skillError" role="alert"></p>`,
    foot: `${skill ? `<button type="button" class="btn danger" id="skillDelete">${t('Skill löschen', 'Delete skill')}</button><span class="skill-slot"></span>` : ''}<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button class="btn primary" type="submit" id="skillSave">${skill ? t('Speichern', 'Save') : t('Hinzufügen', 'Add')}</button>`,
    onClose: () => { skillCtl = null; },
    onOpen: (layer, ctl) => {
      layer.id = 'skillEditor';
      const $ = selector => layer.querySelector(selector);
      $('#skillName').value = skill ? skillTitle(skill) : '';
      $('#skillDescription').value = skill?.description || '';
      $('#skillBody').value = skill?.body || '';
      $('#skillDelete')?.addEventListener('click', () => deleteSkill(skill));
      let stored = null; // the new short name that is on the server already
      layer.onsubmit = async event => {
        event.preventDefault();
        const title = $('#skillName').value.trim();
        // An unchanged name keeps the short name, also one that came from botctl or a lesson.
        const slugged = skill && title === skillTitle(skill) ? editingSkill : slug(title), description = $('#skillDescription').value.trim(), body = $('#skillBody').value;
        const error = !title ? t('Gib dem Skill einen Namen.', 'Give the skill a name.') : !slugged ? t('Der Name braucht mindestens einen Buchstaben oder eine Zahl.', 'The name needs at least one letter or number.') : !description ? t('Beschreibe kurz, wofür der Skill gut ist.', 'Briefly describe what the skill is for.') : !body.trim() ? t('Schreib auf, was die Orbis tun sollen.', 'Write down what the Orbis should do.') : '';
        $('#skillError').textContent = error;
        if (error) return;
        setBusy($('#skillSave'));
        try {
          if (slugged !== editingSkill && slugged !== stored && (await api('skills', 'GET', undefined, true)).some(entry => entry.name === slugged)) { showFailure($('#skillError'), t('Einen Skill mit diesem Namen gibt es schon.', 'A skill with this name already exists.')); setBusy($('#skillSave'), false); return; }
          await api('skills', 'POST', { name: slugged, title, description, body }, true);
          // A new name is a new skill; the old one goes away. When that fails, sending again finds its own new skill, not a foreign one.
          stored = slugged;
          if (editingSkill && editingSkill !== slugged) await api(`skills/${encodeURIComponent(editingSkill)}`, 'DELETE', undefined, true).catch(error => { if (error.status !== 404) throw error; });
          ctl.close(true);
          toast(editingSkill ? t('Skill gespeichert', 'Skill saved') : t('Skill für alle Orbis hinzugefügt', 'Skill added for all Orbis'));
          changed();
        } catch (failure) { showFailure($('#skillError'), germanError(failure)); setBusy($('#skillSave'), false); }
      };
    },
  });
}

/** Figma 03_18. */
async function deleteSkill(skill) {
  const name = skill?.name;
  if (!name) return;
  try {
    if (!await confirmDialog({ run: () => api(`skills/${encodeURIComponent(name)}`, 'DELETE', undefined, true), title: t(`Skill „${skillTitle(skill)}“ löschen?`, `Delete skill “${skillTitle(skill)}”?`), text: t('Der Skill wird für alle Orbis entfernt. Das lässt sich nicht rückgängig machen.', 'The skill is removed for all Orbis. This cannot be undone.'), confirm: t('Löschen', 'Delete'), danger: true })) return;
    skillCtl?.close(true);
    toast(t('Skill gelöscht', 'Skill deleted'));
    changed();
  } catch (error) { toast(germanError(error), true); }
}

window.addEventListener('orbit:new', event => {
  if (event.detail?.kind !== 'skill') return;
  event.preventDefault();
  openSkillEditor();
});
