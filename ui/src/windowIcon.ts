import { TrayIcon } from '@tauri-apps/api/tray';
import { getCurrentWindow } from '@tauri-apps/api/window';

let tray: TrayIcon | null = null;

function decode(dataUrl: string): Uint8Array {
  const binary = atob(dataUrl.slice(dataUrl.indexOf(',') + 1));
  return Uint8Array.from(binary, (c) => c.charCodeAt(0));
}

/** Rasterise the vector at native icon resolution. Only user photos get rounded. */
async function rasterize(dataUrl: string, custom: boolean): Promise<Uint8Array> {
  const img = new Image();
  img.src = dataUrl;
  await img.decode();
  const size = 256;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = size;
  const ctx = canvas.getContext('2d')!;
  if (custom) {
    ctx.beginPath();
    ctx.roundRect(0, 0, size, size, size * 0.3);
    ctx.clip();
  }
  ctx.drawImage(img, 0, 0, size, size);
  return decode(canvas.toDataURL('image/png'));
}

export async function applyWindowIcon(url: string, custom: boolean, signal: AbortSignal) {
  try {
    const bytes = await rasterize(url, custom);
    if (signal.aborted) return;
    const results = await Promise.allSettled([
      getCurrentWindow().setIcon(bytes),
      (async () => {
        tray ??= await TrayIcon.getById('iolit');
        if (!signal.aborted) await tray?.setIcon(bytes);
      })(),
    ]);
    for (const result of results) {
      if (result.status === 'rejected') console.warn('Не удалось сменить значок Iolit', result.reason);
    }
  } catch (e) {
    console.warn('Не удалось подготовить значок Iolit', e);
  }
}
