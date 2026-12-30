/* How a film starts on a Samsung TV. H.264 plays in the page. The browser does
   not refuse what it cannot play, the picture just stays still: time that does
   not move is the only sign, and then the next stream is tried. HEVC, and 4K
   with it, is left to the TV's own player, which only Media Station X reaches. */
import { useEffect, useRef } from 'preact/hooks'
import type { RefObject } from 'preact'
import { useI18n } from '../src/i18n'
import { getAudioTrackName, getTokens } from '../src/storage'
import type { Audio } from '../src/api/kinopub'

const KIND = 'kpuppy_samsung_kind'
const ORDER = 'kpuppy_order'
// How long each step may take. The old browser stands still while it fills its
// buffer, and such time is not counted.
const WAIT = { first: 15000, opening: 30000, known: 40000, playing: 20000, moving: 40000, word: 1500 }

const words = {
  ru: {
    wait: 'Загружаю…', other: '{a} не пошло, пробую другой поток', lower: '{a} на этом телевизоре не пошло, включаю {b}',
    none: 'Видео не началось. Выберите другое качество («вниз», затем OK) или другой сервер в настройках.',
    hand: 'Передаю фильм плееру телевизора…', voices: 'Озвучка',
    alone: '4K показывает только плеер Media Station X. Откройте KPuppy через него или выключите «Поддержка 4K» в настройках.',
    left: 'Media Station X не взял фильм. Включите его ещё раз, и если вместо фильма снова откроется список, нажмите в нём «4K не началось?».',
    old: 'Media Station X показывает старый список, с ним 4K не начнётся. Вернитесь в него, нажмите «Назад», выберите Exit и откройте Media Station X снова.',
    failed: 'Плеер телевизора не показал этот фильм. Снимите этот экран, OK его закроет. Без «Поддержки 4K» фильмы идут в 1080p.',
    home: 'Вернуться в KPuppy',
  },
  uk: {
    wait: 'Завантажую…', other: '{a} не пішло, пробую інший потік', lower: '{a} на цьому телевізорі не пішло, вмикаю {b}',
    none: 'Відео не почалося. Виберіть іншу якість («вниз», потім OK) або інший сервер у налаштуваннях.',
    hand: 'Передаю фільм плеєру телевізора…', voices: 'Озвучка',
    alone: '4K показує лише плеєр Media Station X. Відкрийте KPuppy через нього або вимкніть «Підтримка 4K» у налаштуваннях.',
    left: 'Media Station X не взяв фільм. Увімкніть його ще раз, і якщо замість фільму знову відкриється список, натисніть у ньому «4K не началось?».',
    old: 'Media Station X показує старий список, з ним 4K не почнеться. Поверніться до нього, натисніть «Назад», виберіть Exit і відкрийте Media Station X знову.',
    failed: 'Плеєр телевізора не показав цей фільм. Сфотографуйте цей екран, OK його закриє. Без «Підтримки 4K» фільми йдуть у 1080p.',
    home: 'Повернутися до KPuppy',
  },
  en: {
    wait: 'Loading…', other: '{a} has not started, trying another stream', lower: '{a} does not play on this TV, switching to {b}',
    none: 'The video has not started. Choose another quality (down, then OK) or another server in the settings.',
    hand: 'Handing the film to the TV’s own player…', voices: 'Audio',
    alone: 'Only Media Station X’s player shows 4K. Open KPuppy from it or turn off 4K support in the settings.',
    left: 'Media Station X has not taken the film. Start it once more, and if the list opens again instead of the film, press “4K не началось?” in it.',
    old: 'Media Station X shows an old list, and 4K does not start with it. Go back to it, press Back, choose Exit and open Media Station X again.',
    failed: 'The TV’s own player has not shown this film. Take a photo of this screen, OK closes it. Without 4K support films play in 1080p.',
    home: 'Back to KPuppy',
  },
  de: {
    wait: 'Wird geladen…', other: '{a} startet nicht, versuche einen anderen Stream', lower: '{a} läuft auf diesem Fernseher nicht, wechsle zu {b}',
    none: 'Das Video startet nicht. Wähle eine andere Qualität (nach unten, dann OK) oder einen anderen Server in den Einstellungen.',
    hand: 'Der Film geht an den Player des Fernsehers…', voices: 'Tonspur',
    alone: '4K zeigt nur der Player von Media Station X. Öffne KPuppy darüber oder schalte die 4K-Unterstützung in den Einstellungen aus.',
    left: 'Media Station X hat den Film nicht übernommen. Starte ihn noch einmal, und wenn statt des Films wieder die Liste erscheint, drücke dort „4K не началось?“.',
    old: 'Media Station X zeigt eine alte Liste, damit startet 4K nicht. Geh dorthin zurück, drücke „Zurück“, wähle Exit und öffne Media Station X neu.',
    failed: 'Der Player des Fernsehers hat den Film nicht gezeigt. Fotografiere diesen Bildschirm, OK schließt ihn. Ohne 4K-Unterstützung laufen Filme in 1080p.',
    home: 'Zurück zu KPuppy',
  },
}
const speech = (language: string) => words[language as keyof typeof words] ?? words.en

