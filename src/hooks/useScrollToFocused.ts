import { useEffect, useRef } from 'preact/hooks'
import { RefObject } from 'preact'

interface UseScrollToFocusedOptions {
  containerRef: RefObject<HTMLElement>
  focusedIndex: number | null
  itemSelector: string
  direction?: 'vertical' | 'horizontal'
  center?: boolean
  /**
   * Keep the focused item at this fixed offset (px) from the start edge of the
   * container instead of centering it ("fixed focus slot", as on Netflix /
   * Android TV rows). Takes precedence over `center`.
   */
  anchorOffset?: number
  itemCount?: number
  /** When false, skip auto-scroll (e.g. Magic Remote hover must not edge-cascade). */
  enabled?: boolean
  /**
   * Glide to the focused item with a short requestAnimationFrame ease-out
   * instead of jumping. The first positioning after mount, long jumps and
   * unmeasurable containers still snap.
   */
  smooth?: boolean
  /**
   * Resolve the focused element when the container does not hold one child
   * per index (windowed rows). Read through a ref; not a dependency.
   */
  getItem?: (container: HTMLElement, focusedIndex: number) => HTMLElement | null
}

const SMOOTH_DURATION_MS = 140

export function useScrollToFocused({
  containerRef,
  focusedIndex,
  itemSelector,
  direction = 'vertical',
  center = true,
  itemCount,
  enabled = true,
  smooth = false,
  getItem,
  anchorOffset
}: UseScrollToFocusedOptions): void {
  const getItemRef = useRef(getItem)
  getItemRef.current = getItem
  const frameRef = useRef(0)
  const positionedOnceRef = useRef(false)

  // A wheel gesture owns the scroll position from that moment (useWheelScroll).
  useEffect(() => {
    const container = containerRef.current
    if (!container || !smooth) return
    const cancel = () => {
      if (frameRef.current) window.cancelAnimationFrame(frameRef.current)
      frameRef.current = 0
    }
    container.addEventListener('wheel', cancel)
    return () => {
      container.removeEventListener('wheel', cancel)
      cancel()
    }
  }, [containerRef, smooth])

  useEffect(() => {
    if (frameRef.current) {
      window.cancelAnimationFrame(frameRef.current)
      frameRef.current = 0
    }
    if (!enabled) return

    const container = containerRef.current
    if (!container || focusedIndex === null) return

    const focusedItem = getItemRef.current
      ? getItemRef.current(container, focusedIndex)
      : container.querySelectorAll(itemSelector)[focusedIndex] as HTMLElement
    if (!focusedItem) return

    const containerRect = container.getBoundingClientRect()
    const itemRect = focusedItem.getBoundingClientRect()

    const horizontal = direction === 'horizontal'
    const read = () => (horizontal ? container.scrollLeft : container.scrollTop)
    const write = (value: number) => {
      if (horizontal) container.scrollLeft = value
      else container.scrollTop = value
    }
    const scrollTo = (rawTarget: number) => {
      const firstPositioning = !positionedOnceRef.current
      positionedOnceRef.current = true
      const viewport = horizontal ? container.clientWidth : container.clientHeight
      const max = (horizontal ? container.scrollWidth : container.scrollHeight) - viewport
      const start = read()
      // Clamp so the animation ends exactly where the browser would stop.
      const target = max > 0 ? Math.max(0, Math.min(max, rawTarget)) : rawTarget
      const distance = Math.abs(target - start)
      if (!smooth || firstPositioning || !(viewport > 0) || distance < 1 || distance > viewport * 1.5) {
        write(rawTarget)
        return
      }
      const startTime = performance.now()
      const step = (timestamp: number) => {
        const elapsed = Math.max(0, (Number.isFinite(timestamp) ? timestamp : performance.now()) - startTime)
        const progress = Math.min(1, elapsed / SMOOTH_DURATION_MS)
        const eased = 1 - (1 - progress) * (1 - progress)
        if (progress >= 1) {
          frameRef.current = 0
          write(target)
          return
        }
        write(start + (target - start) * eased)
        frameRef.current = window.requestAnimationFrame(step)
      }
      frameRef.current = window.requestAnimationFrame(step)
    }

    if (direction === 'vertical') {
      const itemTop = itemRect.top - containerRect.top + container.scrollTop
      const itemBottom = itemTop + itemRect.height

      if (anchorOffset !== undefined) {
        scrollTo(Math.max(0, itemTop - anchorOffset))
      } else if (center) {
        scrollTo(Math.max(0, itemTop - (container.clientHeight - itemRect.height) / 2))
      } else if (itemTop < container.scrollTop) {
        scrollTo(itemTop)
      } else if (itemBottom > container.scrollTop + container.clientHeight) {
        scrollTo(itemBottom - container.clientHeight)
      }
    } else {
      const itemLeft = itemRect.left - containerRect.left + container.scrollLeft
      const itemRight = itemLeft + itemRect.width

      if (anchorOffset !== undefined) {
        scrollTo(Math.max(0, itemLeft - anchorOffset))
      } else if (center) {
        scrollTo(Math.max(0, itemLeft - (container.clientWidth - itemRect.width) / 2))
      } else if (itemLeft < container.scrollLeft) {
        scrollTo(itemLeft)
      } else if (itemRight > container.scrollLeft + container.clientWidth) {
        scrollTo(itemRight - container.clientWidth)
      }
    }
  }, [containerRef, focusedIndex, itemSelector, direction, center, itemCount, enabled, smooth, anchorOffset])
}
