/**
 * The Iolit mark: an iolite crystal for the i and a ring for the o. The light
 * version (white tile, violet o) is the exe icon and resources/icon.svg; the
 * dark one (violet tile, light o) is used with the dark theme.
 */
const CRYSTAL =
  '<polygon points="299,334 299,430 235,398" fill="#c9bbff"/><polygon points="299,334 363,398 299,430" fill="#a691f6"/><polygon points="235,398 299,430 299,834 235,770" fill="#8a73ea"/><polygon points="299,430 363,398 363,770 299,834" fill="#6a52cf"/><polygon points="299,190 299,232 249,240" fill="#c9bbff"/><polygon points="299,190 349,240 299,232" fill="#a691f6"/><polygon points="249,240 299,232 299,290" fill="#8a73ea"/><polygon points="299,232 349,240 299,290" fill="#6a52cf"/>';

const TILES = {
  light: { tile: '#ffffff', ring: '#32216b' },
  dark: { tile: '#32216b', ring: '#f1eefb' },
} as const;

export type MarkTheme = keyof typeof TILES;

export function markSvg(theme: MarkTheme, size = 1024): string {
  const { tile, ring } = TILES[theme];
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 1024 1024" aria-hidden="true">` +
    `<rect width="1024" height="1024" rx="232" fill="${tile}"/>` +
    CRYSTAL +
    `<circle cx="593" cy="634" r="148" fill="none" stroke="${ring}" stroke-width="96"/></svg>`
  );
}