// ---- The journal of shim.js.
interface Journal { say: (text: string, kind?: string) => void; show: (on: boolean, why?: string) => void }
const journal = () => (window as unknown as { __journal?: Journal }).__journal
const say = (text: string) => journal()?.say(text, 'video')
export const showJournal = () => journal()?.show(true)
export const journalLabel = (language: string) => ({ ru: 'Журнал', uk: 'Журнал', de: 'Protokoll' })[language] ?? 'Log'

function memory(name: string, value?: string | null): string | null {
  try {
    if (value === null) localStorage.removeItem(name)
    else if (value !== undefined) localStorage.setItem(name, value)
    return localStorage.getItem(name)
  } catch { return null }
}

// ---- Which stream.
interface File { quality: string; codec?: string; url: { http?: string; hls?: string; hls2?: string; hls4?: string } }
const hevc = (file: File) => /265|hevc/i.test(file.codec ?? '') || file.quality === '2160p'

/** Whether a TV that has just signed in asks for 4K. The TVs of 2016 do without:
 *  their films stay in the page, in 1080p. */
export const takes4k = () => Number(!/Tizen 2\./.test(navigator.userAgent))

/** 4K, HEVC and HDR are one switch here: with HEVC on, the service gives every
 *  quality in HEVC, and that does not play through HLS. */
export function together(key: string, value: number): Record<string, number> {
  return key === 'support4k' ? { support4k: value, supportHevc: value, supportHdr: value } : { [key]: value }
}

/** Of two files of one quality, the one that plays in the page. */
export function best<T extends File>(files: T[], quality: string): T | undefined {
  const same = files.filter((f) => f.quality === quality)
  return same.find((f) => !hevc(f)) ?? same[0]
}

// HLS or a file: which of them plays here is known only once it has.
let kind = memory(KIND) ?? 'hls'

export function classic(file: File): string {
  const { http, hls } = file.url
  return (hevc(file) || kind === 'file' ? http || hls : hls || http)!
}

// ---- HEVC: by way of Media Station X, where outside.js finds the order.
export function outside(files: File[] | undefined, quality: string | undefined): boolean {
  const file = files && quality ? best(files, quality) : undefined
  return !!file && hevc(file)
}

/** A stream for the TV's own player: an address, or DASH from functions/film.mjs, and how its pieces are asked for. How
 *  it gets to where the film was left: the player's own way if nothing is said; with «jump» the picture comes first and
 *  moves then; «straight» plays from the beginning. `node` is the server that is asked for the pieces. */
interface Way { name: string; quality: string; url?: string; dash?: 'http' | 'https'; node?: string; jump?: boolean; straight?: boolean }
/** Every film has an address at one of Kino.watch's servers, but may lie at another: whichever is asked sends one on. */
const node = (file?: File) => /^https?:\/\/[^./]+\.([^/]+)/.exec(file?.url.hls ?? '')?.[1]
/** Everything it may try, the likeliest first. The player of 2016 does not open HEVC through HLS: that comes in
 *  fragments of MP4, which it knows only in DASH, and so the site lists the same fragments for it that way. The whole
 *  file it plays, but Kino.watch gives that from the beginning on only: whoever moves in it waits for minutes, and the
 *  player gives up. Newer TVs are said to do best with plain HLS; HLS2 has only the first voice. Where 4K does not play
 *  at all, 1080p may. */
