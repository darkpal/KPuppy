import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { render, fireEvent, waitFor, cleanup, act } from '@testing-library/preact'
import { h } from 'preact'
import { useState } from 'preact/hooks'
import { MainScreen } from '../../src/screens/MainScreen'
import { MovieRow } from '../../src/components/MovieRow'
import { MovieCard } from '../../src/components/MovieCard'
import { I18nProvider } from '../../src/i18n/context'
import { KEY_CODES } from '../../src/hooks/useKeyboardNavigation'
import * as kinopub from '../../src/api/kinopub'
import type { MovieItem } from '../../src/api/kinopub'

/** Every poster render is counted; one poster per card. */
const posterRenders = vi.hoisted(() => ({ count: 0 }))

vi.mock('../../src/components/PosterImage', () => ({
  PosterImage: ({ src }: { src?: string }) => {
    posterRenders.count += 1
    return src ? <img class="movie-card-image" src={src} /> : null
  }
}))

vi.mock('../../src/api/kinopub', async () => {
  const actual = await vi.importActual<typeof import('../../src/api/kinopub')>('../../src/api/kinopub')
  return { ...actual, getItems: vi.fn(), getWatching: vi.fn(), getFreshItems: vi.fn() }
})

function movie(id: number): MovieItem {
  return {
    id,
    title: `Movie ${id}`,
    type: 'movie',
    year: 2024,
    plot: '',
    posters: { small: '', medium: `https://img.test/${id}.jpg`, big: '' },
    rating: 8,
    imdbRating: 7,
    kinopoiskRating: 8,
    ratingPercentage: 80,
    quality: 1080,
    views: 1
  } as MovieItem
}

function withI18n(ui: preact.ComponentChild) {
  return <I18nProvider>{ui}</I18nProvider>
}

describe('render work per remote key press', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    posterRenders.count = 0
    let base = 0
    const page = () => {
      base += 1000
      return Promise.resolve({
        items: Array.from({ length: 20 }, (_, i) => movie(base + i)),
        pagination: { current: 1, total: 5, totalItems: 100, perpage: 20 }
      })
    }
    vi.mocked(kinopub.getWatching).mockResolvedValue(Array.from({ length: 20 }, (_, i) => movie(i + 1)))
    vi.mocked(kinopub.getItems).mockImplementation(page)
    vi.mocked(kinopub.getFreshItems).mockImplementation(page)
  })

  afterEach(() => cleanup())

  it('re-renders only the cards whose focus changed on the home screen', async () => {
    const onFocusChange = vi.fn()
    render(withI18n(
      <MainScreen
        onBack={vi.fn()}
        onSelectItem={vi.fn()}
        onNavigateToMenu={vi.fn()}
        isActive
        onFocusChange={onFocusChange}
      />
    ))
    await waitFor(() => expect(document.querySelectorAll('.movie-card').length).toBe(180))
    await act(async () => { await new Promise(resolve => setTimeout(resolve, 20)) })

    posterRenders.count = 0
    await act(async () => { fireEvent.keyDown(document, { keyCode: KEY_CODES.RIGHT }) })
    // Previously 180 (every mounted card). Now: the card that lost focus and
    // the one that gained it.
    expect(posterRenders.count).toBe(2)
    expect(document.querySelectorAll('.movie-card.focused').length).toBe(1)
    expect(onFocusChange).toHaveBeenLastCalledWith(0, 1)

    posterRenders.count = 0
    await act(async () => { fireEvent.keyDown(document, { keyCode: KEY_CODES.DOWN }) })
    expect(posterRenders.count).toBe(2)
    expect(onFocusChange).toHaveBeenLastCalledWith(1, 0)
  })

  it('keeps callbacks fresh although memoized cards skip re-rendering', () => {
    const item = movie(1)
    const first = vi.fn()
    const second = vi.fn()
    let setHandler: (fn: () => void) => void = () => {}
    function Harness() {
      const [handler, set] = useState(() => first)
      setHandler = fn => set(() => fn)
      return <MovieCard movie={item} focused={false} onSelect={handler} />
    }
    render(withI18n(<Harness />))
    posterRenders.count = 0
    act(() => setHandler(second))
    expect(posterRenders.count).toBe(0)

    fireEvent.click(document.querySelector('.movie-card')!)
    expect(first).not.toHaveBeenCalled()
    expect(second).toHaveBeenCalledTimes(1)
  })

  it('does not request posters for a row that is not near the viewport yet', () => {
    const movies = [movie(1), movie(2), movie(3)]
    const view = render(withI18n(
      <MovieRow title="Row" movies={movies} focusedIndex={null} loadImages={false} />
    ))
    expect(document.querySelectorAll('.movie-card').length).toBe(3)
    expect(document.querySelectorAll('.movie-card-image').length).toBe(0)

    view.rerender(withI18n(
      <MovieRow title="Row" movies={movies} focusedIndex={null} loadImages />
    ))
    expect(document.querySelectorAll('.movie-card-image').length).toBe(3)
  })

  it('mounts only the cards near the visible part of a long row', async () => {
    const movies = Array.from({ length: 40 }, (_, i) => movie(i + 1))
    const offsetLeft = vi.spyOn(HTMLElement.prototype, 'offsetLeft', 'get').mockImplementation(function (this: HTMLElement) {
      const parent = this.parentElement
      return parent ? Array.prototype.indexOf.call(parent.children, this) * 262 : 0
    })
    const clientWidth = vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1700)
    const titles = () => Array.from(document.querySelectorAll('.movie-card-title')).map(node => node.textContent)
    try {
      const view = render(withI18n(<MovieRow title="Row" movies={movies} focusedIndex={0} />))
      // ceil(1700 / 262) = 7 visible + 6 ahead, rounded up to an even end
      await waitFor(() => expect(document.querySelectorAll('.movie-card').length).toBe(14))
      expect(titles()[0]).toBe('Movie 1')
      const spacers = document.querySelectorAll<HTMLElement>('.movie-grid-spacer')
      expect(spacers[0].style.width).toBe('0px')
      const endPadding = 1700 - 84 - 262
      expect(spacers[1].style.width).toBe(`${26 * 262 + endPadding}px`)

      // Focus far to the right before the row scrolled: that card must be mounted and focused.
      view.rerender(withI18n(<MovieRow title="Row" movies={movies} focusedIndex={20} />))
      await waitFor(() => expect(document.querySelector('.movie-card.focused .movie-card-title')?.textContent).toBe('Movie 21'))

      // Once the row has scrolled there, the cards left behind are released.
      const grid = document.querySelector('.movie-grid') as HTMLElement
      grid.scrollLeft = 20 * 262 - 700
      fireEvent.scroll(grid)
      await waitFor(() => expect(titles()[0]).toBe('Movie 13'))
      expect(document.querySelector('.movie-card.focused .movie-card-title')?.textContent).toBe('Movie 21')
      expect(document.querySelectorAll<HTMLElement>('.movie-grid-spacer')[0].style.width).toBe(`${12 * 262}px`)
    } finally {
      offsetLeft.mockRestore()
      clientWidth.mockRestore()
    }
  })
})
