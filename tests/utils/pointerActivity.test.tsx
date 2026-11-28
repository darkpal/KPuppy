import { describe, it, expect, vi, afterEach } from 'vitest'
import { render, fireEvent, cleanup } from '@testing-library/preact'
import { h } from 'preact'
import { MovieCard } from '../../src/components/MovieCard'
import { isPointerActive } from '../../src/utils/pointerActivity'
import { I18nProvider } from '../../src/i18n/context'
import type { MovieItem } from '../../src/api/kinopub'

const movie = {
  id: 1, title: 'Movie', type: 'movie', year: 2024, plot: '',
  posters: { small: '', medium: '', big: '' },
  rating: 0, imdbRating: 0, kinopoiskRating: 0, ratingPercentage: 0, quality: 0, views: 0
} as MovieItem

function move(x: number, y: number) {
  fireEvent.mouseMove(document, { screenX: x, screenY: y })
}

describe('pointer activity', () => {
  afterEach(() => {
    cleanup()
    // Leave the module in its default "pointer active" state for other tests.
    move(1, 1)
    move(2, 2)
  })

  it('ignores hover caused by a keyboard scroll under a parked cursor', () => {
    const onHover = vi.fn()
    const onSelect = vi.fn()
    render(<I18nProvider><MovieCard movie={movie} focused={false} onHover={onHover} onSelect={onSelect} /></I18nProvider>)
    const card = document.querySelector('.movie-card')!

    move(100, 100)
    move(120, 110)
    fireEvent.mouseEnter(card)
    expect(onHover).toHaveBeenCalledTimes(1)

    fireEvent.keyDown(document, { keyCode: 40 })
    expect(isPointerActive()).toBe(false)
    // Chromium repeats the last coordinates after the page scrolled.
    move(120, 110)
    fireEvent.mouseEnter(card)
    expect(onHover).toHaveBeenCalledTimes(1)

    // A click is always deliberate.
    fireEvent.click(card)
    expect(onSelect).toHaveBeenCalledTimes(1)

    move(125, 110)
    fireEvent.mouseEnter(card)
    expect(onHover).toHaveBeenCalledTimes(2)
  })

  it('lets focus follow the cursor again after a wheel gesture', () => {
    fireEvent.keyDown(document, { keyCode: 39 })
    expect(isPointerActive()).toBe(false)
    fireEvent.wheel(document, { deltaY: 100 })
    expect(isPointerActive()).toBe(true)
  })
})
