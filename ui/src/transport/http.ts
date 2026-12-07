// Router web interface: the same commands as the window, sent with POST /api
// to the service that served this page. The access token arrives once in the
// link from `iolitctl web` (http://router:8089/#<token>); the fragment never
// reaches the server. It is kept in this browser and sent as a Bearer header.
import type { Command, Transport } from './index';

const KEY = 'iolit-web-token';
/** Safe to send twice; anything that changes state is sent once. */
const READS: ReadonlySet<Command> = new Set(['snapshot', 'domains', 'logs', 'report']);
const NO_ACCESS = 'Нет доступа. На роутере выполните iolitctl web и откройте ссылку оттуда. [WEB-TOKEN]';

/** Commands of the desktop window that do not exist for a router. */
const DESKTOP_ONLY: Partial<Record<Command, string>> = {
  install_service: 'Службу на роутер ставит install.sh из архива для OpenWrt.',
  open_telegram: 'Прокси для Telegram на роутере пока не поддерживается.',
  export_report: 'Отчёт с роутера сохраняется кнопкой в браузере.',
};

function token(): string | null {
  const fromLink = location.hash.slice(1);
  if (/^[0-9a-f]{64}$/.test(fromLink)) {
    try {
      localStorage.setItem(KEY, fromLink);
    } catch {
      // Private mode: the token lives only as long as this page.
    }
    // Keep the key out of the address bar, history and bookmarks.
    history.replaceState(null, '', location.pathname + location.search);
    remembered = fromLink;
  }
  if (remembered) return remembered;
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}
let remembered: string | null = null;

// Errors are thrown as plain strings, as Tauri's invoke does, so the store
// shows them the same way in the window and in the browser.
export const httpTransport: Transport = {
  async call<T>(command: Command, args?: Record<string, unknown>): Promise<T> {
    const refusal = DESKTOP_ONLY[command];
    if (refusal) throw refusal;
    const key = token();
    if (!key) throw NO_ACCESS;
    const send = () =>
      fetch('/api', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${key}` },
        body: JSON.stringify(args ? { cmd: command, args } : { cmd: command }),
        cache: 'no-store',
      });
    let response: Response;
    try {
      response = await send().catch((e) => (READS.has(command) ? send() : Promise.reject(e)));
    } catch {
      throw 'Роутер не отвечает. Проверьте, что устройство в домашней сети.';
    }
    if (response.status === 401) {
      remembered = null;
      try {
        localStorage.removeItem(KEY);
      } catch {
        // Nothing stored.
      }
      throw NO_ACCESS;
    }
    if (!response.ok) throw `Роутер ответил ошибкой ${response.status}`;
    const reply = (await response.json()) as { ok: boolean; data?: T; error?: string };
    if (!reply.ok) throw reply.error ?? 'Неизвестная ошибка';
    return reply.data as T;
  },
};
