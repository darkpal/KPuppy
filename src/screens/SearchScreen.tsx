import { useState, useEffect, useLayoutEffect, useCallback, useRef, useMemo } from 'preact/hooks'
import { searchItems, getContentTypes, MovieItem, ContentType } from '../api/kinopub'
import { getContentTypesCache, saveContentTypesCache } from '../storage'
import { MovieCard } from '../components/MovieCard'
import { useKeyboardNavigation, useScrollToFocused, useGridLayout, createGridNavigationHandlers } from '../hooks'
import { LoadingState } from '../components/LoadingSpinner'
import { useI18n } from '../i18n'
import { MovieSortMode, sortMovieItems } from '../utils/sortMovies'
import '../styles/search.css'
import '../styles/collections.css'

/** LG Magic Remote: yellow=3, blue=4 dots (same language as collections/player). */
function RemoteKeyDots({ count }: { count: 3 | 4 }) {
  return (
    <span class={`collections-hint-key-dots dots-${count}`} aria-hidden="true">
      {Array.from({ length: count }, (_, i) => (
        <span key={i} class="collections-hint-key-dot" />
      ))}
    </span>
  )
}

export type SearchField = 'title' | 'director' | 'actor' | undefined

export interface SearchScreenState {
  query: string
  field: SearchField
  type: string | null
}

export const DEFAULT_SEARCH_STATE: SearchScreenState = {
  query: '',
  field: undefined,
  type: null
}

interface SearchScreenProps {
  onBack: () => void
  exitDirectlyOnBack?: boolean
  onSelectItem: (itemId: number, preview?: MovieItem) => void
  onNavigateToMenu: () => void
  isActive: boolean
  initialQuery?: string
  initialField?: 'title' | 'director' | 'actor'
  initialState?: SearchScreenState | null
  initialFocusIndex?: number
  onStateChange?: (state: SearchScreenState) => void
  onFocusChange?: (index: number) => void
}

type FocusArea = 'query' | 'filter' | 'field' | 'results' | 'retry'
type FilterTarget = 'type' | 'field'

const SEARCH_FIELDS: { id: SearchField; labelKey: 'searchFieldAny' | 'searchFieldTitle' | 'searchFieldActor' | 'searchFieldDirector' }[] = [
  { id: undefined, labelKey: 'searchFieldAny' },
  { id: 'title', labelKey: 'searchFieldTitle' },
  { id: 'actor', labelKey: 'searchFieldActor' },
  { id: 'director', labelKey: 'searchFieldDirector' },
]

function resolveInitialState(
  initialState?: SearchScreenState | null,
  initialQuery?: string,
  initialField?: 'title' | 'director' | 'actor'
): SearchScreenState {
  if (initialState) {
    return {
      ...DEFAULT_SEARCH_STATE,
      ...initialState,
      query: initialState.query || initialQuery || '',
      field: initialState.field ?? initialField
    }
  }
  return {
    ...DEFAULT_SEARCH_STATE,
    query: initialQuery || '',
    field: initialField
  }
}

