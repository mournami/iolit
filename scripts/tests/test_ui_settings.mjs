// Render the production component and store without starting a browser or service.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { render } from 'svelte/server';
import { build } from 'vite';

const root = path.resolve(import.meta.dirname, '../..');
await fs.mkdir(path.join(root, 'work'), { recursive: true });
const outDir = await fs.mkdtemp(path.join(root, 'work/.settings-ui-'));
try {
  const entry = path.join(outDir, 'entry.js');
  await fs.writeFile(entry, `
    export { default as Settings } from '../../ui/src/components/Settings.svelte';
    export { app } from '../../ui/src/store.svelte.ts';
    export { windowScale } from '../../ui/src/windowScale.ts';
    export { appearance } from '../../ui/src/appearance.svelte.ts';
    export { contrast, primaryTokens } from '../../ui/src/color.ts';
    export { markSvg, markUrl, animateMark } from '../../ui/src/brandMark.ts';
  `);
  await build({
    configFile: path.join(root, 'ui/vite.config.ts'),
    logLevel: 'error',
    build: {
      ssr: entry, outDir, emptyOutDir: false,
      rollupOptions: { output: { entryFileNames: 'test.mjs' } },
    },
  });
  const bundle = pathToFileURL(path.join(outDir, 'test.mjs')).href;
  const { markSvg, markUrl, animateMark } = await import(bundle);
  const { Settings, app, windowScale, primaryTokens, contrast } = await import(bundle);
  // Check both aspect ratios from the desktop captures and a narrow window.
  for (const [width, height, expected] of [
    [720, 560, 1], [1200, 720, 1], [1454, 1022, 1454 / 1200],
    [1920, 1080, 1.5], [2560, 1440, 2], [3440, 1440, 2],
  ]) {
    assert.equal(windowScale(width, height), expected, `${width}×${height}`);
  }
  console.log('Window scaling: OK');
  const html = () => render(Settings).body.replace(/<!--.*?-->/gs, '');
  app.logLines = ['private log line'];
  assert.doesNotMatch(html(), /private log line/);
  assert.match(html(), /Журнал службы/);
  assert.doesNotMatch(html(), /Открыть в Telegram/);

  app.data = {
    service: { installed: true, platform: 'linux', secure_dns: { supported: false, enabled: false } },
    operation: { busy: false }, auto_switch: true,
    telegram: { running: true, enabled: true, active: 3 },
    bundle: { updates_enabled: true, error: 'update failed' },
  };
  app.domains = ['local.test'];
  const desktop = html();
  assert.match(desktop, /Удалить local.test/);
  assert.match(desktop, /aria-label="Автопереключение" aria-checked="true"/);
  assert.match(desktop, /Открыть в Telegram/);
  assert.match(desktop, /<details[^>]* open[^>]*>[^]*?update failed/);
  assert.doesNotMatch(desktop, /aria-label="Защищённый DNS"/);
  app.data.service.secure_dns.supported = true;
  assert.match(html(), /aria-label="Защищённый DNS" aria-checked="false"/);
  console.log('Settings toggles, domains and disclosures: OK');

  const colors = [...desktop.matchAll(/aria-label="(Цвет фона|Основной цвет|Цвет акцента): (#[0-9A-F]{6})"/g)];
  assert.deepEqual(colors.map(match => match[1]), ['Цвет фона', 'Основной цвет', 'Цвет акцента']);
  assert.equal(colors[1][2], '#32216B');
  for (const fill of ['#000000', '#ffffff', '#00ff47', '#ffc400', '#777777', '#757575', '#075985']) {
    const tokens = primaryTokens(fill);
    assert.equal(tokens['--brand'], fill);
    assert.ok(contrast(fill, tokens['--on-brand']) >= 4.5);
    assert.ok(contrast(fill, tokens['--on-brand-2']) >= 4.5);
    assert.ok(contrast(tokens['--brand-track'], tokens['--on-brand']) >= 4.5);
  }

  const key = 'zapret-appearance';
  const stored = new Map();
  const style = new Map();
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true, value: { getItem: k => stored.get(k), setItem: (k, v) => stored.set(k, v) },
  });

  const icon = await fs.readFile(path.join(root, 'resources/icon.svg'), 'utf8');
  assert.equal(markSvg().trim(), icon.trim());
  const stops = svg => [...svg.matchAll(/stop-color="(#[0-9a-f]{6})"/g)].map(m => m[1]);
  const ids = [...desktop.matchAll(/id="([^"]+-gem)"/g)].map(m => m[1]);
  assert.equal(new Set(ids).size, 2);
  for (const id of ids) assert.ok(desktop.includes('clip-path="url(#' + id + ')"'));
  const primary = '#0022ff';
  const blue = markSvg(primary);
  assert.notDeepEqual(stops(icon), stops(blue));
  assert.equal(blue.replace(/stop-color="[^"]+"/g, ''), markSvg().replace(/stop-color="[^"]+"/g, ''));
  assert.equal(decodeURIComponent(markUrl(primary).split(',')[1]), markSvg(primary, 256));
  const panel = (await import(bundle)).appearance;
  panel.setPrimary(primary);
  assert.deepEqual(stops(html()), [...stops(blue), ...stops(blue)]);
  panel.setAccent('#ab5500');
  assert.deepEqual(stops(html()), [...stops(blue), ...stops(blue)]);
  panel.setIcon('data:image/png;base64,AAAA');
  assert.equal(stops(html()).length, 0);
  assert.match(html(), /data:image\/png;base64,AAAA/);
  panel.reset();
  assert.deepEqual(stops(html()), [...stops(icon), ...stops(icon)]);
  const painted = [];
  const nodes = stops(icon).map((_, i) => ({ setAttribute(_, value) { painted[i] = value; } }));
  globalThis.matchMedia = () => ({ matches: true });
  globalThis.cancelAnimationFrame = () => {};
  const action = animateMark({ querySelectorAll: () => nodes }, '#32216b');
  action.update(primary);
  assert.deepEqual(painted, stops(blue));
  action.destroy();
  delete globalThis.matchMedia;
  delete globalThis.cancelAnimationFrame;
  console.log('Crystal, scoped SVGs, primary, custom icon, reduced motion and reset: OK');

  // Reload a profile saved before the primary colour picker existed.
  stored.set(key, JSON.stringify({ bg: '#14161f', accent: '#00ff47', font: 'system' }));
  const { appearance } = await import(bundle + '?legacy');
  assert.equal(appearance.primary, null);
  appearance.setPrimary('#60a5fa');
  const { appearance: restored } = await import(bundle + '?reload');
  globalThis.document = { documentElement: { style: {
    setProperty: (k, v) => style.set(k, v),
    removeProperty: k => style.delete(k),
  } } };
  restored.apply('dark');
  assert.equal(style.get('--brand'), '#60a5fa');
  assert.equal(style.get('--g'), '#00ff47');
  assert.equal(style.get('--bg'), '#14161f');
  assert.equal(restored.font, 'system');
  restored.setPrimary(null);
  restored.apply('dark');
  assert.ok(!style.has('--brand'));
  assert.equal(style.get('--g'), '#00ff47');
  restored.reset();
  restored.setPrimary('#ef4444');
  assert.equal(restored.custom, true);
  restored.apply('light');
  assert.equal(style.get('--brand'), '#ef4444');
  assert.ok(!style.has('--g'));
  restored.reset();
  restored.apply('light');
  assert.equal(restored.custom, false);
  assert.equal(style.size, 0);
  assert.equal(JSON.parse(stored.get(key)).primary, null);
  console.log('Independent primary colour, contrast, saved settings and reset: OK');
} finally {
  await fs.rm(outDir, { recursive: true, force: true });
}
