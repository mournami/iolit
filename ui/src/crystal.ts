import { hexToHsv, hsvToHex, type HSV } from './color';

export const DEFAULT_PRIMARY = '#32216b';
const reference = hexToHsv(DEFAULT_PRIMARY);
const brightness = 0.97;

// Keep the pink reflection of the original violet stone. Elsewhere, taper
// the extra hue shift so the top facet doesn't turn into a second colour.
function facetHue(source: HSV, primary: HSV) {
  const offset = (source.h - reference.h + 540) % 360 - 180;
  const distance = Math.abs((primary.h - reference.h + 540) % 360 - 180);
  const t = Math.min(1, distance / 32);
  const fade = t * t * (3 - 2 * t);
  const shift = offset - Math.max(0, offset - 7) * fade;
  return (primary.h + shift + 360) % 360;
}

// Retain each facet's original shift in hue and its own lightness curve.
// More saturated colours deepen the shadows more than the bright highlights.
export function tint(source: HSV, primary: HSV) {
  // At the bottom of the picker all hues converge to the same black.
  const saturation = primary.s * Math.min(1, primary.v / reference.v);
  const relative = saturation / reference.s;
  const boost = (saturation - reference.s) / (1 - reference.s);
  const s = relative < 1
    ? source.s * relative
    : source.s + boost * source.s * (1 - source.s);
  // Preserve the difference between lavender and pure-white reflections
  // even when a neutral primary removes every trace of hue.
  const shade = source.v - source.s * (1 - saturation) * 0.18 * Math.max(0, 1 - relative);
  const lift = primary.v - reference.v;
  const v = lift > 0
    ? shade + (1 - shade) * lift * (0.25 + 0.38 * (1 - saturation))
    : shade * (1 + lift * (0.3 + (1 - shade) * 3.2 + 1.25 * source.s));
  return hsvToHex({ h: facetHue(source, primary), s, v: v * brightness });
}

// Changing colour during a transition starts at the currently painted hue.
// Keep saturation throughout and take the short path around the colour wheel.
export function between(a: HSV, b: HSV, t: number): HSV {
  const h = a.s === 0 ? b.h : a.h;
  const arc = b.s === 0 ? 0 : (b.h - h + 540) % 360 - 180;
  return { h: (h + t * arc + 360) % 360, s: a.s + (b.s - a.s) * t, v: a.v + (b.v - a.v) * t };
}

// Both Logo Lab and the app animate from the last painted frame. Continuous
// picker movements follow the pointer, while individual choices ease in.
export function crystalTransition(initial: HSV, paint: (color: HSV) => void) {
  let shown = initial;
  let target = initial;
  let frame = 0;
  let tracking = false;

  function draw(color: HSV) {
    shown = color;
    paint(color);
  }
  function stop() {
    cancelAnimationFrame(frame);
    tracking = false;
  }
  function select(color: HSV, duration = 950, drag = false) {
    target = color;
    if (!duration || matchMedia('(prefers-reduced-motion: reduce)').matches) {
      stop();
      return draw(color);
    }
    if (drag && tracking) return;
    stop();
    const start = performance.now();
    const from = shown;
    let last = start;
    tracking = drag;
    function animate(now: number) {
      if (drag) {
        const next = between(shown, target, 1 - Math.exp(-Math.max(0, now - last) / 55));
        last = now;
        if (hsvToHex(next) === hsvToHex(target)) {
          tracking = false;
          return draw(target);
        }
        draw(next);
      } else {
        const t = Math.max(0, (now - start) / duration);
        if (t >= 1) return draw(color);
        draw(between(from, color, (1 - Math.cos(Math.PI * t)) / 2));
      }
      frame = requestAnimationFrame(animate);
    }
    frame = requestAnimationFrame(animate);
  }
  return { select, stop };
}
