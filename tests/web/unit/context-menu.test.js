import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { closeMenuAt, contextMenuHtml, createContextMenu, moveMenuAnchor, openContextMenu, openMenuAnchor } from '../../../crates/server/assets/core/context-menu.js';
import { closeAllPopovers } from '../../../crates/server/assets/core/popover.js';

const key = (target, k, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init }));
const rightClick = (el, x = 20, y = 20) => el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x, clientY: y }));
const pop = () => [...document.querySelectorAll('.context-menu__popover')].filter(p => !p.dataset.exiting);
const ITEMS = [
  { id: 'copy', label: 'Copy', icon: 'copy', shortcut: '⌘C' },
  { id: 'share', label: 'Share', items: [{ id: 'mail', label: 'Mail' }, { id: 'chat', label: 'Chat' }] },
  { type: 'separator' },
  { id: 'off', label: 'Disabled', disabled: true },
  { id: 'delete', label: 'Delete', danger: true },
];
beforeAll(() => {
  document.documentElement.dataset.motion = 'reduce';
  const style = document.createElement('style');
  style.textContent = '.popover{position:fixed;width:220px}';
  document.head.append(style);
});
afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; });

describe('context menu markup', () => {
  it('renders menu roles, sections, separators, shortcuts and selection', () => {
    const box = document.createElement('div');
    box.innerHTML = contextMenuHtml([{ type: 'section', title: 'View', selectionMode: 'single', items: [{ id: 'a', label: 'A', selected: true }, { id: 'b', label: 'B' }] }, { type: 'separator' }, ...ITEMS]);
    const menu = box.firstElementChild;
    expect(menu.getAttribute('role')).toBe('menu');
    expect(menu.querySelector('[role="group"]').getAttribute('aria-labelledby')).toBeTruthy();
    expect([...menu.querySelectorAll('[role="menuitemradio"]')].map(r => r.getAttribute('aria-checked'))).toEqual(['true', 'false']);
    expect(menu.querySelectorAll('.context-menu__separator[role="separator"]')).toHaveLength(2);
    expect(menu.querySelector('[data-key="copy"] kbd').textContent).toBe('⌘C');
    expect(menu.querySelector('[data-key="share"]').getAttribute('aria-haspopup')).toBe('menu');
    expect(menu.querySelector('[data-key="off"]').dataset.disabled).toBe('true');
    expect(menu.querySelector('[data-key="delete"]').classList.contains('menu-item--danger')).toBe(true);
  });
  it('shows a second line, a badge and the current value of a row, and keeps the description as its tooltip', () => {
    const box = document.createElement('div');
    box.innerHTML = contextMenuHtml([{ id: 'm', label: 'Mode', detail: 'What <it> does', badge: 'Default', description: 'Tip' }, { id: 's', label: 'More', value: 'Auto', items: [{ id: 'x', label: 'X' }] }]);
    const [first, second] = box.querySelectorAll('.menu-item');
    expect(first.querySelector('[data-slot="description"]').textContent).toBe('What <it> does');
    expect(first.querySelector('[data-slot="badge"]').textContent).toBe('Default');
    expect(first.title).toBe('Tip');
    expect(second.querySelector('[data-slot="value"]').textContent).toBe('Auto');
    expect(second.querySelector('[data-slot="value"]').nextElementSibling.dataset.slot).toBe('submenu-indicator');
  });
  it('escapes labels', () => {
    expect(contextMenuHtml([{ id: 'x', label: '<b>x</b>' }])).toContain('&lt;b&gt;');
  });
});

