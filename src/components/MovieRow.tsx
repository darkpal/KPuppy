import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks'
import { MovieItem } from '../api/kinopub'
import { MovieCard } from './MovieCard'
import { useScrollToFocused, useWheelScroll } from '../hooks'
import { memo } from '../utils/memo'

interface EpisodeInfo {
  season: number
  episode: number
  title: string
  thumbnail?: string
}

interface MovieWithEpisode extends MovieItem {
  episodeInfo?: EpisodeInfo
}

interface MovieRowProps {
  title: string
  movies: MovieWithEpisode[]
  loading?: boolean
  focusedIndex: number | null
  /** Auto-scroll row to focused card (keyboard/D-pad only; not pointer hover). */
  scrollToFocused?: boolean
  onSelect?: (index: number) => void
  onActivate?: (index: number) => void
  /**
   * When false no poster in this row is requested yet (row is far below the
   * viewport). Once a row has been enabled it should stay enabled.
   */
  loadImages?: boolean
}

interface MovieRowViewProps {
  title: string
  movies: MovieWithEpisode[]
  loading?: boolean
  focusedIndex: number | null
  scrollToFocused: boolean
  loadImages: boolean
  /** Latest wrapper props; callbacks are read at event time. */
  latest: { current: MovieRowProps }
}

/**
 * The focused card always sits at this offset from the left edge of the shelf
 * and the shelf scrolls underneath it, so Up/Down move straight down the
 * screen while every shelf keeps its own position. The offset leaves a ~60 px
 * sliver of the previous card visible as a hint that the shelf continues left.
 */
const FOCUS_SLOT_OFFSET = 84

/** Cards kept mounted beyond the visible ones, so D-pad steps find them ready. */
const WINDOW_AHEAD = 6
const WINDOW_BEHIND = 4

interface CardWindow {
  start: number
  end: number
  /** Distance between two neighbouring cards in px. */
  step: number
  endPadding: number
}

/** Shelf cards have one fixed size, so the last measurement seeds new rows. */
let knownStep = 0

function measureStep(track: Element | null | undefined): number {
  if (!track) return 0
  const cards = track.querySelectorAll('.movie-card')
  if (cards.length < 2) return 0
  const step = (cards[1] as HTMLElement).offsetLeft - (cards[0] as HTMLElement).offsetLeft
  return step > 0 ? step : 0
}

/**
 * Which cards of a shelf are mounted. A long shelf (it grows by 20 cards per
 * page) used to keep every card, poster and compositor tile alive; the home
 * screen therefore got slower the more the user browsed, unlike the already
 * windowed category grid. Returns null ("mount everything") whenever the row
 * cannot be measured, which is also what tests in jsdom get.
 */
function computeWindow(
  grid: HTMLElement | null,
  count: number,
  focusedIndex: number | null,
  current: CardWindow | null
): CardWindow | null {
  if (!grid) return null
  // Card size is fixed, so measure once per row instead of on every scroll frame.
  const step = current?.step || measureStep(grid.firstElementChild) || knownStep
  const width = grid.clientWidth
  if (!(step > 0) || !(width > 0)) return null
  knownStep = step
  let start = Math.max(0, Math.floor(grid.scrollLeft / step) - WINDOW_BEHIND)
  let end = Math.min(count, Math.ceil((grid.scrollLeft + width) / step) + WINDOW_AHEAD)
  // The focused card must exist for scroll-into-view even before the row scrolled to it.
  if (focusedIndex !== null) {
    start = Math.min(start, Math.max(0, focusedIndex - 2))
    end = Math.max(end, Math.min(count, focusedIndex + 3))
  }
  // Move the window in steps of two cards to halve mount/unmount churn.
  start -= start % 2
  end = Math.min(count, end + (end % 2))
  // Leave enough scroll range to align the last card of an overflowing shelf.
  const endPadding = count * step > width ? Math.max(0, width - FOCUS_SLOT_OFFSET - step) : 0
  if (current && current.endPadding === endPadding && current.start === start && current.end === end && current.step === step) return current
  return { start, end, step, endPadding }
}

function initialWindow(count: number, focusedIndex: number | null): CardWindow | null {
  if (!(knownStep > 0)) return null
  const visible = Math.ceil(1920 / knownStep)
  const start = focusedIndex !== null ? Math.max(0, focusedIndex - visible) : 0
  const end = Math.min(count, (focusedIndex ?? 0) + visible + WINDOW_AHEAD)
  return { start: start - (start % 2), end, step: knownStep, endPadding: 0 }
}