export function ways(files: File[], quality: string, voice = 0): Way[] {
  const of = (which: string, ...names: Array<[string, 'hls' | 'hls2' | 'hls4' | 'http']>): Way[] => {
    const url = best(files, which)?.url ?? {}
    return names.filter(([, key]) => url[key]).map(([name, key]) => ({ name, quality: which, url: url[key]! }))
  }
  const file: [string, 'http'] = ['файл', 'http'], hls: [string, 'hls'] = ['HLS', 'hls']
  if (old()) {
    // Without encryption first: so Samsung's table has it for that year, and so it was seen to play.
    // One of the servers may not answer where the TV stands: then another is asked for the same film.
    const own = node(best(files, quality)), other = files.map(node).find((one) => one && one !== own)
    const dash: Way[] = !pieces(files, quality) ? [] : [
      { name: 'DASH', quality, dash: 'http', node: own }, { name: 'DASH 2', quality, dash: 'http', node: own, jump: true },
      ...(other ? [{ name: 'DASH', quality, dash: 'http' as const, node: other }] : []),
      ...(quality === '2160p' && pieces(files, '1080p') ? [{ name: 'DASH', quality: '1080p', dash: 'http' as const, node: node(best(files, '1080p')) }] : []),
      { name: 'DASH 3', quality, dash: 'https', node: own },
    ]
    const whole = [...of(quality, file), ...(quality === '2160p' ? of('1080p', file) : [])].map((way) => ({ ...way, straight: true }))
    if (dash.length || whole.length) return [...dash, ...whole]
  }
  const all = of(quality, hls, ['HLS2', 'hls2'], file, ['HLS4', 'hls4'])
  if (voice > 0) all.sort((a, b) => Number(a.name === 'HLS2') - Number(b.name === 'HLS2'))
  return quality === '2160p' ? [...all, ...of('1080p', hls, file)] : all
}
const old = () => /Tizen 2\./.test(navigator.userAgent)

const SIZES: Record<string, [number, number]> = { '2160p': [3840, 2160], '1080p': [1920, 1080], '720p': [1280, 720] }
/** What functions/film.mjs has to know of a film: where its pieces lie, how long it is and what its voices are. The
 *  page cannot look at the pieces themselves: the TV of 2016 refuses it those servers, with encryption, probably for
 *  not knowing who signs their certificates today, and without. Its player goes there all the same. */
export function pieces(files: File[], quality: string, seconds = 0, audios: Audio[] = []) {
  const file = best(files, quality), hls = file && hevc(file) && file.url.hls
  if (!hls || !old()) return null
  const [width, height] = SIZES[quality] ?? [854, 480]
  return {
    base: hls.replace(/\/[^/]*$/, ''), seconds, width, height,
    // A letter for each: all this goes into an address.
    audio: audios.map((a) => /^e/i.test(a.codec) ? 'e' : /ac-?3/i.test(a.codec) ? 'c' : 'a').join(''),
  }
}

interface Order {
  files: File[]; quality: string; title: string; poster?: string; position: number; seconds: number
  id: number; video: number; season?: number; voice: number; audios: Audio[]
}
/** In the storage, and once more in a cookie: inside Media Station X some
 *  browsers show outside.js a storage of its own. Null takes both away. */
function leaveOrder(order: { voices: string[]; ways: object[]; [more: string]: unknown } | null): void {
  const packed = (value: object) => btoa(unescape(encodeURIComponent(JSON.stringify(value))))
  // A cookie holds four thousand characters: the voices go first, then the last streams.
  const kept = order && { ...order, ways: order.ways.slice() }
  let text = kept ? packed(kept) : ''
  if (kept && text.length > 3800) text = packed({ ...kept, voices: kept.voices = [] })
  while (kept && text.length > 3800 && kept.ways.length > 1) { kept.ways.pop(); text = packed(kept) }
  memory(ORDER, order && JSON.stringify(order))
  document.cookie = `${ORDER}=${text}; path=/msx/; max-age=${order ? 120 : 0}${location.protocol === 'https:' ? '; SameSite=None; Secure' : ''}`
}

