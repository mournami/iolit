<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../Icon.svelte';
  import { router } from '../router.svelte';

  const platforms = [
    { id: 'openwrt', label: 'OpenWrt' },
    { id: 'keenetic', label: 'Keenetic / Netcraze' },
    { id: 'entware', label: 'Другая с Entware' },
  ];
  let password = $state('');
  let showPassword = $state(false);
  const keenetic = $derived(router.platform === 'keenetic');
  const entware = $derived(router.platform !== 'openwrt');
  const phase = $derived(router.phase);
  const busy = $derived(router.busy);
  const view = $derived(router.view);
  const info = $derived(view.info);
  const error = $derived(router.error || view.error);
  const unchanged = $derived(phase === 'done' && view.setup?.changed === false);
  const passed = $derived(info?.checks.filter(check => check.ok) ?? []);
  const failed = $derived(info?.checks.filter(check => !check.ok) ?? []);
  const fresh = $derived(!!info && !info.installed && !info.saved);
  const steps = $derived(['Подключение', 'Проверка', phase === 'configuring' ? 'Настройка' : info?.update ? 'Обновление' : 'Установка', 'Готово']);
  const current = $derived(phase === 'done' || phase === 'installed' ? 3 : phase === 'connect' ? 0 : phase === 'checking' || phase === 'ready' ? 1 : 2);
  let confirmRemoval = $state(false);

  function useGateway(address: string) {
    password = '';
    showPassword = false;
    router.chooseGateway(address);
  }

  function connect(event: SubmitEvent) {
    event.preventDefault();
    if (busy || router.finding) return;
    void router.run('router_check', {
      entware, host: router.host.trim(), port: Number(router.port), password: router.useKey ? '' : password,
    });
    password = '';
    showPassword = false;
  }
  onMount(() => { void router.init(); });
</script>

