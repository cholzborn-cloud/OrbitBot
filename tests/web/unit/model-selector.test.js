import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { createModelSelector, modelSelectorTriggerHtml, resolveEffort } from '../../../crates/server/assets/core/model-selector.js';
import { closeAllPopovers } from '../../../crates/server/assets/core/popover.js';

const key = (target, k, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init }));
const LEVELS = [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }, { id: 'max', label: 'Max', tone: 'max', description: 'Uses your limit faster.' }, { id: 'ultra', label: 'Ultra', tone: 'ultra', description: 'Ultra uses your limit fastest.' }];
const MODELS = [
  { id: 'opus', name: 'Claude Opus 5.5', shortName: 'Opus 5.5', provider: 'Anthropic', badge: 'New', intelligence: 5, speed: 3, contextWindow: 1_000_000, efforts: LEVELS, defaultEffort: 'high' },
  { id: 'sonnet', name: 'Claude Sonnet 5.5', shortName: 'Sonnet 5.5', provider: 'Anthropic', efforts: LEVELS.slice(0, 2), defaultEffort: 'low' },
  { id: 'off', name: 'Old Model', provider: 'OpenAI', isDisabled: true },
  { id: 'gpt', name: 'GPT-6.2 Astra', shortName: 'GPT-6.2', provider: 'OpenAI' },
];
const live = () => document.querySelector('.model-selector__popover:not([data-static]):not([data-exiting])');
const mount = options => { const s = createModelSelector({ models: MODELS, ...options }); document.body.append(s.el); return s; };
beforeAll(() => { document.documentElement.dataset.motion = 'reduce'; });
afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; });

describe('model selector trigger', () => {
  it('shows logo, short name and chevron, and names the model', () => {
    const box = document.createElement('div');
    box.innerHTML = modelSelectorTriggerHtml(MODELS[0], { size: 'sm', labels: { trigger: 'Model' } });
    const button = box.firstElementChild;
    expect(button.getAttribute('aria-label')).toBe('Model, Claude Opus 5.5');
    expect(button.getAttribute('aria-haspopup')).toBe('listbox');
    expect(button.querySelector('.model-selector__trigger-name').textContent).toBe('Opus 5.5');
    expect(button.classList.contains('button--sm')).toBe(true);
  });
  it('resolves a level the model lacks to its default', () => {
    expect(resolveEffort(MODELS[1], 'ultra')).toBe('low');
    expect(resolveEffort(MODELS[0], 'max')).toBe('max');
    expect(resolveEffort(MODELS[3], 'max')).toBe(null);
  });
});