const chosen = () => speech(memory('kpuppy_language') ?? navigator.language.slice(0, 2))
/** What shim.js has read from the address: which list led here, and how the last film went. */
const come = window as unknown as { __list?: 'new' | 'old'; __failed?: boolean }
export function handOver({ audios, files, seconds, ...film }: Order): void {
  const text = chosen()
  if (come.__list === 'old') {
    say('не отдаю плееру телевизора: Media Station X держит старый список')
    notice(text.old, true)
    window.setTimeout(() => notice(null), 15000)
    return
  }
  notice(text.hand, true)
  const streams = ways(files, film.quality, film.voice), known: Record<string, string> = {}
  for (const { dash, quality } of streams) {
    if (dash) known[quality] = btoa(JSON.stringify(pieces(files, quality, seconds, audios))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
  }
  say(`отдаю плееру телевизора: ${streams.map((s) => `${s.name} ${s.quality}`).join(', ')}`)
  leaveOrder({
    ...film, ways: streams, pieces: streams[0]?.dash && known,
    voices: audios.map(getAudioTrackName), words: { voices: text.voices, home: text.home },
    home: `${location.protocol}//${location.host}/`, key: getTokens()?.access, at: Date.now(),
  })
  window.setTimeout(() => history.back(), 400)
  window.setTimeout(() => {
    leaveOrder(null)
    notice(text.alone, true)
    window.setTimeout(() => notice(null), 9000)
  }, 10000)
}

// ---- What is said over the picture.
let panel: HTMLElement | null = null
function notice(text: string | null, cover = false): void {
  if (!text) { panel?.parentNode?.removeChild(panel); panel = null; return }
  if (!panel) {
    panel = document.createElement('div')
    panel.style.cssText = 'position:fixed;left:0;right:0;top:0;bottom:0;padding-top:150px;z-index:1200;text-align:center;font:500 32px/44px sans-serif;color:#fff;pointer-events:none'
    panel.appendChild(document.createElement('span'))
    ;(panel.firstChild as HTMLElement).style.cssText = 'display:inline-block;max-width:1300px;padding:18px 34px;border-radius:14px;background:rgba(12,13,17,.88)'
    document.body.appendChild(panel)
  }
  panel.style.background = cover ? '#000' : 'none'
  panel.firstChild!.textContent = text
}

// An order that still lies here was found by nobody. Media Station X keeps the list
// that a link was opened from, even when it is closed in the meantime, and shows it
// again without asking outside.js: so it was until the list forbade that.
const lies = JSON.parse(memory(ORDER) ?? 'null') as { at: number } | null
const left = !!lies && Date.now() - lies.at < 120000
leaveOrder(null)
if (left) say('Media Station X фильм не взял')
const news = come.__list === 'old' ? chosen().old : left ? chosen().left : null
if (come.__failed) journal()?.show(true, chosen().failed)
if (news) {
  notice(news)
  window.setTimeout(() => notice(null), 15000)
}

// ---- The start itself.
type Held = HTMLVideoElement & { goal?: number }
const isHls = (video: HTMLVideoElement) => /\.m3u8/.test(video.currentSrc || video.src)

/** Asked to move in a file before it plays, the TV of 2016 holds the page for
 *  36 seconds. So a file starts from the beginning, out of sight, and moves then. */
export function seek(video: Held, time: number): void {
  if (isHls(video) || video.currentTime > 0) return move(video, time)
  video.goal = time
  video.muted = true
}
function move(video: HTMLVideoElement, time: number): void {
  const from = Date.now()
  video.currentTime = time
  if (Date.now() - from > 1000) say(`переход к нужному месту занял ${((Date.now() - from) / 1000).toFixed(0)} с`)
}

/** The old browser lets the decoder go only when told to. */
export function release(video: HTMLVideoElement): void {
  try { video.pause(); video.removeAttribute('src'); video.load() } catch { /* already gone */ }
}

interface Player {
  video: RefObject<HTMLVideoElement>
  url: string
  files: File[]
  qualities: string[]
  quality: string | null
  /** Loads this quality anew. */
  load: (quality: string) => void
}

export function useStart(player: Player): void {
  const text = speech(useI18n().language)
  const now = useRef(player)
  now.current = player

  useEffect(() => {
    const video = player.video.current as Held | null
    if (!video) return
    video.goal = undefined
    say(`есть: ${player.files.map((f) => `${f.quality} ${f.codec ?? ''}`.trim()).join(', ') || 'один поток'}`)
    let step: 'opening' | 'known' | 'playing' | 'moving' | 'began' = 'opening'
    let waited = 0, all = Date.now(), ticked = Date.now(), last = -1, moved = 0, told = false, over = 0
    // On a slow TV the stream may be known before the page listens: then it is told once more.
    let heard = false
    const listening = Date.now()
    const both = new Set<string>()
    // How it goes on: shown against passed.
    let passed = 0, shown = 0, waits = 0, mark = 30

    const at = (next: typeof step) => { step = next; waited = 0; told = false }
    const again = () => { at('opening'); all = Date.now(); last = -1; moved = 0 }
    const known = () => { heard = true; if (step === 'opening') at('known') }
    const plays = () => { heard = true; if (step === 'opening' || step === 'known') at('playing') }
    const start = () => {
      at('began')
      video.goal = undefined
      video.muted = false
      passed = shown = waits = 0
      mark = 30
      if (!over) notice(null)
      memory(KIND, kind = isHls(video) ? 'hls' : 'file')
      const tracks = (video as unknown as { audioTracks?: { length: number } }).audioTracks
      say(`пошло: ${now.current.quality}, ${kind === 'hls' ? 'HLS' : 'файл'}, ${video.videoWidth}×${video.videoHeight}, через ${((Date.now() - all) / 1000).toFixed(1)} с, дорожек звука ${tracks ? tracks.length : 'не видно'}`)
    }
    /** The other stream of this quality, then the next quality; false when there is nothing left. */
    const fail = (why: string): boolean => {
      const { files, quality, qualities, load } = now.current
      say(`не пошло: ${quality}: ${why}`)
      if (!quality) return false
      const file = best(files, quality), next = qualities[qualities.indexOf(quality) + 1]
      const same = file && !hevc(file) && !both.has(quality) && file.url.http && file.url.hls
      if (!same && !next) return false
      if (same) {
        both.add(quality)
        kind = isHls(video) ? 'file' : 'hls'
      }
      notice((same ? text.other : text.lower.replace('{b}', next)).replace('{a}', quality))
      window.clearTimeout(over)
      over = window.setTimeout(() => { over = 0; if (step === 'began') notice(null) }, 6000)
      load(same ? quality : next)
      again()
      return true
    }
    const tick = window.setInterval(() => {
      const gap = Date.now() - ticked, time = video.currentTime
      ticked = Date.now()
      if (step === 'began') {
        if (!video.paused && mark < 1000) {
          passed += gap
          if (time > last && time - last < 3) shown += time - last
          if (passed > mark * 1000) { say(`за ${mark} с показано ${shown.toFixed(0)}, ожиданий ${waits}`); mark *= 4 }
        }
        last = time
        return
      }
      if (gap > 3000) say(`страница стояла ${(gap / 1000).toFixed(0)} с`)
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
      if (moved >= 2) {
        const goal = video.goal
        if (goal === undefined || (step === 'moving' && time > goal - 15)) return start()
        if (step !== 'moving') {
          say(`играет с начала через ${((Date.now() - all) / 1000).toFixed(1)} с, перехожу к месту`)
          at('moving')
          move(video, goal)
          last = -1
          moved = 0
          return
        }
      }
      waited += Math.min(gap, 1000)
      if (step === 'moving' && waited > WAIT.moving) {
        say('к месту не перешло')
        return start()
      }
      if (waited > (step === 'opening' && memory(KIND) !== kind ? WAIT.first : WAIT[step])) {
        if (fail(step === 'opening' ? 'не открылось' : step === 'known' ? 'не начало играть' : 'время стоит')) return
        if (!told) notice(text.none)
        told = true
      } else if (Date.now() - all > WAIT.word && !over && !told) notice(text.wait, video.goal !== undefined)
    }, 400)
    const refused = (event: Event) => {
      if (event.target === video && video.getAttribute('src') && fail(`ошибка ${video.error?.code ?? ''}`)) event.stopPropagation()
    }
    // Until it is in its place, nobody is to write down where it stands.
    const hush = (event: Event) => { if (event.target === video && video.goal !== undefined) event.stopPropagation() }
    const waiting = () => { waits++ }
    document.addEventListener('error', refused, true)
    document.addEventListener('timeupdate', hush, true)
    video.addEventListener('waiting', waiting)
    video.addEventListener('loadstart', again)
    video.addEventListener('loadedmetadata', known)
    video.addEventListener('play', known)
    video.addEventListener('playing', plays)
    return () => {
      window.clearInterval(tick)
      window.clearTimeout(over)
      document.removeEventListener('error', refused, true)
      document.removeEventListener('timeupdate', hush, true)
      video.removeEventListener('waiting', waiting)
      video.removeEventListener('loadstart', again)
      video.removeEventListener('loadedmetadata', known)
      video.removeEventListener('play', known)
      video.removeEventListener('playing', plays)
      notice(null)
    }
  }, [player.url])

  useEffect(() => {
    const video = player.video.current
    return () => { if (video) release(video) }
  }, [])
}
