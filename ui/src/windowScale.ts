// Use the desktop window's initial size as the design canvas. In smaller
// windows the responsive layouts take over, without shrinking the text.
export function windowScale(width: number, height: number) {
  return Math.max(1, Math.min(width / 1200, height / 720));
}

export function fitWindow(root: HTMLElement) {
  if (!CSS.supports('zoom', '1')) return;
  function resize() {
    const { innerWidth, innerHeight } = window;
    if (!innerWidth || !innerHeight) return;
    const scale = windowScale(innerWidth, innerHeight);
    // Layout zoom keeps text and SVGs at the renderer's native resolution.
    root.style.zoom = String(scale);
    root.style.setProperty('--window-height', `${innerHeight / scale}px`);
  }
  resize();
  window.addEventListener('resize', resize);
}
