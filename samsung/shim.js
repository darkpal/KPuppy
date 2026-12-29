/* Runs before everything, by hand in ES5: what the old browser names
   otherwise, the way to the service, and a journal for a photo. */
(function () {
  if (typeof globalThis === 'undefined') window.globalThis = window

  // ---- The journal: the settings show it, an error on the way in does so by itself.
  // What concerns video stands apart, so that nothing pushes it out.
  var lines = [], films = []
  var started = new Date().getTime()
  function say(text, kind) {
    var list = kind === 'video' ? films : lines, last = list[list.length - 1]
    var at = ((new Date().getTime() - started) / 1000).toFixed(1), same = text.replace(/ за \d+ мс/, '')
    if (last && last.same === same) { last.n++; last.at = at } else list.push({ at: at, text: text, same: same, n: 1 })
    if (list.length > 200) list.shift()
    if (open()) draw()
  }
  function told(list) {
    var out = []
    for (var i = 0; i < list.length; i++) out.push(list[i].at + '  ' + list[i].text + (list[i].n > 1 ? '  ×' + list[i].n : ''))
    return out
  }
  // The last film in the TV's own player: its report stays until the next one, for the photo is taken later.
  var film = null, why = ''
  function report() {
    if (!film || !film.lines || !film.lines.length) return ''
    var at = film.at ? new Date(film.at) : null
    function two(n) { return (n < 10 ? '0' : '') + n }
    return 'Последний фильм в плеере телевизора' + (at ? ', ' + two(at.getDate()) + '.' + two(at.getMonth() + 1) + ' в ' + two(at.getHours()) + ':' + two(at.getMinutes()) : '') + '\n' + film.lines.join('\n')
  }
  var panel = null, since = 0
  function open() { return panel && panel.style.display !== 'none' }
  function draw() {
    var last = report()
    panel.textContent = (why ? why + '\n\n' : '') + head() + '\n\n' + (last ? last + '\n\n' : '') +
      told(films).slice(last ? -6 : -14).join('\n') + '\n\n' + told(lines).slice(last ? -2 : -10).join('\n')
  }
  function head() {
    var model = ''
    try { model = window.webapis.productinfo.getRealModel() + ' · ' + window.webapis.productinfo.getFirmware() } catch (e) {}
    return 'KPuppy для Samsung, проба ' + (window.__TRIAL__ || '') + '   ' + model + '\n' + navigator.userAgent +
      '\n' + window.innerWidth + '×' + window.innerHeight + ' · tizen ' + (typeof window.tizen) + ' · webapis ' + (typeof window.webapis) + ' · MSE ' + sources()
  }
  // What a page could play by itself, piece by piece.
  function sources() {
    var media = window.MediaSource || window.WebKitMediaSource, found = []
    var kinds = { 'H.264': 'video/mp4; codecs="avc1.640028"', HEVC: 'video/mp4; codecs="hvc1.2.4.L150.B0"', hev1: 'video/mp4; codecs="hev1.2.4.L150.B0"', VP9: 'video/webm; codecs="vp9"' }
    for (var kind in kinds) try { if (media.isTypeSupported(kinds[kind])) found.push(kind) } catch (e) {}
    return media ? found.join(', ') || 'пусто' : 'нет'
  }
  function show(on, note) {
    why = (on && note) || ''
    if (!panel) {
      if (!document.body) return
      panel = document.createElement('pre')
      panel.style.cssText = 'position:fixed;left:0;top:0;right:0;bottom:0;margin:0;padding:50px 70px;z-index:99999;' +
        'background:rgba(7,8,11,.94);color:#fff;font:24px/34px sans-serif;white-space:pre-wrap;word-wrap:break-word;overflow:hidden'
      document.body.appendChild(panel)
    }
    panel.style.display = on ? 'block' : 'none'
    since = new Date().getTime()
    if (on) draw()
  }
  window.__journal = { say: say, show: show, text: function () { return told(lines).join('\n') + '\n--- видео\n' + told(films).join('\n') + '\n' + report() } }
  window.onerror = function (message, url, line, column) {
    // The hosting's own badge is written for newer browsers.
    if (String(url).indexOf('/.netlify/') > 0) return true
    say('ОШИБКА ' + message + ' (' + String(url).split('/').pop() + ':' + line + ':' + (column || '') + ')')
    if (!window.__alive) show(true)
  }
  window.addEventListener('unhandledrejection', function (event) {
    say('ОШИБКА в обещании: ' + (event.reason && (event.reason.stack || event.reason.message) || event.reason))
  })
  window.addEventListener('keydown', function (event) {
    var code = event.keyCode
    if (code !== 13 && (code < 37 || code > 40)) say('кнопка ' + code)
    if (open()) {
      // The press that opened it may still be going on.
      if ((code === 13 || code === 10009) && new Date().getTime() - since > 500) { show(false); if (!window.__alive && code === 10009) window.__leave() }
      event.preventDefault()
      event.stopImmediatePropagation()
    } else if (code === 120) show(true)
  }, true)

  // ---- Style names that the browser knows only with a prefix.
  var probe = document.createElement('div').style
  var names = ['transform', 'transformOrigin', 'animation', 'transition', 'alignItems', 'justifyContent', 'flex', 'flexDirection', 'flexGrow', 'flexShrink', 'flexBasis', 'order', 'alignSelf']
  for (var i = 0; i < names.length; i++) (function (name) {
    var prefixed = 'webkit' + name.charAt(0).toUpperCase() + name.slice(1)
    if (name in probe || !(prefixed in probe)) return
    Object.defineProperty(CSSStyleDeclaration.prototype, name, {
      configurable: true,
      get: function () { return this[prefixed] },
      set: function (value) { this[prefixed] = String(value).replace(/(^|\s)transform/g, '$1-webkit-transform') }
    })
  })(names[i])

  // ---- Video of before promises and subtitles: play() told nothing.
  if (window.HTMLMediaElement) {
    var media = HTMLMediaElement.prototype, play = media.play
    if (play) media.play = function () {
      var from = new Date().getTime(), answer = play.apply(this, arguments), took = new Date().getTime() - from
      if (took > 1000) say('запуск занял ' + Math.round(took / 1000) + ' с', 'video')
      return answer && answer.then ? answer : Promise.resolve()
    }
    var none = { textTracks: [], buffered: { length: 0, start: function () { return 0 }, end: function () { return 0 } } }
    var example = document.createElement('video')
    for (var part in none) if (!(part in example)) (function (part) {
      Object.defineProperty(media, part, { configurable: true, get: function () { return none[part] } })
    })(part)
  }

  // ---- Keys that Samsung gives to a page only when asked.
  try {
    var keys = ['MediaPlay', 'MediaPause', 'MediaPlayPause', 'MediaStop', 'MediaRewind', 'MediaFastForward', 'ColorF0Red', 'ColorF1Green', 'ColorF2Yellow', 'ColorF3Blue', 'ChannelUp', 'ChannelDown']
    for (var k = 0; k < keys.length; k++) try { window.tizen.tvinputdevice.registerKey(keys[k]) } catch (e) {}
  } catch (e) {}

  // ---- The player of LG's system is not here: only the built-in one.
  try {
    var kept_ = JSON.parse(localStorage.getItem('kpuppy_settings') || 'null')
    if (kept_ && kept_.playerType === 'native') { kept_.playerType = 'builtin'; localStorage.setItem('kpuppy_settings', JSON.stringify(kept_)) }
  } catch (e) {}

  // ---- «Back» on the first screen: to Media Station X.
  window.PalmSystem = undefined
  window.webOS = undefined
  window.__leave = function () { say('назад в Media Station X'); if (history.length > 1) history.back() }

  // ---- The way to the service: straight, or by the page's own site. An old TV
  // may not know who signs the service's certificate: then everything goes by
  // the site, and pictures and video come without encryption. If it knows, it
  // may still not let a page show its key to another site: then only the
  // questions go by the site. So it is on the TV of 2016 that this was tried on.
  var SERVICE = 'https://api.service-kp.com'
  function kept(name, value) {
    try { if (value === undefined) return sessionStorage.getItem(name); sessionStorage.setItem(name, value) } catch (e) {}
    return value
  }
  var trusts = kept('trusts'), way = kept('way')
  window.__trusts = function () { return trusts !== 'no' }
  function askService(done) {
    if (trusts) return done()
    var t = new Date().getTime(), over = false, xhr = new XMLHttpRequest()
    function finish(answer) {
      if (over) return
      over = true
      trusts = kept('trusts', answer)
      say('Kino.watch напрямую: ' + (answer === 'yes' ? 'отвечает' : 'не отвечает') + ' за ' + (new Date().getTime() - t) + ' мс')
      done()
    }
    xhr.onload = function () { finish('yes') }
    xhr.onerror = function () { finish('no') }
    setTimeout(function () { finish('no') }, 5000)
    try { xhr.open('GET', SERVICE + '/v1/types', true); xhr.send() } catch (e) { finish('no') }
  }
  window.__wrapFetch = function () {
    var plain = window.fetch
    var ready = new Promise(function (resolve) { askService(resolve) })
    function by(url) { return url.replace(SERVICE, location.protocol + '//' + location.host + '/service') }
    function name(url) { return String(url).replace(/^https?:\/\/[^\/]+/, '').replace(/\?.*$/, '').replace(/\/\d+/g, '/N') }
    function unencrypted(answer) {
      var text = answer.text.bind(answer)
      answer.json = function () { return text().then(function (body) { return JSON.parse(trusts === 'no' ? body.replace(/https:(\\?\/\\?\/)/g, 'http:$1') : body) }) }
      return answer
    }
    window.fetch = function (url, options) {
      if (typeof url !== 'string' || url.indexOf(SERVICE) !== 0) return plain.call(window, url, options)
      return ready.then(function () {
        var t = new Date().getTime()
        function told(answer) { say(name(url) + ' → ' + answer.status + ' за ' + (new Date().getTime() - t) + ' мс' + (way === 'site' ? ' (через сайт)' : '')); return unencrypted(answer) }
        if (trusts === 'no') way = 'site'
        if (way === 'site') return plain.call(window, by(url), options).then(told, function (e) { say(name(url) + ' → ' + e); throw e })
        return plain.call(window, url, options).then(told, function (error) {
          say(name(url) + ' напрямую → ' + error + '; пробую через сайт')
          return plain.call(window, by(url), options).then(function (answer) { way = kept('way', 'site'); return told(answer) })
        })
      })
    }
  }

  // ---- Pictures and video tell the journal how they fare, without addresses.
  var pictures = { ok: 0, bad: 0 }
  function host(url) { return String(url).replace(/^(https?:\/\/[^\/]+).*$/, '$1') }
  document.addEventListener('load', function (event) {
    var t = event.target
    if (t && t.tagName === 'IMG' && /^http/.test(t.src)) { pictures.ok++; if (pictures.ok === 1 || pictures.ok % 50 === 0) say('картинок пришло: ' + pictures.ok + ', эта с ' + host(t.src)) }
  }, true)
  document.addEventListener('error', function (event) {
    var t = event.target
    if (t && t.tagName === 'IMG' && /^http/.test(t.src)) { pictures.bad++; if (pictures.bad < 4) say('картинка не пришла: ' + host(t.src)) }
    if (t && t.tagName === 'VIDEO') say('ошибка ' + (t.error && t.error.code) + ', ' + host(t.src), 'video')
  }, true)
  var events = ['loadstart', 'loadedmetadata', 'canplay', 'playing', 'waiting', 'stalled', 'seeked', 'ended']
  for (var v = 0; v < events.length; v++) document.addEventListener(events[v], function (event) {
    var t = event.target
    if (t && t.tagName === 'VIDEO') say(event.type + (t.videoWidth ? ' ' + t.videoWidth + '×' + t.videoHeight : '') + (event.type === 'loadstart' ? ' ' + (/\.m3u8/.test(t.src) ? 'HLS' : 'файл') + ' с …' + host(t.src).slice(-24) : ''), 'video')
  }, true)
  say('страница открылась')

  // ---- What outside.js has to tell after a film: in the address, and in the storage where it is the same one.
  try {
    var hash = /^#outside=(.+)$/.exec(location.hash)
    film = JSON.parse(localStorage.getItem('kpuppy_outside') || 'null')
    if (film && !film.lines) film = null // as it was written before 29 December 2026
    // By this outside.js sees whether cookies reach it, and by «#msx» it is seen that outside.js is there.
    document.cookie = 'kpuppy_mark=1; path=/msx/; max-age=31536000' + (location.protocol === 'https:' ? '; SameSite=None; Secure' : '')
    var there = /^#msx=(.+)$/.exec(location.hash)
    if (there) {
      history.replaceState(null, '', location.pathname)
      there = JSON.parse(decodeURIComponent(escape(atob(decodeURIComponent(there[1])))))
      // The list of 25 December 2026 told a mere line. Media Station X may still keep it, and with it no film is found.
      window.__list = there.list ? 'new' : 'old'
      say((there.list ? 'на связи ' : 'старый список, ') + (there.state || there), 'video')
    } else if (!hash) say('связи с Media Station X нет: открыто старым списком или без него', 'video')
    if (hash) {
      history.replaceState(null, '', location.pathname)
      localStorage.removeItem('kpuppy_order')
      hash = JSON.parse(decodeURIComponent(escape(atob(decodeURIComponent(hash[1])))))
      window.__list = 'new'
      window.__failed = hash.failed
      if (hash.lines) localStorage.setItem('kpuppy_outside', JSON.stringify(film = { at: started, lines: hash.lines }))
      if (hash.time > 0 && /^\d+:\d*:\d+$/.test(hash.film)) {
        var progress = JSON.parse(localStorage.getItem('kpuppy_playback_progress') || '{}')
        progress[hash.film] = { time: Math.floor(hash.time), updatedAt: started }
        localStorage.setItem('kpuppy_playback_progress', JSON.stringify(progress))
      }
    }
  } catch (e) { say('вести из Media Station X не разобрал: ' + e, 'video') }
})();
