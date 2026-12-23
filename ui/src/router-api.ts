import { invoke } from '@tauri-apps/api/core';
import { demo, tauri } from './transport';

export interface RouterInfo {
  entware: boolean;
  address: string;
  model: string;
  release: string;
  arch: string;
  installed: string | null;
  saved: boolean;
  needs_internet: boolean;
  available: string | null;
  update: boolean;
  checks: { label: string; ok: boolean; detail: string }[];
  ready: boolean;
}
export type RouterPhase = 'connect' | 'checking' | 'ready' | 'installing' | 'installed' | 'configuring' | 'done' | 'removing' | 'removed';
export interface RouterView { phase: RouterPhase; error: string; info: RouterInfo | null; setup?: { changed: boolean; enabled: boolean; notice: string | null } | null }
export type RouterCommand = 'router_discover' | 'router_state' | 'router_check' | 'router_recheck' | 'router_install' | 'router_uninstall' | 'router_setup' | 'router_open' | 'router_forget';

// Browser previews cannot reach SSH. Demo responses exist only in development.
let preview: RouterView = { phase: 'connect', error: '', info: null };
export async function routerCall<T>(command: RouterCommand, args?: Record<string, unknown>): Promise<T> {
  if (tauri) return invoke<T>(command, args);
  if (!demo) {
    throw new Error('Установка на роутер доступна в приложении Iolit на компьютере');
  }
  if (command === 'router_discover') return ['192.168.1.1'] as T;
  if (command === 'router_forget') preview = { phase: 'connect', error: '', info: null };
  if (command === 'router_uninstall') preview = { phase: 'removed', error: '', info: null };
  if (command === 'router_check') {
    await new Promise(resolve => setTimeout(resolve, 600));
    preview = { phase: 'ready', error: '', info: {
      entware: !!args?.entware, address: String(args?.host), model: 'Роутер · демонстрация', release: args?.entware ? '5.10' : '25.12.6', arch: 'aarch64', installed: null, saved: false, needs_internet: false, available: '0.7.0', update: false, ready: true,
      checks: [
        { label: 'Доступ администратора', ok: true, detail: 'Подключение к роутеру по SSH' },
        { label: 'Системные компоненты', ok: true, detail: 'Фаервол и менеджер пакетов доступны' },
        { label: 'Сборка Iolit', ok: true, detail: 'Подобрана для процессора роутера' },
        { label: 'Место для установки и отката', ok: true, detail: 'Места достаточно' },
        { label: 'Память для установки', ok: true, detail: 'Памяти достаточно' },
        { label: 'Другие программы обхода', ok: true, detail: 'Конфликтов не найдено' },
      ],
    } };
  }
  if (command === 'router_install' || command === 'router_setup') {
    await new Promise(resolve => setTimeout(resolve, 1200));
    const setup = command === 'router_setup' || (args?.autoSetup && !preview.info?.installed && !preview.info?.saved);
    if (preview.info) preview.info.installed = preview.info.available;
    if (setup) {
      preview = { ...preview, phase: 'configuring' };
      await new Promise(resolve => setTimeout(resolve, 1500));
      preview = { ...preview, phase: 'done', setup: { enabled: true, changed: true, notice: null } };
    } else {
      preview = { ...preview, phase: 'installed' };
    }
  }
  return preview as T;
}
