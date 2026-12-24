/* The TV's browser does not refuse what it cannot play: the picture just
   stays still. Time that does not move is the only sign; then a lower quality
   is taken, and the TV's own memory keeps that 4K does not go here. */
import { useEffect, useRef } from 'preact/hooks'
import type { RefObject } from 'preact'
import { useI18n } from '../src/i18n'

const UHD = '2160p'
const KEPT = 'kpuppy_samsung_uhd'
// How long each step may take. The old browser stands still while it fills its
// buffer, 36 seconds for a 4K film once: such time is not counted.
const WAIT = { opening: 30000, known: 40000, playing: 20000, word: 3000 }

const words = {
  ru: { wait: 'Загружаю…', long: 'Загружаю 4K. Начало может занять до минуты…', lower: '{a} на этом телевизоре не пошло, включаю {b}', none: 'Видео не началось. Выберите другое качество («вниз», затем OK) или другой сервер в настройках.' },
  uk: { wait: 'Завантажую…', long: 'Завантажую 4K. Початок може тривати до хвилини…', lower: '{a} на цьому телевізорі не пішло, вмикаю {b}', none: 'Відео не почалося. Виберіть іншу якість («вниз», потім OK) або інший сервер у налаштуваннях.' },
  en: { wait: 'Loading…', long: 'Loading 4K. It may take up to a minute to start…', lower: '{a} does not play on this TV, switching to {b}', none: 'The video has not started. Choose another quality (down, then OK) or another server in the settings.' },
  de: { wait: 'Wird geladen…', long: '4K wird geladen. Der Start kann bis zu einer Minute dauern…', lower: '{a} läuft auf diesem Fernseher nicht, wechsle zu {b}', none: 'Das Video startet nicht. Wähle eine andere Qualität (nach unten, dann OK) oder einen anderen Server in den Einstellungen.' },
}

interface Journal { say: (text: string, kind?: string) => void; show: (on: boolean) => void }
const journal = () => (window as unknown as { __journal?: Journal }).__journal
const say = (text: string) => journal()?.say(text, 'video')
export const showJournal = () => journal()?.show(true)
export const journalLabel = (language: string) => ({ ru: 'Журнал', uk: 'Журнал', de: 'Protokoll' })[language] ?? 'Log'

function kept(value?: string): string | null {
  try {
    if (value !== undefined) localStorage.setItem(KEPT, value)
    return localStorage.getItem(KEPT)
  } catch { return null }
}

/** Whether to ask the service for 4K on a TV that has just signed in. */
export function takes4k(): number {
  const known = kept()
  return known ? Number(known === 'yes') : Number(!/Tizen 2\./.test(navigator.userAgent))
}

/** Best first; 4K goes last where it is known not to play. */
export function inOrder<T extends string>(qualities: T[]): T[] {
  if (kept() !== 'no' || !qualities.some((q) => q !== UHD)) return qualities
  return [...qualities.filter((q) => q !== UHD), ...qualities.filter((q) => q === UHD)]
}

interface File { quality: string; codec?: string; url: { http?: string; hls?: string } }
const hevc = (file: File) => /265|hevc/i.test(file.codec ?? '') || file.quality === UHD

/** Of two files of one quality, the one that plays through HLS as well. */
export function best<T extends File>(files: T[], quality: string): T | undefined {
  const same = files.filter((f) => f.quality === quality)
  return same.find((f) => !hevc(f)) ?? same[0]
}

/** HEVC goes here only from a file: through HLS the picture stays black. */
export function classic(file: File): string {
  return hevc(file) && file.url.http ? file.url.http : file.url.hls!
}

/** Moves and tells how long the page stood still for it. */
export function seek(video: HTMLVideoElement, time: number): void {
  const from = Date.now()
  video.currentTime = time
  if (Date.now() - from > 1000) say(`переход к нужному месту занял ${((Date.now() - from) / 1000).toFixed(0)} с`)
}

/** The old browser lets the decoder go only when told to. */
export function release(video: HTMLVideoElement): void {
  try { video.pause(); video.removeAttribute('src'); video.load() } catch { /* already gone */ }
}

let panel: HTMLElement | null = null
function notice(text: string | null): void {
  if (!text) { panel?.parentNode?.removeChild(panel); panel = null; return }
  if (!panel) {
    panel = document.createElement('div')
    panel.style.cssText = 'position:fixed;left:0;right:0;top:150px;z-index:1200;text-align:center;font:500 32px/44px sans-serif;color:#fff;pointer-events:none'
    panel.appendChild(document.createElement('span'))
    ;(panel.firstChild as HTMLElement).style.cssText = 'display:inline-block;max-width:1300px;padding:18px 34px;border-radius:14px;background:rgba(12,13,17,.88)'
    document.body.appendChild(panel)
  }
  panel.firstChild!.textContent = text
}

