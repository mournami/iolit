// Run the actual Svelte store with a fake transport, without a browser or daemon.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import ts from 'typescript';
import { compileModule } from 'svelte/compiler';

const root = path.resolve(import.meta.dirname, '../..');
await fs.mkdir(path.join(root, 'work'), { recursive: true });
const dir = await fs.mkdtemp(path.join(root, 'work/.connection-test-'));
try {
  const source = await fs.readFile(path.join(root, 'ui/src/store.svelte.ts'), 'utf8');
  const js = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText
    .replace(/from ['"]\.\/api['"]/g, "from './api.mjs'")
    .replace(/from ['"]@tauri-apps\/plugin-dialog['"]/g, "from './dialog.mjs'");
  const compiled = compileModule(js, { filename: 'store.svelte.js', generate: 'client' });
  await fs.writeFile(path.join(dir, 'store.mjs'), compiled.js.code);
  await fs.writeFile(path.join(dir, 'dialog.mjs'), 'export const save = async () => null;');
  await fs.writeFile(path.join(dir, 'api.mjs'), `
    export const native = true, web = true;
    export const mock = { error: null, reply: { service: { installed: true }, operation: { busy: false, results: [] } } };
    export async function api() { if (mock.error) throw mock.error; return mock.reply; }
  `);
  const { mock } = await import(pathToFileURL(path.join(dir, 'api.mjs')).href);
  const { app } = await import(pathToFileURL(path.join(dir, 'store.mjs')).href);
  mock.error = 'Router unavailable';
  await app.refresh();
  assert.equal(app.visibleError, 'Router unavailable');
  mock.error = null;
  await app.refresh();
  assert.equal(app.visibleError, '', 'successful polling must remove stale connection error');
  app.error = 'Strategy rejected';
  mock.error = 'Router unavailable';
  await app.refresh();
  mock.error = null;
  await app.refresh();
  assert.equal(app.visibleError, 'Strategy rejected', 'poll recovery must preserve action errors');
  // Even identical text must not confuse an action failure with a poll failure.
  app.error = 'Router unavailable';
  mock.error = 'Router unavailable';
  await app.refresh();
  mock.error = null;
  await app.refresh();
  assert.equal(app.visibleError, 'Router unavailable');
  app.dismissError();
  assert.equal(app.visibleError, '');

  // The host can report a temporarily missing service during a restart.
  const realNow = Date.now;
  let now = 100_000;
  Date.now = () => now;
  try {
    const running = mock.reply;
    const missing = { ...running, service: { installed: false } };
    app.error = 'Action failed';
    mock.error = 'Host offline';
    await app.refresh();
    assert.equal(app.visibleError, 'Host offline');
    mock.error = null;
    mock.reply = missing;
    await app.refresh();
    assert.equal(app.reconnecting, true);
    assert.equal(app.installed, true);
    assert.equal(app.visibleError, 'Action failed', 'a response clears only the transport error');
    now += 9_999;
    await app.refresh();
    assert.equal(app.reconnecting, true);
    mock.reply = running;
    await app.refresh();
    assert.equal(app.reconnecting, false);
    assert.equal(app.installed, true);

    // A second outage gets a new grace period, then exposes the missing state.
    now += 1;
    mock.reply = missing;
    await app.refresh();
    assert.equal(app.reconnecting, true);
    now += 10_000;
    await app.refresh();
    assert.equal(app.reconnecting, false);
    assert.equal(app.installed, false);
    assert.equal(app.visibleError, 'Action failed');
  } finally {
    Date.now = realNow;
  }
  console.log('Connection recovery and action-error preservation: OK');
} finally {
  await fs.rm(dir, { recursive: true, force: true });
}
