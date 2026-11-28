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

/** Posters requested beyond the last visible card, so D-pad steps find them ready. */
const POSTER_AHEAD = 6

/**
 * How many leading cards may request their poster. Chrome 53 ignores
 * `loading="lazy"`, so without this a home screen starts every poster download
 * and decode at once. The limit only grows (a loaded poster is never dropped)
 * and falls back to "load everything" whenever the row cannot be measured.
 */
function measurePosterLimit(grid: HTMLElement | null, focusedIndex: number | null): number {
  if (!grid) return Infinity
  const first = grid.children[0] as HTMLElement | undefined
  const second = grid.children[1] as HTMLElement | undefined
  if (!first || !second) return Infinity
  const step = second.offsetLeft - first.offsetLeft
  const width = grid.clientWidth
  if (!(step > 0) || !(width > 0)) return Infinity
  const lastVisible = Math.ceil((grid.scrollLeft + width) / step)
  return Math.max(lastVisible, (focusedIndex ?? 0) + 1) + POSTER_AHEAD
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
  const [posterLimit, setPosterLimit] = useState(POSTER_AHEAD + 8)
  const focusedIndexRef = useRef(focusedIndex)
  focusedIndexRef.current = focusedIndex

  useLayoutEffect(() => {
    if (loading) return
    const next = measurePosterLimit(gridRef.current, focusedIndex)
    setPosterLimit(prev => (next > prev ? next : prev))
  }, [loading, movies.length, focusedIndex])

  useEffect(() => {
    const grid = gridRef.current
    if (!grid || loading) return
    let frame = 0
    const sync = () => {
      frame = 0
      const next = measurePosterLimit(grid, focusedIndexRef.current)
      setPosterLimit(prev => (next > prev ? next : prev))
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
    itemSelector: ':scope > *',
    direction: 'horizontal',
    itemCount: movies.length,
    enabled: scrollToFocused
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
        {movies.map((movie, index) => (
          <MovieCard
            key={movie.id}
            movie={movie}
            focused={index === focusedIndex}
            onHover={() => latest.current.onSelect?.(index)}
            onSelect={() => (latest.current.onActivate || latest.current.onSelect)?.(index)}
            episodeInfo={movie.episodeInfo}
            loadImage={loadImages && index < posterLimit}
          />
        ))}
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