function MovieRowView({
  title,
  movies,
  loading,
  focusedIndex,
  scrollToFocused,
  loadImages,
  latest
}: MovieRowViewProps) {
  const gridRef = useRef<HTMLDivElement>(null)
  const [cardWindow, setCardWindow] = useState<CardWindow | null>(() => initialWindow(movies.length, focusedIndex))
  const focusedIndexRef = useRef(focusedIndex)
  focusedIndexRef.current = focusedIndex
  const countRef = useRef(movies.length)
  countRef.current = movies.length

  const windowStart = cardWindow ? Math.min(cardWindow.start, movies.length) : 0
  const windowEnd = cardWindow ? Math.min(Math.max(cardWindow.end, windowStart), movies.length) : movies.length
  const windowStartRef = useRef(windowStart)
  windowStartRef.current = windowStart

  useLayoutEffect(() => {
    if (loading) return
    setCardWindow(prev => computeWindow(gridRef.current, movies.length, focusedIndex, prev))
  }, [loading, movies.length, focusedIndex])

  useEffect(() => {
    const grid = gridRef.current
    if (!grid || loading) return
    let frame = 0
    const sync = () => {
      frame = 0
      setCardWindow(prev => computeWindow(grid, countRef.current, focusedIndexRef.current, prev))
    }
    const onScroll = () => {
      if (!frame) frame = window.requestAnimationFrame(sync)
    }
    grid.addEventListener('scroll', onScroll)
    window.addEventListener('kpuppy-content-resize', onScroll)
    return () => {
      if (frame) window.cancelAnimationFrame(frame)
      grid.removeEventListener('scroll', onScroll)
      window.removeEventListener('kpuppy-content-resize', onScroll)
    }
  }, [loading])

  useScrollToFocused({
    containerRef: gridRef,
    focusedIndex,
    itemSelector: '.movie-grid-track > *',
    // Track children are [leading spacer, mounted cards..., trailing spacer].
    getItem: (container, index) =>
      (container.firstElementChild?.children[index - windowStartRef.current + 1] as HTMLElement | undefined) || null,
    direction: 'horizontal',
    itemCount: movies.length,
    enabled: scrollToFocused,
    smooth: true,
    anchorOffset: FOCUS_SLOT_OFFSET
  })

  useWheelScroll({
    containerRef: gridRef,
    direction: 'horizontal'
  })

  if (loading) {
    return (
      <div class="movie-row">
        <h2 class="row-title">{title}</h2>
        <div class="row-loading">
          <div class="row-spinner" />
        </div>
      </div>
    )
  }

  if (movies.length === 0) {
    return null
  }

  return (
    <div class="movie-row">
      <h2 class="row-title">{title}</h2>
      <div class="movie-grid" ref={gridRef}>
        {/* Own compositor layer: scrolling moves it instead of repainting posters. */}
        <div class="movie-grid-track">
          <div class="movie-grid-spacer" style={{ width: `${windowStart * (cardWindow?.step || 0)}px` }} />
          {movies.slice(windowStart, windowEnd).map((movie, offset) => {
            const index = windowStart + offset
            return (
              <MovieCard
                key={movie.id}
                movie={movie}
                focused={index === focusedIndex}
                onHover={() => latest.current.onSelect?.(index)}
                onSelect={() => (latest.current.onActivate || latest.current.onSelect)?.(index)}
                episodeInfo={movie.episodeInfo}
                loadImage={loadImages}
              />
            )
          })}
          <div
            class="movie-grid-spacer"
            style={{ width: `${Math.max(0, movies.length - windowEnd) * (cardWindow?.step || 0) + (cardWindow?.endPadding || 0)}px` }}
          />
        </div>
      </div>
    </div>
  )
}

const MemoMovieRowView = memo(MovieRowView, (prev, next) =>
  prev.title === next.title &&
  prev.movies === next.movies &&
  prev.loading === next.loading &&
  prev.focusedIndex === next.focusedIndex &&
  prev.scrollToFocused === next.scrollToFocused &&
  prev.loadImages === next.loadImages
)

/**
 * Rows that did not change (other shelves while the user moves inside one)
 * skip rendering entirely. Callbacks go through a ref, so inline closures
 * from the parent neither break the comparison nor go stale.
 */
export function MovieRow(props: MovieRowProps) {
  const latest = useRef(props)
  latest.current = props
  return (
    <MemoMovieRowView
      title={props.title}
      movies={props.movies}
      loading={props.loading}
      focusedIndex={props.focusedIndex}
      scrollToFocused={props.scrollToFocused !== false}
      loadImages={props.loadImages !== false}
      latest={latest}
    />
  )
}
