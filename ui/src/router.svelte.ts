import { routerCall, type RouterView, type RouterCommand, type RouterPhase } from './router-api';

// The page is recreated on navigation. Keep operations and non-secret fields
// in the window, while the password input belongs only to the mounted form.
const start = (): RouterView => ({ phase: 'connect', error: '', info: null });
const working: Partial<Record<RouterCommand, RouterPhase>> = {
  router_check: 'checking', router_recheck: 'checking', router_install: 'installing', router_setup: 'configuring', router_uninstall: 'removing',
};

type Platform = 'openwrt' | 'keenetic' | 'entware';
const addressKey = 'iolit.router.address';

function lastRouter(): { host: string; port: number; platform: Platform } | null {
  try {
    const value = JSON.parse(localStorage.getItem(addressKey) ?? 'null');
    if (typeof value?.host !== 'string' || !Number.isInteger(value.port) || value.port < 1 || value.port > 65535) return null;
    const octets = value.host.split('.');
    if (octets.length !== 4 || !octets.every((n: string) => /^(0|[1-9]\d{0,2})$/.test(n) && Number(n) <= 255)) return null;
    const [a, b] = octets.map(Number);
    if (a === 10 || a === 127 || (a === 192 && b === 168) || (a === 172 && b >= 16 && b <= 31)) {
      return { host: value.host, port: value.port, platform: value.platform === 'keenetic' || value.platform === 'entware' ? value.platform : 'openwrt' };
    }
  } catch { /* Storage is optional. */ }
  return null;
}

class RouterState {
  view = $state<RouterView>(start());
  host = $state('');
  port = $state(22);
  platform = $state<Platform>('openwrt');

  choosePlatform(value: string) {
    this.platform = value === 'keenetic' || value === 'entware' ? value : 'openwrt';
    this.port = this.platform === 'keenetic' ? 222 : 22;
    this.useKey = false;
    this.error = this.view.error = '';
  }

  useKey = $state(false);
  advanced = $state(false);
  suggested = $state(false);
  remembered = $state(false);
  gateways = $state<string[]>([]);
  finding = $state(true);
  pending = $state<RouterCommand | null>(null);
  error = $state('');
  #started = false;

  get phase() {
    if (this.pending === 'router_install' && this.view.phase === 'configuring') return 'configuring';
    return (this.pending && working[this.pending]) || this.view.phase;
  }
  get busy() {
    return !!this.pending || ['checking', 'installing', 'configuring', 'removing'].includes(this.phase);
  }

  clearAddress() {
    try { localStorage.removeItem(addressKey); } catch { /* Storage may be disabled. */ }
    this.chooseGateway(this.gateways[0] ?? '');
  }

  chooseGateway(host: string) {
    this.host = host;
    this.port = this.platform === 'keenetic' ? 222 : 22;
    this.useKey = this.remembered = false;
    this.suggested = !!host;
  }

  async init() {
    if (this.#started) return;
    this.#started = true;
    this.finding = true;
    try {
      // Only a reload of the webview can leave us without the original promise.
      do {
        const saved = await routerCall<RouterView>('router_state');
        this.view = { ...saved, phase: saved.phase || 'connect' };
        if (this.busy) await new Promise(resolve => setTimeout(resolve, 750));
      } while (this.busy);
      const last = lastRouter();
      if (last && !this.host) {
        this.host = last.host;
        this.port = last.port;
        this.platform = last.platform;
        this.remembered = true;
      }
      if (this.view.info) this.host = this.view.info.address;
      if (!this.view.info) {
        this.gateways = [...new Set(await routerCall<string[]>('router_discover').catch(() => []))];
        if (!this.host && this.gateways[0]) this.chooseGateway(this.gateways[0]);
      }
    } catch (e) {
      this.error = String(e);
      this.view = start();
      this.#started = false;
    } finally {
      this.finding = false;
    }
  }

  async run(command: Exclude<RouterCommand, 'router_state' | 'router_discover'>, args?: Record<string, unknown>) {
    if (this.busy || this.finding) return;
    this.pending = command;
    this.error = '';
    this.view.error = '';
    // Installation and automatic setup run under one native lock. The
    // observer only reads progress and never repeats a mutating command.
    let observing = command === 'router_install' && !!args?.autoSetup;
    const observe = async () => {
      if (!observing) return;
      try {
        const status = await routerCall<RouterView>('router_state');
        if (observing && status.phase === 'configuring') {
          this.view = status;
          return;
        }
      } catch { /* The original command still owns the final result. */ }
      if (observing) timer = setTimeout(observe, 750);
    };
    let timer = observing ? setTimeout(observe, 750) : undefined;
    try {
      const result = await routerCall<RouterView | null>(command, args);
      if (command === 'router_forget') {
        this.view = start();
      } else if (result?.phase) {
        this.view = result;
        if ((command === 'router_check' || command === 'router_recheck') && result.phase === 'ready' && result.info && (result.info.ready || result.info.installed)) {
          this.host = result.info.address;
          this.suggested = false;
          try {
            localStorage.setItem(addressKey, JSON.stringify({ host: this.host, port: this.port, platform: this.platform }));
            this.remembered = true;
          } catch { /* The current session works without persistent storage. */ }
        }
      }
    } catch (e) {
      this.error = String(e);
    } finally {
      observing = false;
      clearTimeout(timer);
      this.pending = null;
    }
  }
}

export const router = new RouterState();