describe('context menu behaviour', () => {
  it('opens at the pointer on right-click, runs the action and closes', () => {
    const onAction = vi.fn(), onOpenChange = vi.fn();
    const menu = createContextMenu({ content: 'Right-click here', items: ITEMS, onAction, onOpenChange });
    document.body.append(menu.el);
    rightClick(menu.el, 40, 50);
    expect(pop()).toHaveLength(1);
    expect(pop()[0].style.left).toBe('40px');
    expect(pop()[0].style.top).toBe('52px'); // offset 2
    expect(onOpenChange).toHaveBeenLastCalledWith(true, menu.el);
    pop()[0].querySelector('[data-key="copy"]').click();
    expect(onAction).toHaveBeenCalledWith('copy', expect.objectContaining({ id: 'copy' }), menu.el);
    expect(pop()).toHaveLength(0);
    expect(onOpenChange).toHaveBeenLastCalledWith(false, menu.el);
    menu.destroy();
  });

  it('walks with the arrows, skips disabled rows, opens and leaves submenus', () => {
    const onAction = vi.fn();
    const menu = createContextMenu({ content: 'x', items: ITEMS, onAction });
    document.body.append(menu.el);
    rightClick(menu.el);
    const root = pop()[0].querySelector('[role="menu"]');
    key(root, 'ArrowDown');
    expect(document.activeElement.dataset.key).toBe('copy');
    key(document.activeElement, 'ArrowDown');
    expect(document.activeElement.dataset.key).toBe('share');
    key(document.activeElement, 'ArrowRight');
    expect(pop()).toHaveLength(2);
    expect(document.activeElement.dataset.key).toBe('mail');
    expect(root.querySelector('[data-key="share"]').getAttribute('aria-expanded')).toBe('true');
    key(document.activeElement, 'ArrowLeft');
    expect(pop()).toHaveLength(1);
    expect(document.activeElement.dataset.key).toBe('share');
    key(document.activeElement, 'ArrowDown');
    expect(document.activeElement.dataset.key).toBe('delete'); // 'off' is disabled
    key(document.activeElement, 'Enter');
    expect(onAction).toHaveBeenCalledWith('delete', expect.anything(), menu.el);
  });

  it('picks from a submenu and closes the whole menu', () => {
    const onAction = vi.fn();
    const handle = openContextMenu({ x: 10, y: 10 }, { items: ITEMS, onAction, focus: 'first' });
    key(document.activeElement, 'ArrowDown');
    key(document.activeElement, 'Enter');
    key(document.activeElement, 'Enter');
    expect(onAction).toHaveBeenCalledWith('mail', expect.anything());
    expect(handle.open).toBe(false);
    expect(pop()).toHaveLength(0);
  });

  it('Escape closes the submenu first, then the menu, and focus returns', () => {
    const before = document.createElement('button'); document.body.append(before); before.focus();
    openContextMenu({ x: 10, y: 10 }, { items: ITEMS, focus: 'first' });
    key(document.activeElement, 'ArrowDown');
    key(document.activeElement, 'ArrowRight');
    key(document.activeElement, 'Escape');
    expect(pop()).toHaveLength(1);
    key(document.activeElement, 'Escape');
    expect(pop()).toHaveLength(0);
    expect(document.activeElement).toBe(before);
  });

  it('keeps single selection exclusive per section and multiple selection open', () => {
    const onSelectionChange = vi.fn();
    const items = [{ type: 'section', title: 'View', selectionMode: 'single', items: [{ id: 'grid', label: 'Grid' }, { id: 'list', label: 'List', selected: true }] }, { type: 'section', title: 'Show', selectionMode: 'multiple', items: [{ id: 'hidden', label: 'Hidden' }] }];
    const menu = createContextMenu({ content: 'x', items, onSelectionChange });
    document.body.append(menu.el);
    rightClick(menu.el);
    pop()[0].querySelector('[data-key="hidden"]').click();
    expect(onSelectionChange).toHaveBeenLastCalledWith(['list', 'hidden'], expect.anything());
    expect(pop()).toHaveLength(1); // multiple selection keeps the menu open
    expect(pop()[0].querySelector('[data-key="hidden"]').getAttribute('aria-checked')).toBe('true');
    pop()[0].querySelector('[data-key="grid"]').click();
    expect(onSelectionChange).toHaveBeenLastCalledWith(['hidden', 'grid'], expect.anything());
    expect(pop()).toHaveLength(0);
  });

  it('does nothing while disabled and ignores disabled rows', () => {
    const onAction = vi.fn();
    const menu = createContextMenu({ content: 'x', items: ITEMS, onAction, disabled: true });
    document.body.append(menu.el);
    rightClick(menu.el);
    expect(pop()).toHaveLength(0);
    expect(menu.el.dataset.disabled).toBe('true');
    menu.setDisabled(false);
    rightClick(menu.el);
    pop()[0].querySelector('[data-key="off"]').click();
    expect(onAction).not.toHaveBeenCalled();
  });

  it('opens on a long press (touch) and from the keyboard', async () => {
    const menu = createContextMenu({ content: 'x', items: ITEMS });
    document.body.append(menu.el);
    menu.el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch', clientX: 30, clientY: 30 }));
    await new Promise(resolve => setTimeout(resolve, 560));
    expect(pop()).toHaveLength(1);
    menu.close();
    menu.el.tabIndex = 0;
    menu.el.focus();
    key(menu.el, 'F10', { shiftKey: true });
    expect(pop()).toHaveLength(1);
    expect(document.activeElement.dataset.key).toBe('copy');
  });

  it('delegates to rows with a selector and builds items per row', () => {
    const list = document.createElement('ul');
    list.innerHTML = '<li class="row" data-id="a">A</li><li class="row" data-id="b">B</li>';
    document.body.append(list);
    const onAction = vi.fn();
    createContextMenu({ trigger: list, selector: '.row', items: row => [{ id: `rename-${row.dataset.id}`, label: 'Rename' }], onAction });
    rightClick(list.children[1]);
    pop()[0].querySelector('.menu-item').click();
    expect(onAction).toHaveBeenCalledWith('rename-b', expect.anything(), list.children[1]);
    expect(list.classList.contains('context-menu__trigger')).toBe(false);
  });
});

