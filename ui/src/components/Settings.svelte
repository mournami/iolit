<script lang="ts">
  import { scrollbars } from '../scrollbars';
  import { onMount, tick, untrack } from 'svelte';
  import Icon from '../Icon.svelte';
  import { web } from '../api';
  import { app, bundleLine, plural } from '../store.svelte';
  import { theme, type ThemeChoice } from '../theme.svelte';
  import { appearance, DEFAULT_ACCENT, DEFAULT_BG, DEFAULT_PRIMARY } from '../appearance.svelte';
  import ColorPicker from './ColorPicker.svelte';
  import FontPicker from './FontPicker.svelte';
  import IconCropper from './IconCropper.svelte';
  import Mark from './Mark.svelte';

  let showLogs = $state(false);
  let cropping = $state(false);

  // The plate behind the chosen theme slides between the items.
  let seg: HTMLElement | undefined = $state();
  let plate = $state({ x: 0, w: 0, show: false, ready: false });
  function movePlate() {
    const on = seg?.querySelector<HTMLElement>('button.on');
    if (!seg) return;
    if (!on) {
      plate.show = false;
      return;
    }
    plate.x = on.offsetLeft;
    plate.w = on.offsetWidth;
    plate.show = true;
  }
  $effect(() => {
    theme.choice;
    appearance.bg;
    movePlate();
    // No slide on the first paint, only when the choice changes.
    requestAnimationFrame(() => (plate.ready = true));
  });
  onMount(() => {
    void document.fonts?.ready.then(movePlate);
    const observer = new ResizeObserver(movePlate);
    seg?.querySelectorAll('button').forEach(button => observer.observe(button));
    return () => observer.disconnect();
  });
  const BG_PRESETS = [
    '#000000', '#0b0d0c', '#0d1117', '#111827', '#14161f', '#1a1b26', '#1e1e2e', '#1f1d2b',
    '#18181b', '#202225', '#1b2420', '#2b1d24', '#ffffff', '#f6f7f6', '#f5f1e8', '#eef2f7',
  ];
  const PRIMARY_PRESETS = [
    DEFAULT_PRIMARY, '#4930a3', '#2545ad', '#075985', '#0f766e', '#166534', '#854d0e', '#9f1239',
    '#a78bfa', '#818cf8', '#60a5fa', '#22d3ee', '#2dd4bf', '#3ee387', '#facc15', '#fb7185',
  ];
  const ACCENT_PRESETS = [
    '#3ee387', '#22c55e', '#a3e635', '#facc15', '#f59e0b', '#fb923c', '#f87171', '#f472b6',
    '#e879f9', '#a78bfa', '#818cf8', '#60a5fa', '#38bdf8', '#22d3ee', '#2dd4bf', '#f2f5f3',
  ];

  let selected = $state('');
  const dns = $derived(app.service?.secure_dns);
  const tg = $derived(app.telegram);
  let domain = $state('');
  let domainSection: HTMLElement | undefined = $state();
  let domainInput: HTMLInputElement | undefined = $state();
  $effect(() => {
    if (app.settingsTarget !== 'domains' || !domainInput) return;
    app.settingsTarget = null;
    void tick().then(() => {
      domainSection?.scrollIntoView({ block: 'nearest' });
      domainInput?.focus({ preventScroll: true });
    });
  });

  // Load the lists once the service answers, not on every refresh.
  const installed = $derived(app.installed);
  $effect(() => {
    if (installed) app.loadDomains();
  });
  $effect(() => {
    if (installed && showLogs) app.loadLogs();
  });

  // Follow the strategy the service reports; a failed change snaps back on the next refresh.
  $effect(() => {
    selected = app.service?.strategy ?? '';
  });

  // Absent when the strategy bundle has no YouTube video modes.
  const youtube = $derived(app.data?.youtube_ws);
  const autoSwitch = $derived(app.data?.auto_switch);
  let youtubeMode = $state('');
  $effect(() => {
    youtubeMode = youtube?.mode ?? '';
  });
  function youtubeLabel(id: string) {
    const name = id === 'disabled' ? 'Выключен' : id;
    return id === youtube?.default ? `${name} (по умолчанию)` : name;
  }

  const themes: { id: ThemeChoice; label: string; icon: string }[] = [
    { id: 'dark', label: 'Тёмная', icon: 'moon' },
    { id: 'light', label: 'Светлая', icon: 'sun' },
    { id: 'system', label: 'Как в системе', icon: 'monitor' },
  ];

  const updates = $derived.by(() => {
    const b = app.bundle;
    if (!b) return { value: '—', text: 'Станет известно, когда служба ответит' };
    if (!b.updates_enabled) return { value: 'Выключены', text: 'Используются стратегии из установщика' };
    return { value: b.error ? 'Ошибка' : 'Включены', text: b.error ?? bundleLine(b) };
  });

  // A fresh service snapshot must not override a manual toggle. Only a
  // transition into a failed update needs to reveal the error automatically.
  const updateFailed = $derived(updates.value === 'Ошибка');
  let showUpdates = $state(untrack(() => updateFailed));
  $effect(() => {
    if (updateFailed) showUpdates = true;
  });

  async function submitDomain(e: SubmitEvent) {
    e.preventDefault();
    if (await app.addDomain(domain)) domain = '';
  }
