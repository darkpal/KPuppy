/* Lives hidden inside Media Station X, which alone reaches the TV's own player,
   the one that shows 4K. KPuppy leaves an order and goes back; this page finds
   the order, has the film played, writes down how far it has gone and opens
   KPuppy again. Media Station X asks this very page for its first list, so that
   it is sure to be here before the list is; opened by an old list, it only looks
   for orders. A list that is left by a link Media Station X keeps, and on the
   way back it shows the kept one and asks nobody: hence `restore: false`. Some browsers show a page inside another a storage of its own:
   so the order lies in a cookie too, and the news go home in the address. By
   hand in ES5; the messages are those of Media Station X's interaction plugins,
   and only such as version 0.1.134 of 2021 knows, the one a TV of 2016 has. */
(function () {
  var TYPE = 'interactionPlugin', ORDER = 'kpuppy_order', TAKEN = 'kpuppy_taken', JOURNAL = 'kpuppy_outside', FRESH = 120000, STOPPED = 1
  // Which list KPuppy was opened from; the first one, of 25 December 2026, told no number.
  var LIST = 2
  var EVENTS = { load: 'загружает', play: 'пустил', pause: 'пауза', restart: 'сначала', stop: 'остановлен' }
  var tizen = /Tizen/.test(navigator.userAgent)
  // With «?first» the first list is asked for here, and nothing is done before that.
  var waited = /[?&]first/.test(location.search), version = ''
  var answers = {}, asked = 0, ready = false, lines = [], last = 0
  var film = null, taken = 0, began = 0, position = 0, noted = 0, passed = {}, silent = 0, plays = false, again = 0, closing = 0, leaving = 0, left = 0

  function now() { return new Date().getTime() }
  function read(name) { try { return JSON.parse(localStorage.getItem(name)) } catch (e) { return null } }
  function write(name, value) { try { localStorage.setItem(name, JSON.stringify(value)) } catch (e) {} }
  function packed(value) { return btoa(unescape(encodeURIComponent(JSON.stringify(value)))) }
  function unpacked(text) { try { return JSON.parse(decodeURIComponent(escape(atob(text)))) } catch (e) { return null } }
  // KPuppy shows these lines in its journal.
  function log(text) {
    lines.push('плеер телевизора: ' + (taken ? '+' + ((now() - taken) / 1000).toFixed(1) + ' с ' : '') + text)
    lines = lines.slice(-12)
    write(JOURNAL, lines)
  }
  function tell(action, data) {
    parent.postMessage({ type: TYPE, sender: 'plugin', target: 'app', action: action, data: data === undefined ? null : data }, '*')
  }
  function ask(what, done) {
    var id = 'kpuppy_' + (++asked)
    answers[id] = done
    tell('interaction:commit:' + what, { requestId: id, dataId: what })
  }

  window.addEventListener('message', function (event) {
    var message = event.data
    if (event.source !== parent || !message || message.type !== TYPE) return
    if (message.init === 1) {
      if (ready) return
      ready = true
      ask('info', function (data) {
        var application = data.info && data.info.application
        version = (application && application.version) || ''
      })
      // What was asked before this page was there.
      for (var i = 0; message.data && i < message.data.length; i++) hear(message.data[i])
      return
    }
    hear(message.data)
  }, false)
  function hear(data) {
    var inner = data && data.data
    if (!data) return
    if (data.event) heard(String(data.event), inner)
    else if (data.requestId && data.dataId === 'init') setTimeout(function () { first(data.requestId) }, version ? 0 : 700)
    else if (data.requestId && data.dataId) tell('response:' + data.requestId, data.dataId === 'voices' ? voices() : null)
    else if (inner && inner.requestId) {
      var done = answers[inner.requestId]
      delete answers[inner.requestId]
      if (done) done(data)
    } else if (inner && typeof inner.voice === 'number') speak(inner.voice)
    else if (data.message === 'home' && now() - again > 1500) home()
  }

  // The first list: the film that is waited for, or the way into KPuppy. The way
  // tells KPuppy's journal what can be seen from here, and the list says it too.
  function first(request) {
    waited = false
    var order = waiting()
    if (order) return tell('response:' + request, taking(order))
    var sees = []
    try { if (localStorage.getItem('kpuppy_tokens')) sees.push('хранилище') } catch (e) {}
    if (/(?:^|;\s*)kpuppy_mark=/.test(document.cookie)) sees.push('cookie')
    var state = 'Media Station X ' + (version || 'без версии') + ', видно: ' + (sees.join(' и ') || 'ничего')
    tell('response:' + request, {
      type: 'pages',
      headline: 'KPuppy',
      restore: false, // known since 0.1.120
      cache: false,
      pages: [{
        items: [
          { type: 'control', layout: '0,0,8,1', focus: true, icon: 'play-arrow', label: 'KPuppy',
            action: 'link:' + location.protocol + '//' + location.host + '/#msx=' + encodeURIComponent(packed({ state: state, list: LIST })) },
          // Should a list be kept all the same: this brings in outside.js anew, and it finds the order.
          { type: 'control', layout: '0,1,8,1', icon: 'replay', label: '4K не началось? Нажмите здесь', action: 'content:request:interaction:init@' + location.href },
          { type: 'space', layout: '0,2,12,1', text: 'Проба ' + (window.__TRIAL__ || '') + ' · ' + state }
        ]
      }]
    })
  }

  function look() {
    var order = ready && !waited && waiting()
    if (order) tell('content:data', taking(order))
  }
  function waiting() {
    var shared = read(ORDER), cookie = /(?:^|;\s*)kpuppy_order=([^;]+)/.exec(document.cookie)
    var next = shared || (cookie && unpacked(cookie[1]))
    if (!next || next.at === last || next.at === read(TAKEN)) return null
    write(TAKEN, last = next.at)
    try { localStorage.removeItem(ORDER) } catch (e) {}
    if (now() - next.at > FRESH) return null
    lines = []
    next.bycookie = !shared
    return next
  }

  function taking(order) {
    film = order
    taken = now()
    began = position = noted = silent = 0
    plays = false
    passed = {}
    log('взял ' + film.quality + ' с ' + Math.floor(film.position || 0) + ' с')
    if (film.bycookie) log('заказ пришёл через cookie')
    return one()
  }
  // The list of one film, which begins by itself.
  function one() {
    // Not «back» to the list: that would load this page anew just when it has to bring us home.
    var leave = '[player:eject|interaction:commit:message:home]'
    var properties = {
      'resume:position': film.position > 5 ? String(Math.floor(film.position)) : 'none',
      'trigger:background': leave,
      'trigger:end': leave,
      'button:content:icon': 'record-voice-over',
      'button:content:action': 'panel:request:interaction:voices',
      'button:prev:display': 'false',
      'button:next:display': 'false',
      'button:speed:display': 'false'
    }
    if (film.quality === '2160p') properties['tizen:stream:SET_MODE_4K'] = 'TRUE'
    if (!tizen || film.voices.length < 2) properties['button:content:display'] = 'false'
    return {
      type: 'pages',
      headline: film.title,
      restore: false,
      cache: false,
      pages: [{
        items: [{
          type: 'control', layout: '0,0,12,1', focus: true, execute: true,
          icon: 'play-arrow', label: film.title, playerLabel: film.title, background: film.poster || null,
          action: 'video:' + film.url,
          properties: properties
        }, {
          type: 'control', layout: '0,1,12,1',
          icon: 'arrow-back', label: film.words.home || 'Вернуться в KPuppy', action: 'interaction:commit:message:home'
        }]
      }]
    }
  }

  // What the player goes through. That it has stopped is the second way home,
  // should the message at the end not come.
  function heard(event, video) {
    var what = event.slice(6)
    if (event.slice(0, 6) !== 'video:' || !EVENTS[what]) return
    if (!film) { if (what === 'load' && now() - left < 5000) tell('player:eject'); return } // begun anew after its end
    clearTimeout(closing)
    stands(video)
    if (!passed[what] || what === 'stop') log(EVENTS[what] + (what === 'stop' ? ' на ' + position + ' с' : ''))
    passed[what] = true
    if (what !== 'stop' || now() - again < 1500) return
    note()
    if (began || now() - taken > 5000) closing = setTimeout(home, 1200)
  }

  // Without Media Station X's question about the link, if the TV lets us; else with it.
  function home() {
    if (!film) return
    clearTimeout(closing)
    note()
    var address = film.home + '#outside=', news = { film: place(), time: position, failed: !began && !plays && now() - taken > 10000 }
    film = null
    left = now()
    leaving = setTimeout(function () { log('назад по ссылке'); tell('link:' + address + packed(news)) }, 1500)
    try { window.top.location.href = address + packed({ film: news.film, time: news.time, failed: news.failed, lines: lines }) } catch (e) {}
  }
  window.addEventListener('pagehide', function () { clearTimeout(leaving) }, false)

  // ---- Voices: which track of the player is which, only the player knows.
  function voices() {
    var items = []
    for (var i = 0; film && i < film.voices.length; i++) items.push({
      label: film.voices[i], focus: i === film.voice, icon: i === film.voice ? 'check' : 'blank',
      action: '[back|interaction:commit]', data: { voice: i }
    })
    return { type: 'list', headline: film ? film.words.voices : '', template: { type: 'control', layout: '0,0,8,1' }, items: items }
  }
  function speak(index) {
    ask('response:request:player:tizen:info', function (data) {
      var player = data.response && data.response.tizen, tracks = player && ((player.info && player.info.tracks) || player.tracks)
      var track = tracks && tracks.audio && tracks.audio[index]
      log('дорожек звука ' + (tracks && tracks.audio ? tracks.audio.length : 'не видно') + (track ? ', беру ' + track.index : ''))
      if (!track || !film) return
      film.voice = index
      tell('player:commit:message:tizen:track:audio:' + track.index)
    })
  }

  // ---- How far it has gone: at once here, every ten seconds at Kino.watch.
  /** Takes the place from what is told about the video; true when it moves. */
  function stands(video) {
    if (!video || !(video.position > 0) || video.state === STOPPED) return false
    var moves = video.position > position
    position = Math.floor(video.position)
    return moves
  }
  setInterval(function () {
    if (film) ask('video', function (data) {
      var video = data.video && (data.video.data || data.video.info || data.video)
      if (!film) return
      if (stands(video) && !began) {
        began = now()
        log('играет, место ' + position + ' из ' + Math.floor(video.duration || 0) + ' с')
        if (tizen && film.voice > 0) speak(film.voice)
      }
      if (!began && silent < 2 && now() - taken > (silent ? 90000 : 20000)) {
        silent++
        log('не играет: ' + (video ? 'состояние ' + video.state + ', место ' + video.position : 'о видео ничего не известно'))
        if (tizen) stuck(silent === 2)
      }
      if (began && now() - noted > 10000) note()
    })
  }, 3000)
  // The player itself is asked, for of its refusals nobody tells here. IDLE after twenty seconds: an old
  // TV may not know who signs the film's address, so once more without encryption. IDLE after a minute
  // and a half: it will not play, and the screen stays black. Then it is time to go home.
  function stuck(over) {
    ask('response:request:player:tizen:info', function (data) {
      var player = data.response && data.response.tizen, info = player && player.info
      if (!film) return
      log('сам плеер: ' + (info ? info.state + ', ' + (info.version || 'без версии') : 'не отвечает'))
      if (info && /PLAYING|PAUSED/.test(info.state)) plays = true
      if (!info || !/NONE|IDLE/.test(info.state)) return
      if (over) { tell('player:eject'); home() } else if (/^https:/.test(film.url)) {
        film.url = film.url.replace(/^https:/, 'http:')
        again = now() // the first try going away is not the end of the film
        log('пробую без шифрования')
        tell('content:data', one())
      }
    })
  }
  function place() { return film.id + ':' + (film.season === undefined ? '' : film.season) + ':' + film.video }
  function note() {
    if (!film || !(position > 0) || (film.position > 60 && position < 10)) return
    noted = now()
    var kept = read('kpuppy_playback_progress') || {}, tokens = read('kpuppy_tokens'), season = film.season
    var key = (tokens && tokens.access) || film.key
    kept[place()] = { time: position, updatedAt: noted }
    write('kpuppy_playback_progress', kept)
    if (!key) return
    var xhr = new XMLHttpRequest()
    xhr.open('GET', '/service/v1/watching/marktime?id=' + film.id + '&time=' + position + '&video=' + film.video + (season === undefined ? '' : '&season=' + season), true)
    xhr.setRequestHeader('Authorization', 'Bearer ' + key)
    xhr.send()
  }

  tell('interaction:init')
  setInterval(look, 400)
})();