describe('context menu HeroUI details', () => {
  it('marks selection rows with their mode and indicator slot, dot on request', () => {
    const box = document.createElement('div');
    box.innerHTML = contextMenuHtml([
      { type: 'section', title: 'View', selectionMode: 'single', indicator: 'dot', items: [{ id: 'a', label: 'A', selected: true }] },
      { type: 'section', title: 'Show', selectionMode: 'multiple', items: [{ id: 'b', label: 'B' }] },
      { id: 'sub', label: 'Sub', items: [{ id: 'c', label: 'C' }] },
    ]);
    expect(box.querySelector('[data-key="a"]').dataset.selectionMode).toBe('single');
    expect(box.querySelector('[data-key="a"] [data-slot="menu-item-indicator--dot"]')).toBeTruthy();
    expect(box.querySelector('[data-key="b"]').dataset.selectionMode).toBe('multiple');
    expect(box.querySelector('[data-key="b"] [data-slot="menu-item-indicator--checkmark"]')).toBeTruthy();
    expect(box.querySelector('[data-key="sub"] [data-slot="submenu-indicator"] svg').getAttribute('width')).toBe('14');
  });

  it('keeps the selection when the menu is opened again', () => {
    const onSelectionChange = vi.fn();
    const menu = createContextMenu({
      content: 'x', onSelectionChange,
      items: [{ type: 'section', selectionMode: 'single', items: [{ id: 'grid', label: 'Grid' }, { id: 'list', label: 'List', selected: true }] },
        { type: 'section', selectionMode: 'multiple', items: [{ id: 'hidden', label: 'Hidden', selected: true }] }],
    });
    document.body.append(menu.el);
    rightClick(menu.el);
    pop()[0].querySelector('[data-key="hidden"]').click(); // multiple: stays open, unchecks
    pop()[0].querySelector('[data-key="grid"]').click(); // single: closes
    expect(pop()).toHaveLength(0);
    expect(onSelectionChange).toHaveBeenLastCalledWith(['grid'], expect.objectContaining({ id: 'grid' }));
    rightClick(menu.el);
    const checked = [...pop()[0].querySelectorAll('[aria-checked="true"]')].map(r => r.dataset.key);
    expect(checked).toEqual(['grid']);
    expect(menu.selectedKeys()).toEqual(['grid']);
    menu.destroy();
  });

  it('makes the trigger focusable with tabIndex', () => {
    const menu = createContextMenu({ content: 'x', items: [{ id: 'a', label: 'A' }], tabIndex: 0 });
    document.body.append(menu.el);
    expect(menu.el.tabIndex).toBe(0);
    menu.el.focus();
    key(menu.el, 'F10', { shiftKey: true });
    expect(pop()).toHaveLength(1);
    menu.destroy();
  });
});

