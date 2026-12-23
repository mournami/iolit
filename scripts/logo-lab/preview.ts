import { hexToHsv, hsvToHex, normalizeHex, type HSV } from '../../ui/src/color';
import { DEFAULT_PRIMARY as DEFAULT, crystalTransition, tint } from '../../ui/src/crystal';

const element = (id: string) => document.getElementById(id)!;
const hex = element('hex') as HTMLInputElement;
const hue = element('hue');
const sv = element('sv');
const stops = Array.from(document.querySelectorAll('main stop'), node => ({
  node, source: hexToHsv(node.getAttribute('stop-color')!),
}));
let selected = hexToHsv(DEFAULT);
const transition = crystalTransition(selected, color => {
  for (const { node, source } of stops) node.setAttribute('stop-color', tint(source, color));
});

function select(color: HSV, duration = 950, drag = false) {
  selected = color;
  const value = hsvToHex(color);
  if (document.activeElement !== hex || normalizeHex(hex.value) !== value) hex.value = value.toUpperCase();
  element('sample').style.backgroundColor = value;
  const pure = hsvToHex({ h: color.h, s: 1, v: 1 });
  sv.style.backgroundColor = pure;
  const point = sv.querySelector('i')!;
  point.style.left = color.s * 100 + '%';
  point.style.top = (1 - color.v) * 100 + '%';
  const thumb = hue.querySelector('i')!;
  thumb.style.left = color.h / 3.6 + '%';
  thumb.style.backgroundColor = pure;
  hue.setAttribute('aria-valuenow', String(Math.round(color.h)));
  for (const preset of presets) preset.setAttribute('aria-pressed', String(preset.value === value));

  transition.select(color, duration, drag);
}

const presets = [DEFAULT, '#0022ff', '#00baff', '#00ce9a', '#23ec46', '#b8f337', '#ffce15',
  '#ff731b', '#fc303c', '#f535a7', '#9d4dff', '#ffffff', '#85858c', '#000000'].map(value => {
  const button = document.createElement('button');
  button.style.backgroundColor = button.value = value;
  button.title = value.toUpperCase();
  button.onclick = () => select(hexToHsv(value));
  element('presets').append(button);
  return button;
});
element('reset').onclick = () => select(hexToHsv(DEFAULT));
const backgrounds = document.querySelectorAll<HTMLButtonElement>('[data-fill]');
for (const button of backgrounds) {
  button.onclick = () => {
    document.querySelector('main')!.dataset.bg = button.dataset.fill;
    for (const other of backgrounds) other.setAttribute('aria-pressed', String(button === other));
  };
}

hex.onfocus = () => hex.select();
hex.oninput = () => {
  const value = normalizeHex(hex.value);
  if (value && hex.value.trim().length >= 6) select(hexToHsv(value));
};
hex.onblur = () => {
  const value = normalizeHex(hex.value);
  if (value && value !== hsvToHex(selected)) select(hexToHsv(value));
  hex.value = hsvToHex(selected).toUpperCase();
};
hex.onkeydown = event => {
  if (event.key === 'Enter') hex.blur();
};

const clamp = (n: number) => Math.min(1, Math.max(0, n));
for (const surface of [sv, hue]) {
  function pick(event: PointerEvent, drag: boolean) {
    const rect = surface.getBoundingClientRect();
    const x = clamp((event.clientX - rect.left) / rect.width);
    const y = clamp((event.clientY - rect.top) / rect.height);
    select(surface === hue ? { ...selected, h: x * 360 } : { ...selected, s: x, v: 1 - y }, 950, drag);
  }
  surface.onpointerdown = event => {
    if (event.button !== 0 || !event.isPrimary) return;
    surface.focus();
    surface.setPointerCapture(event.pointerId);
    pick(event, false);
  };
  surface.onpointermove = event => {
    if (surface.hasPointerCapture(event.pointerId)) pick(event, true);
  };
  surface.onkeydown = event => {
    const dx = Number(event.key === 'ArrowRight') - Number(event.key === 'ArrowLeft');
    const dy = Number(event.key === 'ArrowUp') - Number(event.key === 'ArrowDown');
    if (!dx && !dy) return;
    event.preventDefault();
    const step = event.shiftKey ? 10 : 1;
    select(surface === hue
      ? { ...selected, h: (selected.h + (dx + dy) * step + 360) % 360 }
      : { ...selected, s: clamp(selected.s + dx * step / 100), v: clamp(selected.v + dy * step / 100) }, 100);
  };
}
select(selected, 0);
