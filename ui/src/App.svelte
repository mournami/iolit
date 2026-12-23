<script lang="ts">
  import { getAbortSignal, onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import { demo, tauri } from './transport';
  import Icon from './Icon.svelte';
  import { app, type Page } from './store.svelte';
  import { theme } from './theme.svelte';
  import { scrollbars } from './scrollbars';
  import { appearance, DEFAULT_PRIMARY } from './appearance.svelte';
  import { markUrl } from './brandMark';
  import { applyWindowIcon } from './windowIcon';
  import CodeTag from './components/CodeTag.svelte';
  import Mark from './components/Mark.svelte';
  import { splitCode } from './codes';
  import Overview from './components/Overview.svelte';
  import Settings from './components/Settings.svelte';
  import WindowControls from './components/WindowControls.svelte';
  import RouterWizard from './components/RouterWizard.svelte';

  // Windows and Linux use the application title row and window controls.
  const ownFrame = tauri && /Windows|Linux/.test(navigator.userAgent);

  const errorText = $derived(splitCode(app.visibleError));

  const pages: { id: Page; label: string; icon: string }[] = [
    { id: 'overview', label: 'Главная', icon: 'home' },
    ...(tauri || demo ? [{ id: 'router' as const, label: 'Роутер', icon: 'router' }] : []),
    { id: 'settings', label: 'Настройки', icon: 'settings' },
  ];

  let viewport: HTMLElement;
  $effect(() => {
    app.page;
    viewport.scrollTop = 0;
  });
  // The plate behind the active tab slides to the tab chosen.
  let tabs: HTMLElement | undefined = $state();
  let plate = $state({ x: 0, w: 0, ready: false });
  function movePlate() {
    const on = tabs?.querySelector<HTMLElement>('button.on');
    if (!tabs || !on) return;
    // The plate and button share a positioned parent and layout coordinates.
    plate.x = on.offsetLeft;
    plate.w = on.offsetWidth;
  }
  $effect(() => {
    app.page;
    movePlate();
    // No slide on the first paint, only when the tab changes.
    requestAnimationFrame(() => (plate.ready = true));
  });

  // Keep the picker responsive. Only send the settled icon across native IPC.
  let favicon = $state('');
  $effect(() => {
    const icon = appearance.icon;
    const primary = icon ? null : appearance.primary;
    const signal = getAbortSignal();
    const timer = setTimeout(() => {
      const url = icon ?? markUrl(primary ?? DEFAULT_PRIMARY);
      if (tauri) void applyWindowIcon(url, !!icon, signal);
      else favicon = url;
    }, 140);
    return () => clearTimeout(timer);
  });

  onMount(() => {
    void app.refresh();
    // No polling while the window is minimised: nothing shows the state, and
    // the service keeps running without the window. It catches up on return.
    const timer = setInterval(() => {
      if (!document.hidden) void app.refresh();
    }, 2000);
    const onVisible = () => {
      if (!document.hidden) void app.refresh();
    };
    document.addEventListener('visibilitychange', onVisible);
    // Tab widths change once the font is loaded or the window is resized.
    void document.fonts?.ready.then(movePlate);
    // A user-selected font can change individual tab widths after initial load.
    const observer = new ResizeObserver(movePlate);
    tabs?.querySelectorAll('button').forEach(button => observer.observe(button));
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisible);
      observer.disconnect();
    };
  });
</script>

