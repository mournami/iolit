import { httpTransport } from './http';
import { tauriTransport } from './tauri';
import type { DaemonCommand } from '../generated/api';

export type Command = DaemonCommand['cmd'] | 'install_service' | 'export_report' | 'open_telegram';
export interface Transport {
  call<T>(command: Command, args?: Record<string, unknown>): Promise<T>;
}

export const tauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
/** `npm run dev` with `?demo`: plausible data instead of the service. Never in a build. */
export const demo = import.meta.env.DEV && typeof location !== 'undefined' && new URLSearchParams(location.search).has('demo');
/**
 * The router's web interface: this page was served by `zapretd --web`. Only
 * a release build in a plain browser; development stays on `?demo`.
 */
export const web = !tauri && !import.meta.env.DEV && typeof location !== 'undefined' && location.protocol === 'http:';
export const native = tauri || demo || web;
const unavailable: Transport = {
  async call() {
    throw new Error('Откройте приложение Iolit. Браузерный просмотр не управляет системой.');
  },
};
const demoTransport: Transport = {
  async call(command, args) {
    return (await import('./demo')).demoTransport.call(command, args);
  },
};

// HTTP only for the router page, whose server checks the token (see `http.ts`).
export const transport: Transport = tauri ? tauriTransport : demo ? demoTransport : web ? httpTransport : unavailable;
