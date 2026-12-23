import { describe, expect, it } from 'vitest';
import { applySettings } from '../../../crates/server/assets/core/app.js';

describe('the Mac app menu language', () => {
  it('the page tells the app the language it shows', () => {
    const calls = [];
    window.__TAURI__ = { core: { invoke: (command, args) => { calls.push([command, args]); return Promise.resolve(); } } };
    try {
      applySettings();
      expect(calls).toContainEqual(['set_app_language', { language: document.documentElement.lang }]);
      expect(['de', 'en']).toContain(document.documentElement.lang);
    } finally { delete window.__TAURI__; }
  });
});