<svelte:head>
  <title>Iolit</title>
  {#if favicon}<link rel="icon" href={favicon} />{/if}
</svelte:head>

<div class="shell">
  <header class="topbar" data-tauri-drag-region>
    <div class="brand" data-tauri-drag-region>
      <Mark size={24} /><span class="brand-word" data-tauri-drag-region>iolit</span>
    </div>
    <nav class="tabs" aria-label="Разделы" bind:this={tabs}>
      <span
        class="plate"
        class:ready={plate.ready}
        style:width="{plate.w}px"
        style:transform="translateX({plate.x}px)"
        aria-hidden="true"
      ></span>
      {#each pages as p (p.id)}
        <button
          class:on={app.page === p.id}
          aria-current={app.page === p.id ? 'page' : undefined}
          onclick={() => (app.page = p.id)}
        >
          <Icon name={p.icon} size={16} />{p.label}
        </button>
      {/each}
    </nav>
    <div class="grow" data-tauri-drag-region></div>
    <button
      class="icon-btn"
      aria-label={theme.resolved === 'dark' ? 'Светлая тема' : 'Тёмная тема'}
      title={theme.resolved === 'dark' ? 'Светлая тема' : 'Тёмная тема'}
      onclick={theme.flip}
    >
      <Icon name={theme.resolved === 'dark' ? 'sun' : 'moon'} size={16} />
    </button>
    {#if ownFrame}<WindowControls />{/if}
  </header>

  <div class="main-scroll scroll-host" use:scrollbars>
    <main bind:this={viewport} class="main" class:edge={app.page === 'overview'}>
      <div class="page">
        {#if app.page !== 'router' && app.visibleError}
          <div class="alert bad" role="alert">
            <Icon name="alert" size={16} />
            <p>{errorText.text}{#if errorText.code}<CodeTag code={errorText.code} />{/if}</p>
            <button class="icon-btn" aria-label="Закрыть сообщение об ошибке" onclick={app.dismissError}>
              <Icon name="close" size={14} />
            </button>
          </div>
        {/if}
        {#if app.page !== 'router' && app.notice}
          <div class="alert good" role="status">
            <Icon name="check" size={16} />
            <p>{app.notice}</p>
            <button class="icon-btn" aria-label="Закрыть уведомление" onclick={() => (app.notice = '')}>
              <Icon name="close" size={14} />
            </button>
          </div>
        {/if}

        <!-- Keep text at its final pixel position during page changes. -->
        {#key app.page}
          <div class="view" in:fade={{ duration: 160 }}>
            {#if app.page === 'overview'}
              <Overview />
            {:else if app.page === 'settings'}
              <Settings />
            {:else if tauri || demo}
              <RouterWizard />
            {/if}
          </div>
        {/key}
      </div>
    </main>
  </div>
</div>

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }

  .topbar {
    height: 52px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 12px 0 20px;
    user-select: none;
  }
  /* Room for the macOS window buttons drawn over the bar. */
  :global(:root[data-platform='macos']) .topbar {
    padding-left: 100px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-right: 24px;
  }
  .brand-word {
    font-family: var(--display);
    font-size: 18px;
    line-height: 24px;
    font-weight: 600;
  }
  .tabs {
    position: relative;
    display: flex;
    gap: 2px;
  }
  .plate {
    position: absolute;
    top: 0;
    left: 0;
    height: 32px;
    border-radius: 8px;
    background: var(--raise-2);
    pointer-events: none;
    opacity: 0;
  }
  .plate.ready {
    opacity: 1;
    transition: transform 0.26s cubic-bezier(0.3, 0.7, 0.2, 1), width 0.26s cubic-bezier(0.3, 0.7, 0.2, 1);
  }
  .tabs button {
    position: relative;
    height: 32px;
    padding: 0 12px 0 10px;
    border-radius: 8px;
    border: 0;
    background: none;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
    font-weight: 500;
    color: var(--text-2);
    transition: background-color 0.15s, color 0.15s;
  }
  .tabs button:hover:not(.on) {
    color: var(--text);
    background: var(--hover);
  }
  .tabs button.on {
    color: var(--text);
  }
  .grow {
    flex: 1;
  }
  .view {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  /* The page scrolls inside the window; the top bar stays. */
  .main-scroll {
    flex: 1;
    min-height: 0;
  }
  /* Keep the same content origin on pages with and without a scrollbar. */
  .main:not(.edge) { scrollbar-gutter: stable; }
  .main-scroll:has(> :global(.os-scrollbar-vertical.os-scrollbar-visible)),
  .main-scroll:has(> .main:not(.edge)):has(> :global(.os-scrollbar-vertical)) {
    padding-inline-end: var(--scrollbar-size);
  }
  .main {
    width: 100%;
    height: 100%;
    overflow: hidden auto;
    padding: 16px 40px 48px;
  }
  .page {
    max-width: 1680px;
    margin-inline: auto;
    display: flex;
    flex-direction: column;
  }
  .main.edge {
    padding: 8px 20px 20px;
  }
  .main.edge .page {
    max-width: none;
    margin-inline: 0;
  }

  @media (max-width: 760px) {
    .brand {
      margin-right: 8px;
    }
    .brand-word {
      display: none;
    }
    .tabs button {
      padding-inline: 8px;
      gap: 6px;
    }
    .main {
      padding: 12px 16px 24px;
    }
    .main:not(.edge) :global(.band) {
      margin-inline: -16px;
    }
  }
</style>