{#snippet openPanel(primary: boolean)}
  <button class="btn" class:primary disabled={busy} onclick={() => router.run('router_open')}>
    <Icon name="external" size={16} />{router.pending === 'router_open' ? 'Открываем…' : 'Открыть панель Iolit'}
  </button>
{/snippet}

<section aria-labelledby="router-heading" aria-busy={busy}>
  <header class="page-h">
    <h1 class="h1" id="router-heading">Роутер</h1>
    {#if info}
      <button class="btn ghost" disabled={busy} onclick={() => { confirmRemoval = false; void router.run('router_forget'); }}>
        {phase === 'ready' ? 'Изменить подключение' : 'Завершить и забыть пароль'}
      </button>
    {/if}
  </header>

  {#if phase !== 'removing' && phase !== 'removed' && !confirmRemoval}
    <ol class="steps" aria-label="Этапы установки">
      {#each steps as step, i}
        <li class:current={current === i} class:complete={current > i} aria-current={current === i ? 'step' : undefined}>
          <span class="step-icon"><Icon name={current > i || i === 3 ? 'check' : i === 2 ? 'download' : i === 1 ? 'shield' : 'router'} size={17} /></span>
          {step}
        </li>
      {/each}
    </ol>
  {/if}

  <div class="page-columns">
    <div class="panel">
      {#if error}
        <div class="alert bad" role="alert"><Icon name="alert" size={16} /><p>{error}</p></div>
      {/if}

      {#if phase === 'removed'}
        <h2 class="h2 result" role="status"><Icon name="check" size={20} />Iolit удалён с роутера</h2>
        <p class="sub">Настройки сохранены для повторной установки. Подключение закрыто.</p>
        <div class="actions"><button class="btn" onclick={() => router.run('router_forget')}>К подключению</button></div>
      {:else if phase === 'removing'}
        <h2 class="h2" role="status">Удаляем Iolit с роутера</h2>
        <p class="sub">Не выключайте роутер до завершения удаления.</p>
        <div class="progress indeterminate" aria-hidden="true"><span></span></div>
      {:else if confirmRemoval && info?.installed}
        <h2 class="h2" role="alert">Удалить Iolit с роутера {info.address}?</h2>
        <p class="sub">Обход на роутере прекратится для всех устройств. Настройки Iolit и список сайтов сохранятся для повторной установки.</p>
        <div class="actions">
          <button class="btn" onclick={() => (confirmRemoval = false)}>Отмена</button>
          <button class="btn remove" disabled={busy} onclick={() => {
            confirmRemoval = false;
            void router.run('router_uninstall', { address: info.address, version: info.installed });
          }}>Удалить Iolit</button>
        </div>
      {:else if phase === 'checking'}
        <h2 class="h2" role="status">Проверяем роутер {router.host}</h2>
        <p class="sub">Проверяем совместимость и подбираем сборку Iolit. Настройки роутера пока остаются прежними.</p>
        <div class="progress indeterminate" aria-hidden="true"><span></span></div>
      {:else if phase === 'connect'}
        <form onsubmit={connect}>
          <fieldset disabled={busy || router.finding}>
            <legend class="h2">Система роутера</legend>
            <div class="platforms">
              {#each platforms as platform (platform.id)}
                <label>
                  <input type="radio" name="router-platform" value={platform.id}
                    checked={router.platform === platform.id}
                    onchange={() => {
                      password = '';
                      showPassword = false;
                      router.choosePlatform(platform.id);
                    }} />
                  <span>{platform.label}</span>
                </label>
              {/each}
            </div>
          </fieldset>
          <div class="field">
            <div>
              <label for="router-address">Адрес роутера</label>
              <p id="router-address-hint" class="sub">{router.finding ? 'Ищем адрес роутера…' : router.remembered ? 'Последнее подключение' : router.suggested ? 'Из настроек сети компьютера' : 'Адрес входа в настройки роутера'}</p>
            </div>
            <input id="router-address" bind:value={router.host} oninput={() => (router.suggested = router.remembered = false)} placeholder="192.168.1.1" autocomplete="off" spellcheck="false" required disabled={busy} aria-describedby="router-address-hint" />
          </div>
          {#if !busy && (router.remembered || router.gateways.length > 1)}
            {#each router.gateways.filter(address => address !== router.host) as address}
              <button type="button" class="link gateway" onclick={() => useGateway(address)}>Использовать адрес из этой сети · {address}</button>
            {/each}
          {/if}
          {#if !router.useKey}
            <div class="field">
              <div>
                <label for="router-password">{entware ? 'Пароль Entware' : 'Пароль администратора'}</label>
                <p id="router-password-hint" class="sub">{entware ? 'Для входа под именем root' : 'Для входа в настройки OpenWrt'}</p>
              </div>
              <div class="password-field">
                <input id="router-password" type={showPassword ? 'text' : 'password'} bind:value={password} autocomplete="off" required disabled={busy} aria-describedby="router-password-hint" />
                <button type="button" class="btn ghost sm" disabled={busy} aria-pressed={showPassword} onclick={() => (showPassword = !showPassword)}>{showPassword ? 'Скрыть' : 'Показать'}</button>
              </div>
            </div>
          {/if}
          <details bind:open={router.advanced}>
            <summary>
              <Icon name="chevron" size={16} />Порт и способ входа
              {#if !router.advanced && (router.useKey || router.port !== 22)}
                <span class="sub num">SSH · {router.port}{router.useKey ? ' · без пароля' : ''}</span>
              {/if}
            </summary>
            <div class="advanced">
              {#if router.remembered}
                <button type="button" class="btn ghost sm" disabled={busy} onclick={() => { password = ''; router.clearAddress(); }}>Забыть адрес и порт</button>
              {/if}
              <div class="field">
                <label for="router-port">Порт SSH</label>
                <input id="router-port" type="number" min="1" max="65535" step="1" bind:value={router.port} required disabled={busy} oninvalid={() => (router.advanced = true)} />
              </div>
              <label class="key-choice">
                <input type="checkbox" bind:checked={router.useKey} onchange={() => { password = ''; showPassword = false; }} disabled={busy} />
                Войти с ключом SSH или без пароля
              </label>
            </div>
          </details>
          <p class="sub reassurance"><Icon name="shield" size={16} />Сначала проверим совместимость. Установка начнётся только с вашего согласия.</p>
          <button class="btn primary" type="submit" disabled={busy || !router.host.trim() || router.finding || (!router.useKey && !password)}>
            <Icon name={busy ? 'refresh' : 'router'} size={16} />{busy ? 'Проверяем роутер…' : 'Подключиться и проверить'}
          </button>
        </form>
      {:else if phase === 'ready' && info}
        {#if info.installed}
          <h2 class="h2">Iolit {info.installed} уже установлен</h2>
          <p class="sub">{info.update && info.ready ? 'Доступна новая версия. Настройки и список сайтов сохранятся.' : 'Управляйте обходом для домашней сети в браузере.'}</p>
        {:else if info.ready}
          <h2 class="h2">Роутер подходит для установки</h2>
          {#if info.saved}
            <p class="sub">На роутере остались настройки Iolit. Установим программу с этими настройками.</p>
          {:else}
            <p class="sub">Iolit установится на роутер и проверит доступ к сервисам. Если понадобится обход, программа подберёт настройки и включит его для домашней сети.</p>
          {/if}
        {:else}
          <h2 class="h2">Установка пока недоступна</h2>
        {/if}
        <div class="actions">
          {#if info.installed}{@render openPanel(true)}{/if}
          {#if info.ready}
            <button class="btn" class:primary={!info.installed} disabled={busy} onclick={() => router.run('router_install', { autoSetup: fresh })}>
              <Icon name="download" size={16} />{info.update ? `Обновить до ${info.available}` : info.installed ? 'Переустановить Iolit' : fresh ? 'Установить и настроить' : 'Установить с прежними настройками'}
            </button>
            {#if fresh}
              <button class="btn ghost" disabled={busy} onclick={() => router.run('router_install', { autoSetup: false })}>Только установить</button>
            {/if}
          {/if}
        </div>
        {#if info.installed && info.ready}
          <p class="sub">{info.update ? 'Во время обновления обход может ненадолго прерваться.' : 'При переустановке настройки сохранятся. Обход может ненадолго прерваться.'}</p>
        {/if}
        {#if failed.length}
          {#if info.installed}<h3>Почему установка недоступна</h3>{/if}
          <ul class="checks">
            {#each failed as check}
              <li class="failed">
                <Icon name="alert" size={16} />
                <div>{check.label}<p class="sub">{check.detail}</p></div>
              </li>
            {/each}
          </ul>
        {/if}
        {#if failed.length || error}
          <button class="btn" disabled={busy} onclick={() => router.run('router_recheck')}><Icon name="refresh" size={16} />Проверить ещё раз</button>
        {/if}
      {:else if phase === 'installing' || phase === 'configuring'}
        <h2 class="h2" role="status">{phase === 'installing' ? (info?.update ? 'Обновляем Iolit' : 'Устанавливаем Iolit') : 'Подбираем настройки для вашей сети'}</h2>
        <p class="sub">Это может занять несколько минут. Можно перейти на другую вкладку. Оставьте приложение открытым и не выключайте роутер.</p>
        <div class="progress indeterminate" aria-hidden="true"><span></span></div>
      {:else if phase === 'installed' || phase === 'done'}
        <h2 class="h2 result" role="status">
          <Icon name="check" size={20} />
          {phase === 'installed' ? (info?.update ? `Iolit обновлён до ${info.installed}` : 'Iolit установлен') : unchanged ? (view.setup?.enabled ? 'Обход остался включён' : 'Обход остался выключен') : 'Обход включён'}
        </h2>
        {#if phase === 'done' && view.setup?.notice}
          <p class="sub">{view.setup.notice}</p>
        {:else if phase === 'done'}
          <p class="sub">Iolit работает на роутере. Устройства в этой сети могут пользоваться им, даже когда компьютер выключен.</p>
        {:else if phase === 'installed' && view.error}
          <p class="sub">Установка прошла успешно. Можно повторить настройку без переустановки.</p>
        {:else if phase === 'installed' && (info?.update || info?.saved)}
          <p class="sub">Настройки сохранены. Повторный подбор не требуется.</p>
        {:else if phase === 'installed'}
          <p class="sub">Проверим доступ к сервисам. Если они доступны без обхода, оставим настройки как есть. Если найдём подходящий способ обхода, включим его.</p>
        {/if}
        <div class="actions">
          {#if phase === 'installed' && !info?.update}<button class="btn" class:primary={!info?.saved} disabled={busy} onclick={() => router.run('router_setup')}><Icon name="wand" size={16} />{view.error ? 'Повторить настройку' : 'Настроить автоматически'}</button>{/if}
          {@render openPanel(phase === 'done' || !!info?.update || !!info?.saved)}
        </div>
        <p class="sub">Воспроизведение видео и голосовые звонки проверьте отдельно.</p>
      {/if}
      {#if info?.installed && !confirmRemoval && !busy}
        <button class="btn ghost sm remove" onclick={() => (confirmRemoval = true)}>Удалить Iolit с роутера</button>
      {/if}
    </div>

    <aside class="panel">
      {#if info}
        <h2 class="h2">Ваш роутер</h2>
        <dl>
          <div><dt>Модель</dt><dd>{info.model}</dd></div>
          <div><dt>Система</dt><dd>{info.entware ? 'Entware · Linux' : 'OpenWrt'} {info.release}</dd></div>
          <div><dt>Процессор</dt><dd>{info.arch}</dd></div>
          <div><dt>Адрес</dt><dd class="num">{info.address}</dd></div>
        </dl>
        {#if info.ready && info.needs_internet && phase === 'ready'}
          <p class="sub">Роутеру нужен интернет, чтобы скачать недостающий компонент OpenWrt. Iolit установит его автоматически.</p>
        {/if}
        {#if passed.length}
          <details>
            <summary><Icon name="chevron" size={16} />Подробности проверки <span class="state num" class:warn={failed.length > 0}>{passed.length} из {info.checks.length}</span></summary>
            <ul class="checks">
              {#each passed as check}
                <li><Icon name="check" size={16} /><div>{check.label}<p class="sub">{check.detail}</p></div></li>
              {/each}
            </ul>
          </details>
        {/if}
      {:else}
        <h2 class="h2">{keenetic ? 'Подготовка Keenetic и Netcraze' : entware ? 'Подготовка Entware' : 'Подключение к OpenWrt'}</h2>
        {#if entware}
          <ul class="tips">
            <li>
              <Icon name="router" size={16} />
              <div>Проверьте Entware<p class="sub">{keenetic ? 'В настройках роутера откройте OPKG. Для проверки нужен уже работающий Entware.' : 'Нужны автозапуск через rc.unslung и доступ root по SSH.'}</p></div>
            </li>
            <li>
              <Icon name="lock" size={16} />
              <div>Введите пароль Entware<p class="sub">{keenetic ? 'Используйте пароль root. Если штатный SSH-сервер выключен, смените порт с 222 на 22.' : 'Используйте пароль root. Если порт отличается от 22, измените его в разделе «Порт и способ входа».'}</p></div>
            </li>
          </ul>
          {#if keenetic}
            <details>
              <summary><Icon name="chevron" size={16} />Как проверить Keenetic Sprinter?</summary>
              <p class="sub">Сверьте номер на наклейке. Для KN‑3710 пока нет сборки. На KN‑3711 сначала проверьте наличие Entware. Совместимость с этой моделью ещё не подтверждена.</p>
            </details>
          {/if}
          <details>
            <summary><Icon name="chevron" size={16} />Какие устройства подходят?</summary>
            <p class="sub">Пока проверяем ARM64 и ARMv7. Мастер проверит процессор, место и поддержку обработки пакетов. Он не меняет прошивку и не устанавливает Entware.</p>
          </details>
        {:else}
          <ul class="tips">
            <li>
              <Icon name="router" size={16} />
              <div>Подключитесь к роутеру<p class="sub">Используйте домашний Wi‑Fi или сетевой кабель. Сверьте адрес в форме.</p></div>
            </li>
            <li>
              <Icon name="lock" size={16} />
              <div>Введите пароль от настроек<p class="sub">Он может отличаться от пароля Wi‑Fi. Iolit не записывает его на диск.</p></div>
            </li>
          </ul>
          <details>
            <summary><Icon name="chevron" size={16} />Как узнать, есть ли у меня OpenWrt?</summary>
            <p class="sub">Откройте панель роутера в браузере. В сведениях о прошивке должно быть указано OpenWrt. Iolit сам прошивку не меняет.</p>
          </details>
        {/if}
      {/if}
    </aside>
  </div>
</section>

<style>
  .panel { overflow-wrap: anywhere; }
  aside {
    padding: 24px;
    border-radius: 16px;
    background: var(--panel);
  }
  aside details { padding: 8px 0; border-top: 1px solid var(--line-2); }
  aside details:last-child { padding-bottom: 0; }
  aside .sub { max-width: 60ch; }
  .steps, .steps li, .result, summary, .key-choice, .password-field, .reassurance {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .steps {
    list-style: none;
    color: var(--text-2);
    font-weight: 500;
    padding: 0;
    margin: 0 0 28px;
  }
  .steps li:not(:last-child) { flex: 1; }
  .steps li:not(:last-child)::after {
    content: '';
    flex: 1;
    height: 1px;
    margin: 0 16px;
    background: var(--line-2);
  }
  .step-icon {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--raise-2);
  }
  .current .step-icon { background: var(--g); color: var(--on-g); }
  .complete .step-icon { background: var(--ok-soft); }
  .steps .current { color: var(--text); font-weight: 600; }
  .steps .complete, .result :global(svg), .checks :global(svg) { color: var(--ok); }

  fieldset { border: 0; padding: 0; margin: 0 0 12px; min-width: 0; }
  legend { padding: 0; }
  .platforms {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    background: var(--raise-2);
    border-radius: 12px;
    padding: 4px;
    margin-top: 12px;
  }
  .platforms label { flex: 1 0 auto; position: relative; }
  .platforms input { position: absolute; inset: 0; opacity: 0; width: 100%; height: 100%; cursor: pointer; margin: 0; }
  .platforms span {
    display: block;
    text-align: center;
    padding: 9px 10px;
    border-radius: 9px;
    color: var(--text-2);
    font-weight: 500;
  }
  .platforms input:hover + span { color: var(--text); }
  .platforms input:checked + span { background: var(--raise); color: var(--g-text); font-weight: 600; }
  .platforms input:focus-visible + span { outline: 2px solid var(--g-text); }
  .platforms input:disabled { cursor: wait; }
  .field {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(var(--control-width), 52%);
    align-items: center;
    gap: 8px 24px;
    padding: 16px 0;
  }
  .field + .field { border-top: 1px solid var(--line); }
  .field label, h3, .tips li { font-weight: 500; }
  .sub { font-weight: 400; }
  .reassurance { margin-top: 22px; align-items: baseline; }
  .reassurance :global(svg) { align-self: flex-start; margin-top: 2px; }
  .btn.remove { color: var(--red); }
  .btn.remove.ghost { margin: 20px 0 0 -8px; }
  .btn.remove:not(.ghost) { background: var(--red-soft); }
  .password-field { background: var(--raise-2); border-radius: 8px; padding-right: 2px; }
  .password-field input { flex: 1; }
  .password-field:focus-within { outline: 2px solid var(--g-text); }
  .password-field input:focus { outline: none; }
  input:focus-visible, button:focus-visible, summary:focus-visible { outline-color: var(--g-text); }
  .advanced { padding-bottom: 4px; }
  .key-choice { width: fit-content; cursor: pointer; }
  .key-choice input { width: 16px; height: 16px; margin: 0; accent-color: var(--g); }
  .actions { margin: 20px 0 12px; }
  .actions:empty { display: none; }
  .gateway { display: block; margin-bottom: 8px; }
  form > button[type="submit"] { margin-top: 14px; }
  .progress, h3 { margin-top: 24px; }
  form details { margin-top: 8px; }
  summary .sub { margin: 0; }
  summary {
    list-style: none;
    cursor: pointer;
    width: fit-content;
    min-height: 32px;
    padding: 4px 8px;
    margin-left: -8px;
    border-radius: 6px;
    font-weight: 500;
  }
  summary::-webkit-details-marker { display: none; }
  summary:hover { background: var(--hover); }
  summary :global(svg) { color: var(--text-2); transform: rotate(-90deg); transition: transform 0.15s; }
  details[open] summary :global(svg) { transform: none; }
  .tips, .checks { list-style: none; display: grid; gap: 16px; margin: 16px 0; }
  .tips li, .checks li { display: flex; gap: 10px; }
  .tips :global(svg), .checks :global(svg) { margin-top: 2px; }
  .tips :global(svg), dt { color: var(--text-2); }
  .checks .failed :global(svg) { color: var(--amber); }
  dl { display: grid; gap: 12px; margin: 16px 0; }
  dl div { display: grid; grid-template-columns: 90px 1fr; gap: 12px; }
  @media (max-width: 1000px) {
    .tips { grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); }
  }
  @media (max-width: 720px) {
    .field { grid-template-columns: minmax(0, 1fr); padding: 12px 0; }
    .steps { gap: 4px; font-size: 13px; }
    .steps li { flex-direction: column; flex: 1; }
    .steps li:not(:last-child)::after { display: none; }
  }
</style>
