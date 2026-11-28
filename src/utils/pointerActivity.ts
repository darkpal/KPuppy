/**
 * Tracks whether the pointer (Magic Remote cursor / mouse) is really in use.
 *
 * After a D-pad step scrolls the page, Chromium re-targets the hidden, parked
 * cursor and fires `mouseenter` on whatever card slid underneath it. Treating
 * that as a hover stole focus (e.g. Down always landed on the card in the
 * middle of the next shelf). Hover handlers should ignore `mouseenter` while
 * the last input was a key press and the cursor has not actually moved.
 */
let pointerActive = true
let lastX: number | null = null
let lastY: number | null = null
let installed = false

function install(): void {
  if (installed || typeof document === 'undefined') return
  installed = true

  document.addEventListener('mousemove', event => {
    const moved = lastX !== null && (event.screenX !== lastX || event.screenY !== lastY)
    lastX = event.screenX
    lastY = event.screenY
    // The synthetic move Chromium sends after a scroll repeats the last
    // coordinates, so only a real change of position counts.
    if (moved) pointerActive = true
  }, true)

  // Wheel is a deliberate pointer gesture: focus may follow the cursor again.
  document.addEventListener('wheel', () => { pointerActive = true }, true)

  document.addEventListener('keydown', () => { pointerActive = false }, true)

  // webOS reports Magic Remote cursor visibility changes.
  document.addEventListener('cursorStateChange', event => {
    const visibility = (event as CustomEvent<{ visibility?: boolean }>).detail?.visibility
    if (visibility === false) pointerActive = false
  }, true)
}

export function isPointerActive(): boolean {
  install()
  return pointerActive
}

/** Call once at startup so key presses are seen before the first hover. */
export function watchPointerActivity(): void {
  install()
}
