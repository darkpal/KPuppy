// A made-up Kino.watch beside the page, for checks without the real one.
import { createServer } from 'node:http'
import { existsSync, readFileSync, statSync } from 'node:fs'
import { extname, join, normalize } from 'node:path'
import { fileURLToPath } from 'node:url'
import { list as pieces } from '../functions/film.mjs'

const here = (path) => fileURLToPath(new URL(path, import.meta.url))
const site = here('../out/site'), clips = here('./clip'), posters = here('./posters')
const port = Number(process.argv[2] || 8123), origin = `http://127.0.0.1:${port}`
const names = ['Маяк на краю света', 'Последний трамвай', 'Полярный день', 'Тихая гавань', 'Город без карт', 'Письма с юга', 'Высота', 'Дом у переправы', 'Северный ветер', 'Обратный отсчёт', 'Стеклянный сад', 'Зимний причал']
const genres = [{ id: 1, title: 'Комедия', type: 'movie' }, { id: 2, title: 'Драма', type: 'movie' }, { id: 3, title: 'Фантастика', type: 'movie' }]
const countries = [{ id: 1, title: 'Франция' }, { id: 2, title: 'Норвегия' }, { id: 3, title: 'Украина' }]
const poster = (id) => { const u = `${origin}/poster/${id % 24}.jpg`; return { small: u, medium: u, big: u, wide: `${origin}/poster/wide${id % 6}.jpg` } }
const item = (id) => ({
  id, title: `${names[id % names.length]}${id % 3 ? '' : ' / The Trial ' + id}`, type: id % 4 === 3 ? 'serial' : 'movie', subtype: '', year: 1990 + (id * 7) % 36,
  plot: 'Смотритель маяка находит письмо, которое шло к нему тридцать лет. Он закрывает дверь на ключ и впервые уезжает с острова, чтобы найти того, кто его написал. По дороге письмо читают всё новые люди, и у каждого своя догадка.',
  posters: poster(id), rating: 100, imdb_rating: 6 + (id % 30) / 10, kinopoisk_rating: 6.2 + (id % 25) / 10, rating_percentage: 80, quality: id % 2 ? 2160 : 1080, views: 1000 + id,
  director: 'Анна Берг, Поль Жиро', cast: 'Мария Линд, Томас Вик, Ева Норд, Янис Калн, Олег Марин, Софи Дюран', genres: genres.slice(0, 1 + id % 3), countries: countries.slice(0, 1 + id % 2),
  duration: { average: 6300, total: 6300 }, total: 8, watched: id % 8, new: id % 5,
})
const audios = [{ id: 1, index: 1, codec: 'aac', channels: 2, lang: 'rus', type: { id: 1, title: 'Дубляж', short_title: 'Дуб' }, author: null }, { id: 2, index: 2, codec: 'aac', channels: 6, lang: 'eng', type: { id: 2, title: 'Оригинал', short_title: 'Ориг' }, author: null }]
// The third word names the 4K file, and with it how it behaves in walk.js: «uhd» plays,
// «slow-uhd» holds the page for a while first, «stuck-uhd» never starts. HEVC never does through
// HLS, and with «no-hls» as the fourth word nothing does.
const kind = process.argv[3], hls = (name) => `${origin}/clip/${name}/master.m3u8`
const device = { support4k: 1, supportHevc: 1, supportHdr: 1, supportSsl: 1, mixedPlaylist: 0 }
const hevc = (quality) => ({ quality, codec: 'h265', url: {
  http: `${origin}/clip/${kind}.mp4?${quality}`, hls: `${origin}/clip/stuck/${quality}/master-v1a1.m3u8`,
  hls2: `${origin}/clip/stuck/hls2/${quality}.m3u8`, hls4: `${origin}/clip/stuck/hls4/${quality}.m3u8`,
} })
const files = () => device.supportHevc && kind
  ? ['2160p', '1080p', '720p'].map(hevc)
  : ['1080p', '720p'].map((quality) => ({ quality, codec: 'h264', url: { http: `${origin}/clip/hd.mp4`, hls: hls(process.argv[4] === 'no-hls' ? 'stuck' : 'hd') } }))