</script>

{#snippet toggle(label: string, checked: boolean, pending: boolean, disabled: boolean, change: () => void)}
  <button class="switch" role="switch" aria-label={label} aria-checked={checked} aria-busy={pending}
    disabled={disabled || pending} onclick={change}>
    <span></span>
  </button>
{/snippet}

<header class="page-h">
  <h1 class="h1">Настройки</h1>
</header>

<div class="set page-columns">
  <div class="col">
    <section class="panel rows" aria-labelledby="access-title">
      <h2 class="h2" id="access-title"><Icon name="layers" size={19} />Обход блокировок</h2>
      <div class="row">
        <div>
          <h3 class="row-k" id="strategy-label">Стратегия</h3>
          <p class="row-d">Как открывать заблокированные сайты</p>
        </div>
        <span class="select">
          <select
            aria-labelledby="strategy-label"
            bind:value={selected}
            disabled={!app.installed || app.busy}
            onchange={() => app.setStrategy(selected)}
          >
            <option value="" disabled>Выберите стратегию</option>
            {#each app.data?.strategies ?? [] as s (s.id)}
              <option value={s.id} disabled={!s.supported}>{s.name}{s.supported ? '' : ' (несовместима)'}</option>
            {/each}
          </select>
          <Icon name="chevron" size={15} />
        </span>
      </div>
      {#if youtube}
        <div class="row">
          <div>
            <h3 class="row-k" id="youtube-label">Режим видео YouTube</h3>
            <p class="row-d">Смените режим, если ролики не запускаются.</p>
          </div>
          <span class="select">
            <select
              aria-labelledby="youtube-label"
              bind:value={youtubeMode}
              disabled={!app.installed || app.busy}
              onchange={() => app.setYoutubeWs(youtubeMode)}
            >
              {#each youtube.modes as id (id)}
                <option value={id}>{youtubeLabel(id)}</option>
              {/each}
            </select>
            <Icon name="chevron" size={15} />
          </span>
        </div>
      {/if}
      {#if autoSwitch !== undefined}
        <div class="row">
          <div>
            <h3 class="row-k">Автопереключение <span class="beta-tag">Эксперимент</span></h3>
            <p class="row-d">Если сайт трижды за минуту не откроется, Iolit попробует другой способ только для него.</p>
            {#if autoSwitch}<p class="row-d">При слабом сигнале возможны лишние переключения.</p>{/if}
          </div>
          {@render toggle('Автопереключение', !!autoSwitch, app.pending === 'auto', !installed || app.busy, () => app.setAutoSwitch(!autoSwitch))}
        </div>
      {/if}
      <div class="row">
        <div>
          <h3 class="row-k">Защищённый DNS</h3>
          <p class="row-d">
            {#if !dns?.supported}
              {web ? 'Настраивается на роутере.' : app.service?.platform === 'linux'
                ? 'Настраивается в параметрах сети Linux.' : app.service?.platform === 'macos'
                ? 'Откройте раздел «Сеть» в настройках macOS.' : 'Для всей системы доступен в Windows 11.'}
            {:else if dns.enabled}
              {dns.provider ?? 'Публичный DNS'} через HTTPS. Выключите, чтобы вернуть прежние настройки.
            {:else}
              Защищает от подмены адресов сайтов.
            {/if}
          </p>
        </div>
        {#if dns?.supported}
          {@render toggle('Защищённый DNS', dns.enabled, app.pending === 'dns', !installed || app.busy, () => app.setSecureDns(!dns?.enabled))}
        {:else}
          <span class="value">Системный</span>
        {/if}
      </div>
      <details bind:open={showUpdates}>
        <summary><Icon name="chevron" size={16} />Запуск и обновления</summary>
        <div class="row">
          <h3 class="row-k">После перезапуска {web ? 'роутера' : 'компьютера'}</h3>
          <span class="value">Как до выключения</span>
        </div>
        <div class="row">
          <div>
            <h3 class="row-k">Обновления стратегий</h3>
            <p class="row-d">{updates.text}</p>
          </div>
          <span class="value" class:bad={updates.value === 'Ошибка'}>{updates.value}</span>
        </div>
      </details>
    </section>

    {#if !web}
      <section class="panel rows" aria-labelledby="tg-title">
        <div class="row head-row">
          <h2 class="h2" id="tg-title"><Icon name="send" size={19} />Прокси для Telegram</h2>
          {@render toggle('Прокси для Telegram', !!tg?.enabled, app.pending === 'telegram', !installed || app.pending !== null, () => app.setTelegram(!tg?.enabled))}
        </div>
        {#if tg?.error}<p class="row-d bad">{tg.error}</p>{/if}
        {#if tg?.running}
          <p class="sub" role="status">
            {#if tg.active}
              Работает · {tg.active} {plural(tg.active, 'соединение', 'соединения', 'соединений')}
            {:else}
              Откройте Telegram и подтвердите подключение.
            {/if}
          </p>
          <div class="actions">
            <button class="btn sm" onclick={app.openTelegram}><Icon name="send" size={15} />Открыть в Telegram</button>
            <button class="btn sm ghost" onclick={app.copyTelegramLink}><Icon name="copy" size={15} />Копировать ссылку</button>
          </div>
          <p class="row-d">Перед выключением отключите прокси в Telegram.</p>
          <details>
            <summary><Icon name="chevron" size={16} />Подключение и статистика</summary>
            <p class="row-d">Если Telegram не открылся, отправьте ссылку в «Избранное» и нажмите на неё. Изменить прокси можно в разделе «Настройки» → «Продвинутые настройки» → «Тип соединения».</p>
            <p class="row-d num">Порт 1443 · WebSocket {tg.websocket} · напрямую {tg.direct} · не удалось {tg.failed}</p>
          </details>
        {:else}
          <p class="sub">{tg?.enabled && !tg.error ? 'Запускаем прокси…' : 'Работает на этом компьютере даже при выключенном обходе.'}</p>
        {/if}
      </section>
    {/if}

    <details class="panel logs" bind:open={showLogs}>
      <summary class="h2"><Icon name="terminal" size={19} />Журнал службы<Icon name="chevron" size={16} /></summary>
      {#if showLogs}
        <p class="sub">Последние 80 строк. Перед отправкой проверьте, нет ли личных данных и сетевых адресов.</p>
        <div class="log-scroll scroll-host" use:scrollbars={{ horizontal: true }}>
          <pre class="log" aria-label="Строки журнала">{app.logLines.join('\n') ||
              (app.installed ? 'Журнал пуст.' : 'Журнал появится, когда служба будет установлена.')}</pre>
        </div>
        <div class="log-actions">
          <button class="btn sm" disabled={!app.installed} onclick={app.loadLogs}>
            <Icon name="refresh" size={15} />Обновить
          </button>
          <button class="btn sm ghost" disabled={!app.logLines.length} onclick={app.copyLogs}>
            <Icon name="copy" size={15} />Копировать
          </button>
        </div>
      {/if}
    </details>
  </div>

  <div class="col">
    <section class="panel sites" aria-labelledby="domains-title" bind:this={domainSection}>
      <div class="head-row">
        <h2 class="h2" id="domains-title"><Icon name="globe" size={19} />Свои сайты</h2>
        {#if app.domains.length}<span class="value num">{app.domains.length} {plural(app.domains.length, 'сайт', 'сайта', 'сайтов')}</span>{/if}
      </div>
      <p class="sub">Поддомены добавятся автоматически.</p>
      <form class="field-row" onsubmit={submitDomain}>
        <input
          bind:this={domainInput}
          aria-label="Домен сайта"
          placeholder="example.com"
          bind:value={domain}
          maxlength={253}
          required
          autocomplete="off"
          spellcheck="false"
        />
        <button class="btn" type="submit" disabled={!app.installed || app.busy || app.domainBusy || !domain.trim()}>
          <Icon name="plus" size={15} />Добавить
        </button>
      </form>
      {#if app.domains.length}
        <div class="domains-scroll scroll-host" use:scrollbars>
          <ul class="domains">
            {#each app.domains as d (d)}
              <li class:fresh={d === app.lastDomain}>
                <span class="dom-name">{d}</span>
                {#if d === app.lastDomain}<span class="fresh-tag">добавлен</span>{/if}
                <button
                  class="icon-btn"
                  type="button"
                  aria-label={`Удалить ${d}`}
                  title="Удалить из списка"
                  disabled={app.busy || app.domainBusy}
                  onclick={() => app.removeDomain(d)}
                >
                  <Icon name="close" size={14} />
                </button>
              </li>
            {/each}
          </ul>
        </div>
      {:else}
        <p class="count">Пока действуют только встроенные списки.</p>
      {/if}
    </section>

    <section class="panel rows look" aria-labelledby="look-title">
      <div class="row head-row">
        <h2 class="h2" id="look-title"><Icon name="pipette" size={19} />Оформление</h2>
        {#if appearance.custom}
          <button class="link" onclick={appearance.reset}>Сбросить оформление</button>
        {/if}
      </div>
      <div class="row">
        <div>
          <h3 class="row-k" id="theme-label">Тема</h3>
          {#if appearance.bg}<p class="row-d">Сейчас тему задаёт свой цвет фона</p>{/if}
        </div>
        <div class="seg" role="radiogroup" aria-labelledby="theme-label" bind:this={seg}>
          <span
            class="seg-pill"
            class:show={plate.show}
            class:ready={plate.ready}
            style:width="{plate.w}px"
            style:transform="translateX({plate.x}px)"
            aria-hidden="true"
          ></span>
          {#each themes as t (t.id)}
            <button
              role="radio"
              aria-checked={!appearance.bg && theme.choice === t.id}
              class:on={!appearance.bg && theme.choice === t.id}
              onclick={() => theme.set(t.id)}
            >
              <Icon name={t.icon} size={14} />{t.label}
            </button>
          {/each}
        </div>
      </div>
      <div class="row">
        <div>
          <h3 class="row-k">Цвет фона</h3>
        </div>
        <ColorPicker
          label="Цвет фона"
          value={appearance.bg}
          fallback={theme.resolved === 'light' ? '#ffffff' : DEFAULT_BG}
          presets={BG_PRESETS}
          onchange={appearance.setBg}
        />
      </div>
      <div class="row">
        <div>
          <h3 class="row-k">Основной цвет</h3>
          <p class="row-d">Панель включённого обхода{appearance.icon ? '' : ' и кристалл Iolit'}</p>
        </div>
        <ColorPicker
          label="Основной цвет"
          value={appearance.primary}
          fallback={DEFAULT_PRIMARY}
          presets={PRIMARY_PRESETS}
          against={appearance.surface(theme.resolved)}
          onchange={appearance.setPrimary}
        />
      </div>
      <div class="row">
        <div>
          <h3 class="row-k">Цвет акцента</h3>
          <p class="row-d">Кнопки, ссылки и выделение</p>
        </div>
        <ColorPicker
          label="Цвет акцента"
          value={appearance.accent}
          fallback={DEFAULT_ACCENT}
          presets={ACCENT_PRESETS}
          against={appearance.surface(theme.resolved)}
          onchange={appearance.setAccent}
        />
      </div>
      <div class="row">
        <div>
          <h3 class="row-k">Шрифт интерфейса</h3>
        </div>
        <FontPicker value={appearance.font} onchange={appearance.setFont} />
      </div>
      <div class="row">
        <div class="icon-row">
          <span class="icon-preview"><Mark size={36} /></span>
          <div>
            <h3 class="row-k">Значок</h3>
            <p class="row-d">В шапке, на панели задач и в трее</p>
            {#if appearance.storageError}<p class="row-d bad">{appearance.storageError}</p>{/if}
          </div>
        </div>
        <div class="icon-actions">
          {#if appearance.icon}
            <button class="btn sm ghost" onclick={() => appearance.setIcon(null)}>Убрать</button>
          {/if}
          <button class="btn sm" onclick={() => (cropping = true)}>
            <Icon name="upload" size={15} />{appearance.icon ? 'Заменить' : 'Загрузить'}
          </button>
        </div>
      </div>
    </section>
  </div>
  {#if cropping}
    <IconCropper
      onsave={(png) => {
        appearance.setIcon(png);
        cropping = false;
      }}
      onclose={() => (cropping = false)}
    />
  {/if}
  <div class="bottom">
    <footer class="about">
      <Mark size={22} />
      <div>
        <p class="about-t">Iolit {app.data?.version ?? ''}</p>
        <p class="about-d">GPLv3 · У компонентов свои лицензии.</p>
      </div>
    </footer>
    <p class="privacy sub"><Icon name="lock" size={15} />Телеметрия выключена. Отчёты сохраняются по запросу.</p>
  </div>
</div>

<style>
  .set {
    row-gap: 36px;
  }
  .col {
    display: grid;
    gap: 32px;
    min-width: 0;
    grid-template-columns: minmax(0, 1fr);
    align-items: start;
  }
  .h2, .privacy, summary, .head-row, .bottom {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .head-row, .bottom {
    justify-content: space-between;
    flex-wrap: wrap;
  }
  .bottom {
    grid-column: 1 / -1;
    border-top: 1px solid var(--line);
    padding-top: 20px;
    gap: 16px;
  }
  .h2 :global(svg:first-child) { color: var(--g-text); }
  .rows > .h2, .head-row { min-height: 28px; margin-bottom: 8px; }
  .actions { margin: 14px 0; }
  .rows .row:not(.head-row) {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 10px 20px;
    padding: 14px 0;
  }
  .row + .row, .row + details { border-top: 1px solid var(--line); }
  .head-row + .row { border-top: 0; }
  .rows details { margin-top: 4px; }
  summary {
    list-style: none;
    cursor: pointer;
    padding: 12px 0;
    font-weight: 500;
  }
  summary::-webkit-details-marker { display: none; }
  summary:hover { color: var(--g-text); }
  summary :global(svg:last-child) { transform: rotate(-90deg); }
  details[open] summary :global(svg:last-child) { transform: none; }
  .logs summary { padding: 0; font-weight: 600; }
  .logs summary :global(svg:last-child) { margin-left: auto; }
  .logs .sub { margin: 12px 0; }
  .switch {
    width: 42px;
    height: 24px;
    border: 0;
    padding: 3px;
    border-radius: 20px;
    background: var(--text-3);
    transition: background-color .16s;
  }
  .switch span {
    display: block;
    width: 18px;
    height: 18px;
    background: var(--bg);
    border-radius: 50%;
    transition: transform .16s ease-out;
  }
  .switch[aria-checked=true] { background: var(--g); }
  .switch[aria-checked=true] span { transform: translateX(18px); background: var(--on-g); }
  .switch:disabled { opacity: .55; }
  .switch:focus-visible { outline-color: var(--g-text); }
  .sites {
    background: var(--panel);
    border-radius: 16px;
    padding: 20px;
  }
  .sites input { background: var(--raise); }
  .look { container-type: inline-size; }
  .look .row:not(.head-row) { padding-block: 10px; }
  .seg { flex-wrap: nowrap; }
  .seg button { padding: 0 9px; white-space: nowrap; }
  @container (max-width: 420px) {
    .look .row:has(.seg) { grid-template-columns: 1fr; }
    .seg button { flex: 1; justify-content: center; padding-inline: 5px; }
  }
  @container (max-width: 305px) {
    .seg button :global(svg) { display: none; }
  }
  .row-k {
    font-size: 14px;
    font-weight: 500;
  }
  .row-d {
    margin-top: 3px;
    max-width: 55ch;
    overflow-wrap: anywhere;
    font-size: 13px;
    line-height: 1.45;
    color: var(--text-2);
  }
  .value {
    font-size: 13px;
    font-weight: 500;
    color: var(--text-2);
    white-space: nowrap;
  }
  .value.bad {
    color: var(--red);
  }

  .icon-row {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .icon-preview {
    width: 44px;
    height: 44px;
    flex: none;
    display: grid;
    place-items: center;
  }
  .icon-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
  }
  .row-d.bad {
    color: var(--red);
  }


  .select {
    width: var(--control-width);
    min-width: 0;
    position: relative;
    display: flex;
    align-items: center;
  }
  .select select {
    appearance: none;
    width: 100%;
    max-width: 100%;
    padding-right: 34px;
    text-overflow: ellipsis;
    cursor: pointer;
  }
  .select :global(svg) {
    position: absolute;
    right: 10px;
    color: var(--text-2);
    pointer-events: none;
  }

  .field-row {
    display: flex;
    gap: 8px;
    margin: 16px 0 8px;
  }
  .field-row input {
    flex: 1;
    min-width: 0;
  }
  .count {
    margin-top: 12px;
    font-size: 13px;
    color: var(--text-3);
  }
  .domains {
    list-style: none;
    max-height: 190px;
    overflow: hidden auto;
  }
  .domains-scroll {
    margin: 0;
    border-radius: 8px;
    overflow: hidden;
    min-width: 0;
  }
  .domains li {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 38px;
    padding: 0 4px;
    font-size: 14px;
  }
  .domains li + li { border-top: 1px solid var(--line); }
  .domains li.fresh {
    background: var(--g-soft);
  }
  .dom-name {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .beta-tag {
    margin-left: 6px;
    font-size: 12px;
    font-weight: 400;
    color: var(--text-2);
    white-space: nowrap;
  }
  .fresh-tag {
    flex: none;
    white-space: nowrap;
    font-size: 12px;
    color: var(--g-text);
  }
  .domains .icon-btn {
    flex: none;
  }

  .log-scroll {
    margin: 0;
    border-radius: 10px;
    background: var(--log-bg);
  }
  .log {
    margin: 0;
    padding: 12px 14px;
    max-height: 220px;
    overflow: auto;
    font-family: var(--mono);
    font-size: 12px;
    line-height: 1.75;
    color: var(--text-2);
    white-space: pre;
  }
  .log-actions {
    display: flex;
    gap: 8px;
    padding: 12px 0;
  }

  .about {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 2px 4px 0;
  }
  .about-t {
    font-size: 13px;
    font-weight: 500;
  }
  .about-d {
    margin-top: 2px;
    font-size: 12px;
    color: var(--text-3);
  }

  @media (max-width: 1000px) {
    .set { gap: 32px; }
  }
  @media (max-width: 640px) {
    .rows .row:has(.select), .rows .row:has(.seg) { grid-template-columns: minmax(0, 1fr); }
    .select { width: 100%; }
    .icon-actions { flex-direction: column; }
  }
</style>