export function SearchScreen({
  onBack,
  exitDirectlyOnBack = false,
  onSelectItem,
  onNavigateToMenu,
  isActive,
  initialQuery = '',
  initialField,
  initialState = null,
  initialFocusIndex = 0,
  onStateChange,
  onFocusChange
}: SearchScreenProps) {
  const { t } = useI18n()
  const resolved = resolveInitialState(initialState, initialQuery, initialField)
  const [query, setQuery] = useState(resolved.query)
  const [searchField, setSearchField] = useState<SearchField>(resolved.field)
  const [results, setResults] = useState<MovieItem[]>([])
  const [sortMode, setSortMode] = useState<MovieSortMode>('default')
  const [loading, setLoading] = useState(false)
  const [searchFailed, setSearchFailed] = useState(false)
  const [retryCount, setRetryCount] = useState(0)
  const [focusArea, setFocusArea] = useState<FocusArea>(resolved.query.trim().length >= 2 ? 'results' : 'query')
  const [resultIndex, setResultIndex] = useState(initialFocusIndex)
  const [hasSearched, setHasSearched] = useState(false)
  /** Pointer hover must not auto-scroll — near the edge it cascades endlessly. */
  const [scrollWithFocus, setScrollWithFocus] = useState(true)
  const skipDebounceRef = useRef(resolved.query.trim().length >= 2)
  const retry = useCallback(() => {
    skipDebounceRef.current = true
    setRetryCount(count => count + 1)
  }, [])
  const resultsContainerRef = useRef<HTMLDivElement>(null)
  const queryInputRef = useRef<HTMLInputElement>(null)
  const onStateChangeRef = useRef(onStateChange)
  onStateChangeRef.current = onStateChange
  const onFocusChangeRef = useRef(onFocusChange)
  onFocusChangeRef.current = onFocusChange
  const [contentTypes, setContentTypes] = useState<ContentType[]>([])
  const [selectedType, setSelectedType] = useState<string | null>(resolved.type)
  const [filterDropdownOpen, setFilterDropdownOpen] = useState(false)
  const [filterDropdownIndex, setFilterDropdownIndex] = useState(0)
  const [activeFilter, setActiveFilter] = useState<FilterTarget>('type')
  const displayedResults = useMemo(
    () => sortMovieItems(results, sortMode),
    [results, sortMode]
  )
  const { itemsPerRow: resultsPerRow, cardWidth } = useGridLayout(
    '.search-results-grid',
    240,
    [displayedResults.length, loading, hasSearched],
    resultsContainerRef
  )

  const setResultsSort = useCallback((mode: MovieSortMode) => {
    setSortMode(prev => (prev === mode ? 'default' : mode))
    setResultIndex(0)
  }, [])

  useEffect(() => {
    onStateChangeRef.current?.({
      query,
      field: searchField,
      type: selectedType
    })
  }, [query, searchField, selectedType])

  useEffect(() => {
    onFocusChangeRef.current?.(resultIndex)
  }, [resultIndex])

  useEffect(() => {
    const cached = getContentTypesCache()
    if (cached) {
      setContentTypes(cached)
      return
    }

    getContentTypes()
      .then(types => {
        setContentTypes(types)
        saveContentTypesCache(types)
      })
      .catch(err => {
        if (import.meta.env.DEV) console.error('getContentTypes failed:', err)
      })
  }, [])

  // Keep system IME open while focusArea is query. Do not blur on result hover —
  // Magic Remote often lands on cards as they load and would dismiss the keyboard.
  useEffect(() => {
    if (!isActive) {
      queryInputRef.current?.blur()
      return
    }
    if (focusArea === 'query') {
      const input = queryInputRef.current
      if (input && document.activeElement !== input) {
        input.focus()
      }
    }
  }, [focusArea, isActive])

  const leaveQueryForNavigation = useCallback((next: FocusArea) => {
    queryInputRef.current?.blur()
    setFocusArea(next)
  }, [])

  useLayoutEffect(() => {
    setSearchFailed(false)
    if (query.trim().length < 2) {
      setResults([])
      setHasSearched(false)
      setLoading(false)
      return
    }

    let current = true
    setLoading(true)
    const delay = skipDebounceRef.current ? 0 : 500
    skipDebounceRef.current = false
    const timeout = window.setTimeout(async () => {
      try {
        const response = await searchItems({
          q: query,
          perpage: 48,
          type: selectedType || undefined,
          field: searchField
        })
        if (!current) return
        setResults(response.items)
        setHasSearched(true)
        setResultIndex(prev => Math.max(0, Math.min(prev, response.items.length - 1)))
        setFocusArea(prev => prev === 'retry' ? (response.items.length ? 'results' : 'query') : prev)
      } catch (err) {
        if (!current) return
        if (import.meta.env.DEV) console.error('Search failed:', err)
        setSearchFailed(true)
      } finally {
        if (current) setLoading(false)
      }
    }, delay)

    return () => {
      current = false
      window.clearTimeout(timeout)
    }
  }, [query, selectedType, searchField, retryCount])

  const isQueryInputFocused = useCallback(() => {
    return document.activeElement === queryInputRef.current
  }, [])

  const typeOptions = useMemo(() => {
    return [{ id: '', title: '' }, ...contentTypes]
  }, [contentTypes])

  const currentDropdownOptions = activeFilter === 'type' ? typeOptions : SEARCH_FIELDS

  const sortColorHandlers = useMemo(() => {
    if (displayedResults.length === 0) return {}
    return {
      onYellow: () => setResultsSort('year'),
      onBlue: () => setResultsSort('rating')
    }
  }, [displayedResults.length, setResultsSort])

  const handlers = useMemo(() => {
    const inFilterBar = focusArea === 'filter' || focusArea === 'field'

    if (inFilterBar) {
      if (filterDropdownOpen) {
        return {
          onBack: () => setFilterDropdownOpen(false),
          onLeft: () => {},
          onRight: () => {},
          onUp: () => setFilterDropdownIndex(prev => (prev > 0 ? prev - 1 : prev)),
          onDown: () => setFilterDropdownIndex(prev => (prev < currentDropdownOptions.length - 1 ? prev + 1 : prev)),
          onEnter: () => {
            if (activeFilter === 'type') {
              const option = typeOptions[filterDropdownIndex]
              setSelectedType(option?.id || null)
            } else {
              setSearchField(SEARCH_FIELDS[filterDropdownIndex]?.id)
            }
            setFilterDropdownOpen(false)
          }
        }
      }
      return {
        onBack: onBack,
        onLeft: () => {
          if (focusArea === 'field') {
            setFocusArea('filter')
            setActiveFilter('type')
          } else {
            onNavigateToMenu()
          }
        },
        onRight: () => {
          if (focusArea === 'filter') {
            setFocusArea('field')
            setActiveFilter('field')
          }
        },
        onUp: () => {},
        onDown: () => {
          setFocusArea('query')
        },
        onEnter: () => {
          setFilterDropdownIndex(0)
          setFilterDropdownOpen(true)
        },
        ...sortColorHandlers
      }
    }

    if (focusArea === 'retry' || (focusArea === 'results' && searchFailed && !displayedResults.length)) {
      return {
        onBack: exitDirectlyOnBack ? onBack : () => setFocusArea('query'),
        onUp: () => setFocusArea('query'),
        onDown: () => {
          if (displayedResults.length) setFocusArea('results')
        },
        onEnter: () => {
          if (searchFailed) retry()
        }
      }
    }

    if (focusArea === 'query') {
      return {
        onBack: () => {
          if (exitDirectlyOnBack) {
            onBack()
            return
          }
          // Remote Back while IME is open: dismiss input first, then leave search.
          if (isQueryInputFocused()) {
            queryInputRef.current?.blur()
            return
          }
          onBack()
        },
        onLeft: onNavigateToMenu,
        onRight: () => {
          leaveQueryForNavigation('filter')
          setActiveFilter('type')
        },
        onUp: () => {
          leaveQueryForNavigation('filter')
          setActiveFilter('type')
        },
        onDown: () => {
          if (searchFailed) {
            leaveQueryForNavigation('retry')
          } else if (displayedResults.length > 0) {
            leaveQueryForNavigation('results')
            setResultIndex(0)
          }
        },
        onEnter: () => {
          queryInputRef.current?.focus()
        },
        ...sortColorHandlers
      }
    }

    return {
      ...createGridNavigationHandlers({
        itemCount: displayedResults.length,
        itemsPerRow: resultsPerRow,
        focusedIndex: resultIndex,
        setFocusedIndex: (index) => {
          setScrollWithFocus(true)
          setResultIndex(index)
        },
        onSelect: (index) => {
          const item = displayedResults[index]
          if (item) {
            onSelectItem(item.id, item)
          }
        },
        onLeftEdge: onNavigateToMenu,
        onTopEdge: () => setFocusArea(searchFailed ? 'retry' : 'query')
      }),
      onBack: exitDirectlyOnBack ? onBack : () => setFocusArea('query'),
      ...sortColorHandlers
    }
  }, [focusArea, displayedResults, resultIndex, resultsPerRow, onBack, onSelectItem, onNavigateToMenu, filterDropdownOpen, filterDropdownIndex, currentDropdownOptions.length, activeFilter, typeOptions, isQueryInputFocused, exitDirectlyOnBack, leaveQueryForNavigation, sortColorHandlers, searchFailed, retry])

  useKeyboardNavigation(handlers, isActive)

  useScrollToFocused({
    containerRef: resultsContainerRef,
    focusedIndex: focusArea === 'results' ? resultIndex : null,
    itemSelector: '[data-result-index]',
    itemCount: displayedResults.length,
    enabled: scrollWithFocus
  })

  const selectedTypeName = useMemo(() => {
    if (!selectedType) return t.allTypes
    const type = contentTypes.find(ct => ct.id === selectedType)
    return type?.title || t.allTypes
  }, [selectedType, contentTypes, t.allTypes])

  const selectedFieldName = useMemo(() => {
    const found = SEARCH_FIELDS.find(f => f.id === searchField)
    return t[found?.labelKey || 'searchFieldAny']
  }, [searchField, t])

  const openFilter = (target: FilterTarget) => {
    setActiveFilter(target)
    leaveQueryForNavigation(target === 'type' ? 'filter' : 'field')
    let initial = 0
    if (target === 'type') {
      initial = selectedType ? typeOptions.findIndex(o => o.id === selectedType) : 0
    } else {
      initial = Math.max(0, SEARCH_FIELDS.findIndex(f => f.id === searchField))
    }
    setFilterDropdownIndex(Math.max(0, initial))
    setFilterDropdownOpen(true)
  }

  return (
    <div class="search-screen">
      <div class="search-header">
        <div class="search-icon" aria-hidden="true">
          <svg width="28" height="28" viewBox="0 0 24 24" fill="currentColor">
            <path d="M15.5 14h-.79l-.28-.27A6.471 6.471 0 0 0 16 9.5 6.5 6.5 0 1 0 9.5 16c1.61 0 3.09-.59 4.23-1.57l.27.28v.79l5 4.99L20.49 19l-4.99-5zm-6 0C7.01 14 5 11.99 5 9.5S7.01 5 9.5 5 14 7.01 14 9.5 11.99 14 9.5 14z" />
          </svg>
        </div>
        <div
          class={`search-input-container ${focusArea === 'query' ? 'focused' : ''}`}
          onClick={() => {
            setFocusArea('query')
            queryInputRef.current?.focus()
          }}
        >
          {searchField === 'actor' && <span class="search-field-badge">A</span>}
          {searchField === 'director' && <span class="search-field-badge">D</span>}
          {searchField === 'title' && <span class="search-field-badge">Aa</span>}
          <input
            ref={queryInputRef}
            class="search-query-input"
            type="text"
            value={query}
            placeholder={t.searchPlaceholder}
            autocomplete="off"
            autocorrect="off"
            spellcheck={false}
            onInput={(e) => {
              const value = (e.currentTarget as HTMLInputElement).value
              setQuery(value)
            }}
            onFocus={() => setFocusArea('query')}
          />
          {loading && displayedResults.length > 0 && (
            <span class="search-updating" role="status">{t.loading}</span>
          )}
        </div>
        <div class="search-filters">
          {contentTypes.length > 0 && (
            <div class="search-filter">
              <button
                class={`search-filter-button ${focusArea === 'filter' ? 'focused' : ''}`}
                onClick={() => openFilter('type')}
              >
                <span class="search-filter-label">{t.type}:</span>
                <span class="search-filter-value">{selectedTypeName}</span>
                <span class="search-filter-arrow">{filterDropdownOpen && activeFilter === 'type' ? '▲' : '▼'}</span>
              </button>
              {filterDropdownOpen && activeFilter === 'type' && (
                <div class="search-filter-dropdown">
                  {typeOptions.map((option, index) => (
                    <button
                      key={option.id || 'all'}
                      class={`search-filter-option ${filterDropdownIndex === index ? 'focused' : ''} ${selectedType === (option.id || null) ? 'selected' : ''}`}
                      onClick={() => {
                        setSelectedType(option.id || null)
                        setFilterDropdownOpen(false)
                      }}
                    >
                      {option.title || t.allTypes}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
          <div class="search-filter">
            <button
              class={`search-filter-button ${focusArea === 'field' ? 'focused' : ''}`}
              onClick={() => openFilter('field')}
            >
              <span class="search-filter-label">{t.searchField}:</span>
              <span class="search-filter-value">{selectedFieldName}</span>
              <span class="search-filter-arrow">{filterDropdownOpen && activeFilter === 'field' ? '▲' : '▼'}</span>
            </button>
            {filterDropdownOpen && activeFilter === 'field' && (
              <div class="search-filter-dropdown">
                {SEARCH_FIELDS.map((option, index) => (
                  <button
                    key={option.labelKey}
                    class={`search-filter-option ${filterDropdownIndex === index ? 'focused' : ''} ${searchField === option.id ? 'selected' : ''}`}
                    onClick={() => {
                      setSearchField(option.id)
                      setFilterDropdownOpen(false)
                    }}
                  >
                    {t[option.labelKey]}
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>
        {displayedResults.length > 0 && (
          <div class="collections-toolbar collections-toolbar--inline search-sort">
            <span class="collections-sort-label">{t.sort}</span>
            <button
              type="button"
              class={`collections-hint collections-hint-page ${sortMode === 'year' ? 'selected' : ''}`}
              onClick={() => setResultsSort('year')}
            >
              <RemoteKeyDots count={3} />
              <span class="collections-hint-label">{t.sortYear}</span>
            </button>
            <button
              type="button"
              class={`collections-hint collections-hint-top ${sortMode === 'rating' ? 'selected' : ''}`}
              onClick={() => setResultsSort('rating')}
            >
              <RemoteKeyDots count={4} />
              <span class="collections-hint-label">{t.sortRating}</span>
            </button>
          </div>
        )}
      </div>

      {searchFailed && (
        <div class="search-error">
          <span role="status">{t.errorLoading}</span>
          <button
            type="button"
            class={`search-filter-button ${focusArea === 'retry' || (focusArea === 'results' && !displayedResults.length) ? 'focused' : ''}`}
            onClick={retry}
          >
            {t.retry}
          </button>
        </div>
      )}
      <div class="search-results" ref={resultsContainerRef}>
        {loading && displayedResults.length === 0 && (
          <LoadingState />
        )}

        {!loading && !searchFailed && hasSearched && results.length === 0 && (
          <div class="search-empty">
            <span>{t.searchNoResults}</span>
          </div>
        )}

        {displayedResults.length > 0 && (
          <div
            class="search-results-grid"
            style={{ '--card-width': `${cardWidth > 0 ? cardWidth : 240}px` } as Record<string, string>}
          >
            {displayedResults.map((item, index) => (
              <div key={item.id} data-result-index={index}>
                <MovieCard
                  movie={item}
                  focused={focusArea === 'results' && resultIndex === index}
                  onHover={() => {
                    setScrollWithFocus(false)
                    // Keep IME open while typing — cards often appear under the pointer.
                    if (focusArea === 'query' || document.activeElement === queryInputRef.current) {
                      return
                    }
                    setFocusArea('results')
                    setResultIndex(index)
                  }}
                  onSelect={() => onSelectItem(item.id, item)}
                />
              </div>
            ))}
          </div>
        )}

        {!loading && !searchFailed && !hasSearched && (
          <div class="search-hint">
            <span>{t.searchHint}</span>
          </div>
        )}
      </div>
    </div>
  )
}
