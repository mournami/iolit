// Exercise the real router state and Svelte markup without a running SSH server.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import ts from 'typescript';
import { compile, compileModule } from 'svelte/compiler';
import { render } from 'svelte/server';

const root = path.resolve(import.meta.dirname, '../..');
const source = name => fs.readFile(path.join(root, 'ui/src', name), 'utf8');
await fs.mkdir(path.join(root, 'work'), { recursive: true });
const dir = await fs.mkdtemp(path.join(root, 'work/.router-ui-'));
const write = (name, body) => fs.writeFile(path.join(dir, name), body);
const load = name => import(pathToFileURL(path.join(dir, name)).href);
try {
  const js = ts.transpileModule(await source('router.svelte.ts'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText.replace("'./router-api'", "'./api.mjs'");
  await write('state.mjs', compileModule(js, { filename: 'router.svelte.js', generate: 'client' }).js.code);
  await write('api.mjs', 'export const requests = []; export const routerCall = cmd => new Promise(resolve => requests.push({cmd, resolve}));');
  for (const [file, name] of [['Icon.svelte', 'icon.mjs'], ['components/RouterWizard.svelte', 'wizard.mjs']]) {
    const code = (await source(file)).replace("'../Icon.svelte'", "'./icon.mjs'").replace("'../router.svelte'", "'./state.mjs'");
    await write(name, compile(code, { filename: file, generate: 'server' }).js.code);
  }

  const { router } = await load('state.mjs');
  const { requests } = await load('api.mjs');
  const { default: Wizard } = await load('wizard.mjs');
  const html = () => render(Wizard).body.replace(/<!--.*?-->/gs, '');
  const answer = (command, value) => {
    const request = requests.shift();
    assert.equal(request?.cmd, command);
    request.resolve(value);
  };
  const storage = new Map();
  globalThis.localStorage = {
    getItem: key => storage.get(key) ?? null,
    setItem: (key, value) => storage.set(key, value),
    removeItem: key => storage.delete(key),
  };
  const init = router.init();
  answer('router_state', { phase: 'connect', error: '', info: null });
  await Promise.resolve();
  answer('router_discover', ['192.168.1.1']);
  await init;
  assert.equal(router.host, '192.168.1.1');
  assert.match(html(), /router-password/);
  assert.equal(html().match(/type="radio"/g)?.length, 3);
  assert.doesNotMatch(html(), /Sprinter/);
  router.choosePlatform('keenetic');
  assert.match(html(), /Sprinter/);
  assert.match(html(), /value="keenetic" checked/);
  assert.match(html(), /Пароль Entware/);
  assert.match(html(), /OPKG/);
  assert.equal(router.port, 222);
  router.choosePlatform('entware');
  assert.equal(router.port, 22);
  assert.match(html(), /rc.unslung/);
  router.choosePlatform('openwrt');
  assert.doesNotMatch(html(), /Пароль Entware/);
  router.host = '127.0.0.2';
  router.port = 2222;
  router.advanced = router.useKey = true;
  await router.init();
  assert.equal(router.port, 2222);
  assert.match(html(), /127\.0\.0\.2/);
  assert.doesNotMatch(html(), /router-password/);

  const info = { model: 'QEMU', address: router.host, release: '25.12', ready: true, checks: [], installed: null };
  const check = router.run('router_check', { password: 'must-not-persist' });
  assert.equal(router.phase, 'checking');
  await router.init();
  answer('router_check', { phase: 'ready', info });
  await check;
  assert.deepEqual([...storage.values()].map(v => JSON.parse(v)), [{ host: '127.0.0.2', port: 2222, platform: 'openwrt' }]);
  const fresh = new router.constructor();
  const restore = fresh.init();
  answer('router_state', { phase: 'connect', info: null });
  await Promise.resolve();
  answer('router_discover', ['192.168.77.1']);
  await restore;
  assert.deepEqual([...fresh.gateways], ['192.168.77.1']);
  assert.equal(fresh.host, '127.0.0.2');
  assert.equal(fresh.port, 2222);
  assert.equal(fresh.useKey, false);
  assert.equal(requests.length, 0);
  fresh.clearAddress();
  assert.equal(storage.size, 0);
  assert.equal(fresh.host, '192.168.77.1');
  assert.equal(fresh.port, 22);
  assert.match(html(), /Установить и настроить/);
  assert.match(html(), /Только установить/);
  router.view.info.saved = true;
  assert.match(html(), /Установить с прежними настройками/);
  assert.doesNotMatch(html(), /Установить и настроить/);
  router.view.info.saved = false;
  const automatic = router.run('router_install', { autoSetup: true });
  const firstInstall = requests.shift();
  assert.equal(firstInstall.cmd, 'router_install');
  await new Promise(resolve => setTimeout(resolve, 800));
  answer('router_state', { phase: 'configuring', info: { ...info, installed: '0.6.3' } });
  await Promise.resolve();
  assert.match(html(), /Подбираем настройки/);
  await router.run('router_setup');
  assert.equal(requests.length, 0);
  firstInstall.resolve({ phase: 'installed', error: 'Доступ к интернету прерван', info: { ...info, installed: '0.6.3' } });
  await automatic;
  assert.match(html(), /Повторить настройку/);
  assert.doesNotMatch(html(), /Переустановить Iolit/);
  router.view = { phase: 'ready', info };
  const install = router.run('router_install');
  await router.init();
  await router.run('router_install');
  assert.equal(requests.length, 1);
  assert.match(html(), /Устанавливаем Iolit/);
  answer('router_install', { phase: 'installed', info });
  await install;
  assert.match(html(), /Настроить автоматически/);
  const setup = router.run('router_setup');
  await router.init();
  answer('router_setup', { phase: 'done', info, setup: { changed: false, enabled: false } });
  await setup;
  assert.match(html(), /Обход остался выключен/);
  router.view.setup.enabled = true;
  assert.match(html(), /Обход остался включён/);
  router.view = { phase: 'ready', info: { ...info, installed: '0.6.3' } };
  assert.match(html(), /Переустановить Iolit/);
  router.view.info.update = true;
  router.view.info.available = '0.6.4';
  assert.match(html(), /Обновить до 0.6.4/);
  assert.doesNotMatch(html(), /Переустановить Iolit/);
  router.view.info.ready = false;
  router.view.info.checks = [{ label: 'Память', ok: false, detail: 'Не хватает места' }];
  assert.match(html(), /Не хватает места/);
  assert.match(html(), /Открыть панель Iolit/);
  assert.doesNotMatch(html(), /Переустановить Iolit/);
  assert.doesNotMatch(html(), /Обновить до/);
  assert.match(html(), /Удалить Iolit с роутера/);
  assert.match(html(), /Проверить ещё раз/);
  const retry = router.run('router_recheck');
  assert.equal(router.phase, 'checking');
  answer('router_recheck', {phase: 'ready', info: {...info, installed: '0.6.3'}});
  await retry;
  assert.doesNotMatch(html(), /Не хватает места/);
  const remove = router.run('router_uninstall', { address: '127.0.0.2', version: '0.6.3' });
  assert.match(html(), /Удаляем Iolit/);
  await router.run('router_install');
  assert.equal(requests.length, 1);
  answer('router_uninstall', { phase: 'removed', info: null });
  await remove;
  assert.match(html(), /Iolit удалён с роутера/);
  const reset = router.run('router_forget');
  answer('router_forget', null);
  await reset;
  assert.equal(router.phase, 'connect');
  assert.equal(router.view.info, null);
  assert.equal(requests.length, 0);
  console.log('Router tab states, remounts and duplicate action protection: OK');
} finally {
  await fs.rm(dir, { recursive: true, force: true });
}
