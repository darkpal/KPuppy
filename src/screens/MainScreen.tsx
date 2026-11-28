import { useState, useEffect, useLayoutEffect, useRef, useMemo, useCallback } from 'preact/hooks'
import { getItems, getFreshItems, getWatching, monthAgoUnix, MovieItem, ItemsParams } from '../api/kinopub'
import { getLocalSettings } from '../storage'
import { MovieRow } from '../components/MovieRow'
import { useKeyboardNavigation, useScrollToFocused, useWheelScroll } from '../hooks'
import { LoadingState } from '../components/LoadingSpinner'
import { useI18n } from '../i18n'
import { Translations } from '../i18n/translations'
import '../styles/main.css'

interface MainScreenProps {
  onBack: () => void
  onSelectItem: (itemId: number, preview?: MovieItem) => void
  onNavigateToMenu: () => void
  isActive: boolean
  initialFocusRow?: number
  initialFocusCol?: number
  onFocusChange?: (row: number, col: number) => void
}

type FeedSource = 'items' | 'fresh'

interface ContentRow {
  id: string
  titleKey: keyof Translations
  params?: ItemsParams
  feed?: FeedSource
  isWatching?: boolean
  items: MovieItem[]
  loading: boolean
  loadingMore: boolean
  page: number
  hasMore: boolean
}

interface RowConfig {
  id: string
  titleKey: keyof Translations
  params?: ItemsParams
  feed?: FeedSource
  isWatching?: boolean
}

const HOME_PER_PAGE = 20

function createHomeRowConfigs(): RowConfig[] {
  const lastMonth = monthAgoUnix()

  return [
    { id: 'watching', titleKey: 'categoryContinueWatching', isWatching: true },
    {
      id: 'popular-movies',
      titleKey: 'popularMovies',
      params: {
        type: 'movie',
        sort: 'views-',
        page: 0,
        perpage: HOME_PER_PAGE,
        conditions: [`created>=${lastMonth}`]
      }
    },
    {
      id: 'fresh-movies',
      titleKey: 'freshMovies',
      feed: 'fresh',
      params: { type: 'movie', page: 0, perpage: HOME_PER_PAGE }
    },
    {
      id: 'popular-series',
      titleKey: 'popularSeries',
      params: { type: 'serial', sort: 'watchers-', page: 0, perpage: HOME_PER_PAGE }
    },
    {
      id: 'fresh-series',
      titleKey: 'freshSeries',
      feed: 'fresh',
      params: { type: 'serial', page: 0, perpage: HOME_PER_PAGE }
    },
    {
      id: 'new-concerts',
      titleKey: 'newConcerts',
      params: { type: 'concert', sort: 'created-', page: 0, perpage: HOME_PER_PAGE }
    },
    {
      id: 'new-docs',
      titleKey: 'newDocs',
      params: { type: 'documovie', sort: 'created-', page: 0, perpage: HOME_PER_PAGE }
    },
    {
      id: 'new-docuseries',
      titleKey: 'newDocuseries',
      params: { type: 'docuserial', sort: 'created-', page: 0, perpage: HOME_PER_PAGE }
    },
    {
      id: 'new-tvshows',
      titleKey: 'newTvShows',
      params: { type: 'tvshow', sort: 'created-', page: 0, perpage: HOME_PER_PAGE }
    },
  ]
}