interface Player {
  video: RefObject<HTMLVideoElement>
  url: string
  files: File[]
  qualities: string[]
  quality: string | null
  voice: number
  lower: (quality: string) => void
}

export function useStart(player: Player): void {
  const { language } = useI18n()
  const now = useRef(player)
  now.current = player
  const text = words[language as keyof typeof words] ?? words.en

  useEffect(() => {
    const video = player.video.current
    if (!video) return
    say(`есть: ${player.files.map((f) => `${f.quality} ${f.codec ?? ''}`.trim()).join(', ') || 'один поток'}`)
    let step: 'opening' | 'known' | 'playing' | 'began' = 'opening'
    let waited = 0, all = Date.now(), ticked = Date.now(), last = -1, moved = 0, told = false, over = 0
    // On a slow TV the stream may be known before the page listens: then it is told once more.
    let heard = false
    const listening = Date.now()

    const at = (next: typeof step) => { step = next; waited = 0; told = false }
    const again = () => { at('opening'); all = Date.now(); last = -1; moved = 0 }
    const known = () => { heard = true; if (step === 'opening') at('known') }
    const plays = () => { heard = true; if (step === 'opening' || step === 'known') at('playing') }
    const start = () => {
      at('began')
      if (!over) notice(null)
      const { quality, voice } = now.current
      const tracks = (video as unknown as { audioTracks?: { length: number; [i: number]: { enabled: boolean } } }).audioTracks
      say(`пошло: ${quality}, ${/\.m3u8/.test(video.currentSrc || video.src) ? 'HLS' : 'файл'}, ${video.videoWidth}×${video.videoHeight}, через ${((Date.now() - all) / 1000).toFixed(1)} с, дорожек звука ${tracks ? tracks.length : 'не видно'}`)
      if (quality === UHD) {
        kept('yes')
        if (tracks && tracks.length > 1 && voice > 0) for (let i = 0; i < tracks.length; i++) tracks[i].enabled = i === Math.min(voice, tracks.length - 1)
      }
    }
    /** False when there is nothing lower to go to. */
    const fail = (why: string): boolean => {
      const { quality, qualities, lower } = now.current
      const rest = qualities.filter((q) => q !== UHD)
      const next = quality === UHD ? rest[0] : rest[rest.indexOf(quality ?? '') + 1]
      say(`не пошло: ${quality}: ${why}`)
      if (quality === UHD) kept('no')
      if (!quality || !next) return false
      notice(text.lower.replace('{a}', quality === UHD ? '4K' : quality).replace('{b}', next))
      window.clearTimeout(over)
      over = window.setTimeout(() => { over = 0; if (step === 'began') notice(null) }, 6000)
      lower(next)
      again()
      return true
    }
    const tick = window.setInterval(() => {
      const gap = Date.now() - ticked
      ticked = Date.now()
      if (step === 'began') return
      if (gap > 3000) say(`страница стояла ${(gap / 1000).toFixed(0)} с`)
      const time = video.currentTime
      if (!heard && video.paused && video.readyState > 0 && Date.now() - listening > 700) {
        heard = true
        const event = document.createEvent('Event')
        event.initEvent('loadedmetadata', false, false)
        video.dispatchEvent(event)
        say('повторил: поток известен')
        return
      }
      if (video.paused && video.readyState > 0) { waited = 0; last = time; return }
      moved = last >= 0 && time > last && time - last < 2 ? moved + 1 : 0
      last = time
      if (moved >= 2) return start()
      waited += Math.min(gap, 1000)
      if (waited > WAIT[step]) {
        if (fail(`${step === 'opening' ? 'не открылось' : step === 'known' ? 'не начало играть' : 'время стоит'}`)) return
        if (!told) notice(text.none)
        told = true
      } else if (Date.now() - all > WAIT.word && !over && !told) notice(now.current.quality === UHD ? text.long : text.wait)
    }, 400)
    const refused = (event: Event) => {
      if (event.target === video && video.getAttribute('src') && fail(`ошибка ${video.error?.code ?? ''}`)) event.stopPropagation()
    }
    video.addEventListener('loadstart', again)
    video.addEventListener('loadedmetadata', known)
    video.addEventListener('play', known)
    video.addEventListener('playing', plays)
    document.addEventListener('error', refused, true)
    return () => {
      window.clearInterval(tick)
      window.clearTimeout(over)
      video.removeEventListener('loadstart', again)
      video.removeEventListener('loadedmetadata', known)
      video.removeEventListener('play', known)
      video.removeEventListener('playing', plays)
      document.removeEventListener('error', refused, true)
      notice(null)
    }
  }, [player.url])

  useEffect(() => {
    const video = player.video.current
    return () => { if (video) release(video) }
  }, [])
}