const full = (id) => {
  const base = item(id)
  if (base.type === 'serial') base.seasons = [1, 2].map((number) => ({ number, title: `Сезон ${number}`, watching: { status: 0 }, episodes: Array.from({ length: 8 }, (_, e) => ({ id: id * 100 + number * 10 + e, number: e + 1, title: `Серия ${e + 1}`, thumbnail: `${origin}/poster/${e}.jpg`, duration: 2700, watching: { status: 0, time: e ? 0 : 600 }, audios, files: [] })) }))
  else base.videos = [{ id: id * 100, number: 1, title: '', thumbnail: `${origin}/poster/${id % 24}.jpg`, duration: 6300, watching: { status: 0, time: 0 }, audios, files: [] }]
  return base
}
const list = (query, from = 1) => {
  const page = Math.max(1, Number(query.get('page')) || 1), perpage = Number(query.get('perpage')) || 20
  return { status: 200, items: Array.from({ length: perpage }, (_, i) => item(from + (page - 1) * perpage + i)), pagination: { current: page, total: 20, total_items: 20 * perpage, perpage } }
}
let polls = 0
const service = {
  'POST /oauth2/token': () => ({ access_token: 'made-up', refresh_token: 'made-up', expires_in: 86400 }),
  'GET /v1/user': () => ({ user: { username: 'proba', avatar: '', subscription: { active: true, end_time: 1900000000, days: 300 } } }),
  'GET /v1/device/info': () => ({ device: { id: 1, settings: { ...Object.fromEntries(Object.entries(device).map(([name, value]) => [name, { value }])), serverLocation: { value: [{ id: 1, label: 'Нидерланды', selected: 1 }, { id: 2, label: 'Россия', selected: 0 }] }, streamingType: { value: [{ id: 1, label: 'HLS', selected: 1 }, { id: 2, label: 'HLS4', selected: 0 }] } } } }),
  'GET /v1/items': (q) => list(q), 'GET /v1/items/fresh': (q) => list(q, 40), 'GET /v1/items/hot': (q) => list(q, 80), 'GET /v1/items/popular': (q) => list(q, 120),
  'GET /v1/items/search': (q) => list(q, 7), 'GET /v1/items/similar': (q) => list(q, 200),
  'GET /v1/items/media-links': () => ({ files: files(), subtitles: [{ lang: 'rus', shift: 0, embed: false, forced: false, url: `${origin}/clip/words.srt`, file: 'words.srt' }] }),
  'GET /v1/watching/movies': () => ({ items: [4, 8, 12].map(item) }), 'GET /v1/watching/serials': () => ({ items: [3, 7, 11, 15].map(item) }),
  'GET /v1/watching': (q) => ({ item: full(Number(q.get('id'))) }), 'GET /v1/watching/marktime': () => ({ status: 200 }), 'GET /v1/watching/toggle': () => ({ status: 200 }),
  'GET /v1/genres': () => ({ items: genres }), 'GET /v1/countries': () => ({ items: countries }), 'GET /v1/types': () => ({ items: [{ id: 'movie', title: 'Фильмы' }, { id: 'serial', title: 'Сериалы' }, { id: 'concert', title: 'Концерты' }] }),
  'GET /v1/collections': (q) => ({ items: Array.from({ length: 20 }, (_, i) => ({ id: i + 1, title: `Подборка ${i + 1}`, count: 12 + i, posters: poster(i) })), pagination: { current: Number(q.get('page')) || 1, total: 3, perpage: 20 } }),
  'GET /v1/collections/view': () => ({ items: [1, 2, 3, 4, 5, 6].map(item) }),
  'GET /v1/history': () => ({ history: Array.from({ length: 20 }, (_, i) => ({ item: item(i + 1), media: { id: i, number: 1, snumber: 1, title: 'Серия 1', thumbnail: `${origin}/poster/${i}.jpg`, duration: 2700 }, time: 900, last_seen: 1798000000 - i * 40000, counter: 1 })), pagination: { current: 1, total: 1, perpage: 50 } }),
  'GET /v1/bookmarks': () => ({ items: [{ id: 1, title: 'Посмотреть', count: 6, views: 0, created: 0, updated: 0 }] }), 'GET /v1/bookmarks/1': (q) => list(q, 30), 'GET /v1/bookmarks/get-item-folders': () => ({ folders: [] }),
  'GET /v1/tv': () => ({ channels: Array.from({ length: 12 }, (_, i) => ({ id: i + 1, title: `Канал ${i + 1}`, stream: `${origin}/clip/hd/master.m3u8`, logos: { s: `${origin}/poster/${i}.jpg` } })) }),
}
const types = { '.html': 'text/html; charset=utf-8', '.js': 'application/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.json': 'application/json; charset=utf-8', '.jpg': 'image/jpeg', '.png': 'image/png', '.m3u8': 'application/vnd.apple.mpegurl', '.ts': 'video/mp2t', '.m4s': 'video/mp4', '.mp4': 'video/mp4' }
const serve = (request, response) => {
  const url = new URL(request.url, origin)
  let body = ''
  request.on('data', (part) => { body += part }).on('end', () => {
    if (url.pathname.startsWith('/service/')) {
      const path = url.pathname.slice(8)
      let answer, status = 200
      if (/settings$/.test(path)) { Object.assign(device, JSON.parse(body)); console.log('settings asked:', body) }
      if (path === '/oauth2/device') {
        if (body.includes('device_code&')) { polls = 0; answer = { code: 'made-up', user_code: 'PROBA1', verification_uri: 'https://kino.watch/device', expires_in: 600, interval: 2 } }
        else if (++polls < 2) { status = 400; answer = { error: 'authorization_pending' } }
        else answer = { access_token: 'made-up', refresh_token: 'made-up', expires_in: 86400 }
      } else if (/^\/v1\/items\/\d+$/.test(path)) answer = { item: full(Number(path.split('/').pop())) }
      else if (service[`${request.method} ${path}`]) { if (/marktime/.test(path)) console.log('marktime', url.search, request.headers.authorization ? 'with the key' : 'WITHOUT THE KEY'); answer = service[`${request.method} ${path}`](url.searchParams) }
      else if (false) answer = service[`${request.method} ${path}`](url.searchParams)
      else { answer = { status: 200, items: [] }; if (request.method === 'GET') console.log('no answer made up for', request.method, path) }
      response.writeHead(status, { 'content-type': 'application/json; charset=utf-8' })
      return response.end(JSON.stringify(answer))
    }
    const path = normalize(url.pathname)
    if (path.startsWith('/film/')) {
      const [, , what, voice, way, ...rest] = path.split('/')
      response.writeHead(200, { 'content-type': 'application/dash+xml', 'access-control-allow-origin': '*' })
      return response.end(pieces(JSON.parse(Buffer.from(what, 'base64url').toString()), Number(voice), way, rest.length > 1 ? rest[0] : undefined))
    }
    const file = path.startsWith('/clip/') ? join(clips, path.slice(5)) : path.startsWith('/poster/') ? join(posters, path.slice(8)) : join(site, path.endsWith('/') ? `${path}index.html` : path)
    if (!existsSync(file) || !statSync(file).isFile()) { response.writeHead(404); return response.end('no such file') }
    response.writeHead(200, { 'content-type': types[extname(file)] || 'application/octet-stream', 'access-control-allow-origin': '*' })
    response.end(readFileSync(file))
  })
}
createServer(serve).listen(port, '127.0.0.1', () => console.log('listening', origin))
createServer(serve).listen(port + 2, '127.0.0.1') // the same with a storage of its own, for msx.html?apart
createServer((request, response) => {
  response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' })
  response.end(readFileSync(here('./msx.html')))
}).listen(port + 1, '127.0.0.1')
