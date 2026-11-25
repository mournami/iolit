import { OverlayScrollbars } from 'overlayscrollbars';
import { tauri } from './transport';

export function scrollbars(host: HTMLElement, { horizontal = false } = {}) {
  const viewport = host.firstElementChild;
  if (!(viewport instanceof HTMLElement)) return;

  const forcedColors = matchMedia('(forced-colors: active)');
  // WebKitGTK may keep painting its native scrollbar even when CSS reports
  // it hidden. Use that scrollbar alone on Linux, on both GTK backends.
  const gtk = tauri && navigator.userAgent.includes('Linux');
  let instance: OverlayScrollbars | undefined;

  const update = () => {
    instance?.destroy();
    viewport.toggleAttribute('data-native-scrollbars', gtk && !forcedColors.matches);
    instance = gtk || forcedColors.matches ? undefined : OverlayScrollbars(
      // Keep the viewport's layout styles and mount the handles beside it.
      { target: viewport, elements: { viewport }, scrollbars: { slot: host } },
      {
        overflow: { x: horizontal ? 'scroll' : 'hidden' },
        scrollbars: { theme: 'os-theme-iolit', clickScroll: 'instant' },
      },
    );
  };

  update();
  forcedColors.addEventListener('change', update);
  return {
    destroy() {
      forcedColors.removeEventListener('change', update);
      instance?.destroy();
      viewport.removeAttribute('data-native-scrollbars');
    },
  };
}