describe('a menu on a button of a list that rebuilds its markup', () => {
  it('keeps the open menu on its button: the rebuilt copy is swapped for it, aria-expanded and the focus return stay', () => {
    const list = document.createElement('div');
    list.innerHTML = '<button type="button" data-more aria-expanded="false">More</button>';
    document.body.append(list);
    const button = list.querySelector('[data-more]');
    button.focus();
    openContextMenu(button, { items: ITEMS });
    expect(openMenuAnchor()).toBe(button);
    expect(button.getAttribute('aria-expanded')).toBe('true');
    // The list draws itself again (a live event): a new button with a new state, the old one leaves the page.
    list.innerHTML = '<button type="button" data-more aria-expanded="false" aria-busy="true">More <b>2</b></button>';
    moveMenuAnchor(list.querySelector('[data-more]'));
    expect(list.querySelector('[data-more]')).toBe(button);
    expect(button.isConnected).toBe(true);
    expect(button.getAttribute('aria-expanded')).toBe('true');
    expect(button.getAttribute('aria-busy')).toBe('true');
    expect(button.innerHTML).toBe('More <b>2</b>');
    expect(pop()).toHaveLength(1);
    // Escape gives the focus back to the button in the page; a second press could still find the menu.
    key(document.activeElement, 'Escape');
    expect(pop()).toHaveLength(0);
    expect(document.activeElement).toBe(button);
    expect(button.getAttribute('aria-expanded')).toBe('false');
  });
  it('leaves the second placement to the list: the returned function places the menu at the button once the list has settled', () => {
    const list = document.createElement('div');
    list.innerHTML = '<button type="button" data-more>More</button>';
    document.body.append(list);
    openContextMenu(list.querySelector('[data-more]'), { items: ITEMS, placement: 'bottom start' });
    list.innerHTML = '<button type="button" data-more>More</button>';
    const place = moveMenuAnchor(list.querySelector('[data-more]'));
    expect(place).toBeTypeOf('function');
    // Late layout (a scroll kept, a card that measures itself) moves the button after the swap: the list places the menu again.
    list.style.marginTop = '180px';
    const button = list.querySelector('[data-more]'), menu = pop()[0];
    expect(Math.abs(menu.getBoundingClientRect().top - button.getBoundingClientRect().bottom)).toBeGreaterThan(100);
    place();
    expect(Math.abs(menu.getBoundingClientRect().top - button.getBoundingClientRect().bottom)).toBeLessThan(20);
    // Once the menu is closed, placing it again does nothing: the closed menu keeps where it was, even when the button moves.
    closeMenuAt(button);
    const where = menu.getAttribute('style');
    list.style.marginTop = '20px';
    expect(() => place()).not.toThrow();
    expect(menu.getAttribute('style')).toBe(where);
    expect(button.getAttribute('aria-expanded')).not.toBe('true');
  });
  it('a second press on the button closes its menu (closeMenuAt), another button does not', () => {
    const [a, b] = ['a', 'b'].map(name => { const el = document.createElement('button'); el.textContent = name; document.body.append(el); return el; });
    openContextMenu(a, { items: ITEMS });
    expect(closeMenuAt(b)).toBe(false);
    expect(pop()).toHaveLength(1);
    expect(closeMenuAt(a)).toBe(true);
    expect(pop()).toHaveLength(0);
    expect(openMenuAnchor()).toBe(null);
  });
});