describe('model selector popover', () => {
  it('opens grouped rows, picks a model, closes and updates the trigger', () => {
    const onChange = vi.fn();
    const s = mount({ defaultValue: 'opus', onChange, labels: { trigger: 'Model' } });
    s.trigger.click();
    const pop = live();
    expect(s.trigger.getAttribute('aria-expanded')).toBe('true');
    expect([...pop.querySelectorAll('.model-selector__group-title')].map(n => n.textContent)).toEqual(['Anthropic', 'OpenAI']);
    expect(pop.querySelector('[data-key="opus"]').getAttribute('aria-selected')).toBe('true');
    expect(pop.querySelector('[data-key="opus"] .chip').textContent).toBe('New');
    expect(pop.querySelector('[data-key="opus"] .model-selector__item-description').textContent.toLowerCase()).toContain('1 million');
    pop.querySelector('[data-key="gpt"]').click();
    expect(onChange).toHaveBeenCalledWith('gpt', expect.objectContaining({ id: 'gpt' }));
    expect(s.isOpen()).toBe(false);
    expect(s.trigger.getAttribute('aria-label')).toBe('Model, GPT-6.2 Astra');
    expect(s.trigger.querySelector('.model-selector__trigger-name').textContent).toBe('GPT-6.2');
  });

  it('opens from the keyboard on the selected row, skips disabled rows, Escape returns focus', () => {
    const onChange = vi.fn();
    const s = mount({ defaultValue: 'sonnet', onChange });
    s.trigger.focus();
    key(s.trigger, 'ArrowDown');
    expect(document.activeElement.dataset.key).toBe('sonnet');
    key(document.activeElement, 'ArrowDown');
    expect(document.activeElement.dataset.key).toBe('gpt');
    key(document.activeElement, 'Escape');
    expect(s.isOpen()).toBe(false);
    expect(document.activeElement).toBe(s.trigger);
    expect(onChange).not.toHaveBeenCalled();
  });

  it('falls back to the default level and restores the user level when switching back', () => {
    const onEffortChange = vi.fn();
    const s = mount({ defaultValue: 'opus', defaultEffort: 'max', onEffortChange });
    s.trigger.click();
    live().querySelector('[data-key="sonnet"]').click();
    expect(onEffortChange).toHaveBeenLastCalledWith('low', expect.objectContaining({ id: 'sonnet' }));
    s.trigger.click();
    live().querySelector('[data-key="opus"]').click();
    expect(s.effort).toBe('max');
  });

  it('steps the effort slider with the keyboard and shows the tone and hint', () => {
    const onEffortChange = vi.fn();
    const s = mount({ defaultValue: 'opus', onEffortChange });
    s.trigger.click();
    const section = live().querySelector('.model-selector__effort');
    const thumb = section.querySelector('[role="slider"]');
    expect(thumb.getAttribute('aria-valuenow')).toBe('1');
    expect(section.querySelector('.model-selector__effort-hint').dataset.empty).toBe('true');
    key(thumb, 'ArrowRight');
    expect(onEffortChange).toHaveBeenLastCalledWith('max', expect.anything());
    expect(section.dataset.tone).toBe('max');
    expect(thumb.getAttribute('aria-valuetext')).toBe('Max, Uses your limit faster.');
    expect(section.querySelector('[data-active]').textContent).toBe('Uses your limit faster.');
    key(thumb, 'End');
    expect(section.dataset.tone).toBe('ultra');
    expect(thumb.getAttribute('aria-valuetext')).toBe('Ultra uses your limit fastest.');
    expect(section.querySelectorAll('.slider__step[data-filled]')).toHaveLength(4);
    key(thumb, 'Home');
    expect(s.effort).toBe('low');
    expect(section.hasAttribute('data-tone')).toBe(false);
  });

  it('hides the slider for a model with fewer than two levels', () => {
    const s = mount({ defaultValue: 'gpt' });
    s.trigger.click();
    expect(live().querySelector('.model-selector__effort')).toBeNull();
  });

  it('searches model and provider names, keeps focus in the field, shows the empty state', () => {
    const onChange = vi.fn();
    const s = mount({ defaultValue: 'opus', search: true, onChange });
    s.trigger.click();
    const input = live().querySelector('input[type="search"]');
    expect(document.activeElement).toBe(input);
    input.value = 'openai';
    input.dispatchEvent(new Event('input'));
    expect([...live().querySelectorAll('.model-selector__item')].map(r => r.dataset.key)).toEqual(['off', 'gpt']);
    key(input, 'ArrowDown');
    expect(document.activeElement).toBe(input);
    expect(input.getAttribute('aria-activedescendant')).toBe(live().querySelector('[data-key="gpt"]').id);
    input.value = 'llama';
    input.dispatchEvent(new Event('input'));
    expect(live().querySelector('.model-selector__empty-title').textContent).toContain('llama');
    expect(live().querySelector('.model-selector__search-status').textContent).toContain('llama');
    input.value = 'son';
    input.dispatchEvent(new Event('input'));
    key(input, 'Enter');
    expect(onChange).toHaveBeenCalledWith('sonnet', expect.anything());
  });

  it('shows the detail card for a keyboard-focused row', () => {
    const s = mount({ defaultValue: 'sonnet' });
    s.trigger.focus();
    key(s.trigger, 'ArrowDown');
    key(document.activeElement, 'ArrowUp');
    const card = live().querySelector('.model-selector__detail');
    expect(card.hasAttribute('data-visible')).toBe(true);
    expect(card.querySelector('.model-selector__detail-name').textContent).toBe('Claude Opus 5.5');
    expect(card.querySelectorAll('.model-selector__detail-dot[data-filled]')).toHaveLength(8);
    expect(card.getAttribute('aria-hidden')).toBe('true');
  });

  it('renders loading, error, item meta, folded groups and updates models', () => {
    const s = createModelSelector({ models: MODELS, inline: true, loading: true, itemMeta: m => `$${m.id.length}`, foldable: ['OpenAI'] });
    document.body.append(s.el);
    expect(s.el.querySelector('.model-selector__empty[data-loading]')).not.toBeNull();
    s.setLoading(false);
    expect(s.el.querySelector('[data-key="opus"] .model-selector__item-meta').textContent).toBe('$4');
    const fold = s.el.querySelector('[data-fold="OpenAI"]');
    expect(fold.getAttribute('aria-expanded')).toBe('false');
    expect(s.el.querySelector('[data-key="gpt"]').hidden).toBe(true);
    fold.click();
    expect(s.el.querySelector('[data-key="gpt"]').hidden).toBe(false);
    s.setError('Nope');
    expect(s.el.querySelector('.model-selector__empty-title').textContent).toBe('Nope');
    s.setError(null);
    s.setModels(MODELS.slice(0, 1));
    expect(s.el.querySelectorAll('.model-selector__item')).toHaveLength(1);
  });

  it('opens from an existing app button without touching its content', () => {
    const button = document.createElement('button');
    button.id = 'chatModel';
    button.textContent = 'Opus';
    document.body.append(button);
    const s = createModelSelector({ models: MODELS, trigger: button, defaultValue: 'opus' });
    button.click();
    expect(live()).not.toBeNull();
    expect(button.textContent).toBe('Opus');
    expect(button.getAttribute('aria-expanded')).toBe('true');
    s.destroy();
    expect(document.body.contains(button)).toBe(true);
  });

  it('does not open while disabled', () => {
    const s = mount({ disabled: true });
    s.open();
    expect(live()).toBeNull();
    expect(s.el.dataset.disabled).toBe('true');
  });
});