export function MainScreen({
  onBack,
  onSelectItem,
  onNavigateToMenu,
  isActive,
  initialFocusRow = 0,
  initialFocusCol = 0,
  onFocusChange
}: MainScreenProps) {
  const { t } = useI18n()
  const [rowConfigs] = useState<RowConfig[]>(() => {
    const configs = createHomeRowConfigs()
    return getLocalSettings().showContinueWatching
      ? configs
      : configs.filter(config => !config.isWatching)
  })
  const [rows, setRows] = useState<ContentRow[]>(() =>
    rowConfigs.map(config => ({
      ...config,
      items: [],
      loading: true,
      loadingMore: false,
      page: config.params?.page ?? 0,
      hasMore: !config.isWatching
    }))
  )
  const [focusedRow, setFocusedRow] = useState(initialFocusRow)
  const [focusedCol, setFocusedCol] = useState(initialFocusCol)
  /** Pointer hover must not auto-scroll (webOS edge cascade); keyboard/D-pad may. */
  const [scrollWithFocus, setScrollWithFocus] = useState(true)
  const [error] = useState<string | null>(null)
  const rowsContainerRef = useRef<HTMLDivElement>(null)
  /** Last focused column per row, so Up/Down returns to where the user was in that row. */
  const rowColMemory = useRef<Record<number, number>>({ [initialFocusRow]: initialFocusCol })
  const onFocusChangeRef = useRef(onFocusChange)
  onFocusChangeRef.current = onFocusChange
  const loadingMoreRef = useRef<Record<string, boolean>>({})

  useEffect(() => {
    rowColMemory.current[focusedRow] = focusedCol
  }, [focusedRow, focusedCol])

  useEffect(() => {
    onFocusChangeRef.current?.(focusedRow, focusedCol)
  }, [focusedRow, focusedCol])

  useEffect(() => {
    let cancelled = false

    async function loadRow(index: number) {
      const config = rowConfigs[index]
      try {
        let items: MovieItem[]
        let hasMore = false
        let watchingEnrichment: Promise<MovieItem[]> | null = null
        if (config.isWatching) {
          // Paint the row after the two lightweight watching requests. Missing
          // ratings/quality are filled in the background with bounded fan-out.
          items = await getWatching({ enrich: false })
          watchingEnrichment = getWatching({ concurrency: 3 })
          hasMore = false
        } else if (config.feed === 'fresh') {
          const page = config.params?.page ?? 0
          const response = await getFreshItems(config.params?.type, config.params?.perpage ?? HOME_PER_PAGE, page)
          items = response.items
          hasMore = page + 1 < response.pagination.total
        } else {
          const response = await getItems(config.params!)
          items = response.items
          const page = config.params?.page ?? 0
          hasMore = page + 1 < response.pagination.total
        }
        if (cancelled) return
        setRows(prev => prev.map((row, i) =>
          i === index ? { ...row, items, loading: false, hasMore, page: config.params?.page ?? 0 } : row
        ))

        if (watchingEnrichment) {
          void watchingEnrichment.then(enrichedItems => {
            if (cancelled) return
            setRows(prev => prev.map((row, i) =>
              i === index ? { ...row, items: enrichedItems } : row
            ))
          }).catch(err => {
            if (import.meta.env.DEV) console.error('Failed to enrich continue watching:', err)
          })
        }
      } catch (err) {
        if (import.meta.env.DEV) console.error(`Failed to load ${config.titleKey}:`, err)
        if (cancelled) return
        setRows(prev => prev.map((row, i) =>
          i === index ? { ...row, loading: false, hasMore: false } : row
        ))
      }
    }

    async function loadRowsWithConcurrency(limit = 3) {
      let next = 0
      async function worker() {
        while (next < rowConfigs.length) {
          const index = next
          next += 1
          await loadRow(index)
        }
      }
      const workers = Array.from({ length: Math.min(limit, rowConfigs.length) }, () => worker())
      await Promise.all(workers)
    }

    loadRowsWithConcurrency()
    return () => {
      cancelled = true
    }
  }, [rowConfigs])

  const loadMoreForRow = useCallback(async (rowIndex: number) => {
    const row = rows[rowIndex]
    if (!row || row.isWatching || !row.hasMore || row.loadingMore) return
    if (loadingMoreRef.current[row.id]) return
    loadingMoreRef.current[row.id] = true

    const nextPage = row.page + 1
    setRows(prev => prev.map((r, i) => i === rowIndex ? { ...r, loadingMore: true } : r))

    try {
      let response
      if (row.feed === 'fresh') {
        response = await getFreshItems(row.params?.type, row.params?.perpage ?? HOME_PER_PAGE, nextPage)
      } else {
        response = await getItems({ ...row.params!, page: nextPage })
      }
      setRows(prev => prev.map((r, i) => {
        if (i !== rowIndex) return r
        const seen = new Set(r.items.map(item => item.id))
        const appended = response.items.filter(item => !seen.has(item.id))
        return {
          ...r,
          items: [...r.items, ...appended],
          page: nextPage,
          hasMore: nextPage + 1 < response.pagination.total,
          loadingMore: false
        }
      }))
    } catch (err) {
      if (import.meta.env.DEV) console.error(`Failed to load more ${row.titleKey}:`, err)
      setRows(prev => prev.map((r, i) => i === rowIndex ? { ...r, loadingMore: false, hasMore: false } : r))
    } finally {
      loadingMoreRef.current[row.id] = false
    }
  }, [rows])

  const focusByKeyboard = useCallback((update: () => void) => {
    setScrollWithFocus(true)
    update()
  }, [])

  const handlers = useMemo(() => {
    const currentRow = rows[focusedRow]
    const itemCount = currentRow?.items.length || 0
    const maxCol = Math.max(0, itemCount - 1)

    return {
      onLeft: () => {
        if (focusedCol > 0) {
          focusByKeyboard(() => setFocusedCol(prev => prev - 1))
        } else {
          onNavigateToMenu()
        }
      },
      onRight: () => {
        if (focusedCol < maxCol) {
          focusByKeyboard(() => setFocusedCol(prev => prev + 1))
          if (currentRow?.hasMore && focusedCol >= itemCount - 3) {
            loadMoreForRow(focusedRow)
          }
        } else if (currentRow?.hasMore) {
          loadMoreForRow(focusedRow)
        }
      },
      onUp: () => {
        if (focusedRow > 0) {
          focusByKeyboard(() => {
            const newRow = focusedRow - 1
            const newRowItemCount = rows[newRow]?.items.length || 0
            const rememberedCol = rowColMemory.current[newRow] ?? 0
            setFocusedRow(newRow)
            setFocusedCol(Math.min(rememberedCol, Math.max(0, newRowItemCount - 1)))
          })
        }
      },
      onDown: () => {
        if (focusedRow < rows.length - 1) {
          focusByKeyboard(() => {
            const newRow = focusedRow + 1
            const newRowItemCount = rows[newRow]?.items.length || 0
            const rememberedCol = rowColMemory.current[newRow] ?? 0
            setFocusedRow(newRow)
            setFocusedCol(Math.min(rememberedCol, Math.max(0, newRowItemCount - 1)))
          })
        }
      },
      onEnter: () => {
        const movie = currentRow?.items[focusedCol]
        if (movie) {
          onSelectItem(movie.id, movie)
        }
      },
      onBack
    }
  }, [focusedRow, focusedCol, rows, onBack, onSelectItem, onNavigateToMenu, focusByKeyboard, loadMoreForRow])

  useKeyboardNavigation(handlers, isActive)

  const anyReady = rows.some(row => !row.loading)

  useScrollToFocused({
    containerRef: rowsContainerRef,
    focusedIndex: focusedRow,
    itemSelector: '[data-row]',
    itemCount: anyReady ? rows.length : 0,
    enabled: scrollWithFocus && anyReady,
    smooth: true
  })

  useWheelScroll({
    containerRef: rowsContainerRef,
    direction: 'vertical',
    enabled: anyReady
  })

  // Rows whose posters may load: everything down to roughly one screen below
  // the viewport. Grows only; falls back to "all rows" if nothing is measurable.
  const [posterRowLimit, setPosterRowLimit] = useState(Math.max(3, initialFocusRow + 2))
  const focusedRowRef = useRef(focusedRow)
  focusedRowRef.current = focusedRow

  const measurePosterRowLimit = useCallback(() => {
    const container = rowsContainerRef.current
    if (!container) return
    const height = container.clientHeight
    let next = Infinity
    if (height > 0) {
      const top = container.getBoundingClientRect().top
      const rowNodes = container.querySelectorAll('[data-row]')
      next = focusedRowRef.current + 2
      for (let i = 0; i < rowNodes.length; i++) {
        if (rowNodes[i].getBoundingClientRect().top - top < height * 2) next = Math.max(next, i + 1)
      }
    }
    setPosterRowLimit(prev => (next > prev ? next : prev))
  }, [])

  useLayoutEffect(() => {
    if (anyReady) measurePosterRowLimit()
  }, [anyReady, rows, focusedRow, measurePosterRowLimit])

  useEffect(() => {
    const container = rowsContainerRef.current
    if (!container || !anyReady) return
    let frame = 0
    const onScroll = () => {
      if (frame) return
      frame = window.requestAnimationFrame(() => {
        frame = 0
        measurePosterRowLimit()
      })
    }
    container.addEventListener('scroll', onScroll)
    return () => {
      if (frame) window.cancelAnimationFrame(frame)
      container.removeEventListener('scroll', onScroll)
    }
  }, [anyReady, measurePosterRowLimit])

  if (!anyReady) {
    return (
      <div class="main-screen">
        <LoadingState message={t.loadingContent} />
      </div>
    )
  }

  if (error) {
    return (
      <div class="main-screen">
        <div class="main-error">
          <span class="main-error-text">{error}</span>
          <span>Press Back to logout</span>
        </div>
      </div>
    )
  }

  return (
    <div class="main-screen">
      <div class="rows-container" ref={rowsContainerRef}>
        <div class="rows-track">
          {rows.map((row, rowIndex) => (
            <div key={row.id} data-row={rowIndex}>
              <MovieRow
                title={t[row.titleKey]}
                movies={row.items}
                loading={row.loading}
                focusedIndex={rowIndex === focusedRow ? focusedCol : null}
                scrollToFocused={scrollWithFocus && rowIndex === focusedRow}
                loadImages={rowIndex < posterRowLimit}
                onSelect={(colIndex) => {
                  setScrollWithFocus(false)
                  setFocusedRow(rowIndex)
                  setFocusedCol(colIndex)
                }}
                onActivate={(colIndex) => {
                  setScrollWithFocus(false)
                  setFocusedRow(rowIndex)
                  setFocusedCol(colIndex)
                  const movie = row.items[colIndex]
                  if (movie) onSelectItem(movie.id, movie)
                }}
              />
            </div>
          ))}
        </div>
      </div>
    </div>
  )
}
