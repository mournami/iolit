import template from './assets/crystal.svg?raw';
import { hexToHsv, type HSV } from './color';
import { crystalTransition, DEFAULT_PRIMARY, tint } from './crystal';

const stops = [...template.matchAll(/stop-color="(#[0-9a-f]{6})"/gi)].map(m => hexToHsv(m[1]));

/** The same vector feeds the native icons, favicon, and inline Svelte marks. */
export function markSvg(primary = DEFAULT_PRIMARY, size = 1024, prefix = ''): string {
  const color = hexToHsv(primary);
  let i = 0;
  const svg = template
    .replace('width="640" height="640"', `width="${size}" height="${size}"`)
    .replace(/stop-color="#[0-9a-f]{6}"/gi, () => `stop-color="${tint(stops[i++], color)}"`);
  // The title, preview and about section can all be visible simultaneously.
  return prefix ? svg.replaceAll('id="', `id="${prefix}-`).replaceAll('url(#', `url(#${prefix}-`) : svg;
}

export function markUrl(primary: string) {
  return 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(markSvg(primary, 256));
}

/** Update only the gradient stops. Keep the SVG paths in the DOM during drags. */
export function animateMark(node: HTMLElement, primary: string) {
  const nodes = node.querySelectorAll('stop');
  const paint = (color: HSV) => {
    nodes.forEach((stop, i) => stop.setAttribute('stop-color', tint(stops[i], color)));
  };
  const initial = hexToHsv(primary);
  paint(initial);
  const transition = crystalTransition(initial, paint);
  let last = -Infinity;
  return {
    update(next: string) {
      const now = performance.now();
      transition.select(hexToHsv(next), 950, now - last < 100);
      last = now;
    },
    destroy: transition.stop,
  };
}
