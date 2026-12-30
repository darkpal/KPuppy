/* Lives hidden inside Media Station X, which alone reaches the TV's own player,
   the one that shows 4K. KPuppy leaves an order and goes back; this page finds
   the order, has the film played, writes down how far it has gone and opens
   KPuppy again. A film comes as several streams, and which of them an old TV
   plays is seen only by trying: one after another, until the picture moves.
   Media Station X asks this very page for its first list, so that it is sure to
   be here before the list is; opened by an old list, it only looks for orders.
   A list that is left by a link Media Station X keeps, and on the way back it
   shows the kept one and asks nobody: hence `restore: false`. Some browsers show
   a page inside another a storage of its own: so the order lies in a cookie too,
   and the news go home in the address. By hand in ES5; the messages are those of
   Media Station X's interaction plugins, and only such as version 0.1.134 of
   2021 knows, the one a TV of 2016 has. */
(function () {
  var TYPE = 'interactionPlugin', ORDER = 'kpuppy_order', TAKEN = 'kpuppy_taken', JOURNAL = 'kpuppy_outside', WAY = 'kpuppy_played', SILENT = 'kpuppy_silent', FRESH = 120000, LATELY = 2 * 86400000, STOPPED = 1
  // Which list KPuppy was opened from; the first one, of 25 December 2026, told no number.
  var LIST = 2
  var EVENTS = { load: 'загружает', play: 'пустил', pause: 'пауза', restart: 'сначала', stop: 'остановлен' }
  var tizen = /Tizen/.test(navigator.userAgent)
  // With «?first» the first list is asked for here, and nothing is done before that.
  var waited = /[?&]first/.test(location.search), version = ''
  var answers = {}, asked = 0, ready = false, lines = [], last = 0
  // `there` is said once the place where the film was left is reached: only then its position counts.
  var film = null, taken = 0, there = false, position = 0, noted = 0, passed = {}, closing = 0, leaving = 0, left = 0
  // The stream that is tried: its number, since when, when it was opened, when the picture moved, where it was last seen.
  // `refused` is the server from which the one before could not be opened.
  var tried = 0, since = 0, resumed = false, jump = 0, jumping = 0, loaded = 0, opened = 0, began = 0, seen = -1, lost = 0, placed = 0, still = 0, cuts = 0, played = false, over = false, frank = false, refused = '', ticks = 0

  function now() { return new Date().getTime() }
  function read(name) { try { return JSON.parse(localStorage.getItem(name)) } catch (e) { return null } }
  function write(name, value) { try { localStorage.setItem(name, JSON.stringify(value)) } catch (e) {} }
  function packed(value) { return btoa(unescape(encodeURIComponent(JSON.stringify(value)))) }
  function unpacked(text) { try { return JSON.parse(decodeURIComponent(escape(atob(text)))) } catch (e) { return null } }
  // KPuppy shows these lines in its journal.
  function log(text) {
    lines.push('+' + ((now() - taken) / 1000).toFixed(1) + '  ' + text)
    if (lines.length > 20) lines.splice(3, 1) // how it began is kept, and how it went on last
    write(JOURNAL, { at: taken, lines: lines })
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
    else if (inner && typeof inner.way === 'number') choose(inner.way)
    else if (data.message === 'home' && now() - since > 1500) home()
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
    var ways, known = read(WAY)
    film = order
    // KPuppy may be open since before it knew several streams.
    ways = film.ways = film.ways || [{ name: 'файл', quality: film.quality, url: film.url }]
    taken = now()
    position = noted = tried = cuts = 0
    played = over = frank = false
    there = !(film.position > 5)
    passed = {}
    refused = ''
    // What has played on this TV before comes first. A server that gave nothing lately comes after another one, and a
    // film that opened in a lower quality only begins with that.
    prefer(function (way) { return wanted(way) && way.name === known })
    if (silent(ways[0].node)) prefer(function (way) { return wanted(way) && way.node && !silent(way.node) })
    if (silent(place())) prefer(function (way) { return !wanted(way) })
    log('взял ' + film.quality + ' с ' + Math.floor(film.position || 0) + ' с, потоков ' + ways.length)
    if (!wanted(ways[0])) log('недавно ' + film.quality + ' не открылось, начинаю с ' + ways[0].quality)
    if (film.bycookie) log('заказ пришёл через cookie')
    return begin()
  }
  /** The first of the streams for which `fits` is so, before all others. */
  function prefer(fits) {
    for (var i = 0, ways = film.ways; i < ways.length; i++) if (fits(ways[i])) return ways.unshift(ways.splice(i, 1)[0])
  }
  function wanted(way) { return way.quality === film.quality }
  /** Whether a server of Kino.watch's, or a film in the quality that was asked for, did not open here lately. */
  function silent(what) { return !!what && now() - ((read(SILENT) || {})[what] || 0) < LATELY }
  /** Now that this stream plays, it is known what the one before it failed by. */
  function learned(way) {
    var known = read(SILENT) || {}
    for (var what in known) if (!silent(what) || wanted(way) && (what === way.node || what === place())) delete known[what]
    if (refused && refused !== way.node && wanted(way)) known[refused] = now()
    if (refused && !wanted(way)) known[place()] = now()
    write(SILENT, known)
  }
  function begin() {
    since = now() // for a moment, what stops is the stream of before
    loaded = opened = began = lost = still = placed = jump = jumping = 0
    seen = -1
    return one()
  }
  function named(way) { return way.name + ' ' + way.quality + (way.node ? ', ' + way.node.split('.')[0] : '') }
  function name() { return named(film.ways[tried]) }
  // The list of one film, which begins by itself.
  function one() {
    // Not «back» to the list: that would load this page anew just when it has to bring us home.
    var leave = '[player:eject|interaction:commit:message:home]'
    var way = film.ways[tried], from = Math.floor(there ? position : film.position), title = film.title
    if (tried) title += ' · ' + (tried + 1) + '/' + film.ways.length + (way.quality === film.quality ? '' : ' · ' + way.quality)
    // How a stream comes to the place where the film was left: see `Way` in start.ts.
    film.straight = !!way.straight
    if (from <= 5 || film.straight) from = 0
    if (way.jump) { film.position = jump = from; there = !jump; from = 0 }
    resumed = from > 0
    var properties = {
      'resume:position': from ? String(from) : 'none',
      'trigger:background': leave,
      'trigger:end': leave,
      'button:content:icon': 'record-voice-over',
      'button:content:action': 'panel:request:interaction:voices',
      'button:prev:display': 'false',
      'button:next:display': 'false',
      'button:speed:display': 'false'
    }
    // Without this a TV of before 2019 takes the decoder that knows no 4K.
    if (way.quality === '2160p') properties['tizen:stream:SET_MODE_4K'] = 'TRUE'
    // These two hold every quality, and the player would begin with the poorest.
    if (/HLS[24]/.test(way.name)) properties['tizen:stream:ADAPTIVE_INFO'] = 'STARTBITRATE=HIGHEST'
    // HLS2 has one voice only.
    if (!tizen || (film.voices.length < 2 && !film.pieces) || way.name === 'HLS2') properties['button:content:display'] = 'false'
    return {
      type: 'pages',
      headline: title,
      restore: false,
      cache: false,
      pages: [{
        items: [{
          type: 'control', layout: '0,0,12,1', focus: true, execute: true,
          icon: 'play-arrow', label: title, playerLabel: title, background: film.poster || null,
          action: 'video:' + address(way),
          properties: properties
        }, {
          type: 'control', layout: '0,1,12,1',
          icon: 'arrow-back', label: film.words.home || 'Вернуться в KPuppy', action: 'interaction:commit:message:home'
        }]
      }]
    }
  }
  /** Plain HLS holds one voice, and so does DASH: its number stands in the address. */
  function address(way) {
    if (way.dash) return film.home + 'film/' + film.pieces[way.quality] + '/' + (film.voice + 1) + '/' + way.dash + (way.node ? '/' + way.node : '') + '/film.mpd'
    return way.name === 'HLS' ? way.url.replace(/master-v1a\d+/, 'master-v1a' + (film.voice + 1)) : way.url
  }
  function voiced() { return film.ways[tried].name === 'HLS' || !!film.ways[tried].dash }

  // What the player goes through. That it has stopped is the second way home,
  // should the message at the end not come.
  function heard(event, video) {
    var what = event.slice(6)
    if (event.slice(0, 6) !== 'video:' || !EVENTS[what]) return
    if (!film) { if (what === 'load' && now() - left < 5000) tell('player:eject'); return } // begun anew after its end
    clearTimeout(closing)
    if (what === 'load') loaded = now()
    stands(video)
    if (!passed[what] || what === 'stop') log(EVENTS[what] + (what === 'stop' ? ' на ' + position + ' с' : ''))
    passed[what] = true
    if (what !== 'stop' || now() - since < 1500) return
    note()
    if (began || now() - since > 5000) closing = setTimeout(home, 1200)
  }

  // Without Media Station X's question about the link, if the TV lets us; else with it.
  function home() {
    if (!film) return
    clearTimeout(closing)
    note()
    var address = film.home + '#outside=', news = { film: place(), time: back() ? 0 : position, failed: !played && now() - taken > 10000 }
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
    // As long as it is a trial: which of the streams this TV takes best, whoever sits before it can try out.
    for (i = 0; film && film.pieces && i < film.ways.length; i++) items.push({
      label: 'Поток: ' + named(film.ways[i]), icon: i === tried ? 'check' : 'blank',
      action: '[back|interaction:commit]', data: { way: i }
    })
    return { type: 'list', headline: film ? film.words.voices : '', template: { type: 'control', layout: '0,0,8,1' }, items: items }
  }
  function choose(index) {
    if (!film) return
    tried = index
    refused = ''
    over = false
    log('выбран поток ' + name())
    tell('content:data', begin())
  }
  function speak(index) {
    if (!film) return
    if (voiced()) {
      film.voice = index
      log('озвучка ' + (index + 1))
      return tell('content:data', begin())
    }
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
    var moves = seen >= 0 && video.position > seen
    seen = video.position
    // Until it has moved there itself, only the stream of before can have told such a place.
    if (film.straight || (seen > film.position - 20 && !(jump && !jumping))) there = true
    if (there) position = Math.floor(seen)
    return moves && (there || jump > 0)
  }
  setInterval(function () {
    // Twice a second until it plays, for a player that opens and drops a stream does so fast; then every three seconds.
    if (!film || over || (++ticks % (jumping ? 2 : 6) && began)) return
    var mine = since
    if (began || ticks % 2) ask('video', function (data) {
      var video = data.video && (data.video.data || data.video.info || data.video), stopped = !video || video.state === STOPPED
      if (!film || over || mine !== since) return
      if (stands(video) && !began) {
        began = now()
        played = true
        if (!film.straight && film.ways[tried].quality === film.quality) write(WAY, film.ways[tried].name)
        learned(film.ways[tried])
        log(name() + ': играет через ' + spent(since) + ', место ' + Math.floor(seen) + ' из ' + Math.floor(video.duration || 0) + ' с')
        var voice = tizen && film.voice > 0 && !voiced()
        if (voice) speak(film.voice)
        // One thing at a time: first the voice, then the place.
        if (jump) setTimeout(function () {
          if (!film || mine !== since) return
          jumping = now()
          log('перехожу к ' + jump + ' с')
          tell('player:seek:' + jump)
        }, voice ? 4000 : 0)
      }
      if (jumping) {
        if (seen > placed && placed > jump - 20) {
          log('перешёл за ' + spent(jumping))
          jump = jumping = 0
        } else if (now() - jumping > 25000) return next('не перешёл, место ' + Math.floor(seen) + ' с')
        placed = seen
      } else if (began) {
        // Nobody has stopped it, and yet it stands: the network may be gone.
        still = position > placed ? 0 : still + 1
        placed = position
        if (stopped && still > 2) cut()
        else if (now() - noted > 10000) note()
      } else if (now() - since > (frank ? 110000 : 75000)) next('не начал играть')
      else if (!frank) {
        // The player itself says nothing: then what Media Station X sees has to do.
        if (video && video.duration > 0) opened = opened || now()
        lost = opened && stopped ? lost + 1 : 0
        if (lost > 2) next('открыл и бросил')
      }
    })
    // Of the player's refusals nobody tells here: so it is asked itself what it is at. Not before it is
    // there, or Media Station X shows an error. Later only when the picture stands though nobody has stopped it.
    if (tizen && (began ? jumping || still > 1 : now() - (loaded || since + 6000) > 1000)) ask('response:request:player:tizen:info', function (data) {
      var player = data.response && data.response.tizen, info = (player && player.info) || {}, state = info.state
      if (!film || over || mine !== since || !state) return
      frank = true
      if (began) {
        lost = /NONE|IDLE/.test(state) ? lost + 1 : 0
        if (jumping) { if (lost > 2) next('не перешёл, ' + state) } else if (lost && still > 1) cut()
        return
      }
      if (/READY|PLAYING|PAUSED/.test(state)) {
        lost = 0
        if (!opened) { opened = now(); log(name() + ': открыт через ' + spent(since) + said(info)) }
        else if (state !== 'PAUSED' && now() - opened > (resumed ? 25000 : 40000)) next('время стоит, ' + state)
      } else if (opened) { if (++lost > 2) next('открыл и бросил через ' + spent(opened) + ', ' + state) }
      else if (now() - (loaded || since + 6000) > patience(state)) next('не открыл, ' + state, true)
    })
  }, 500)
  /** How long a stream may take to open. The table in front of a whole file with many voices is a hundred megabytes.
   *  DASH opens in three to seven seconds: where two servers can be asked for the same, each has half the time. */
  function patience(state) {
    var way = film.ways[tried], two = wanted(way) && film.ways.some(function (one) { return wanted(one) && one.dash === way.dash && one.node !== way.node })
    return state === 'NONE' ? 4000 : way.name === 'файл' ? 60000 : !way.dash ? 20000 : two ? 15000 : 30000
  }
  function spent(from) { return ((now() - from) / 1000).toFixed(1) + ' с' }
  /** What the player has found in the stream, as it names it itself. */
  function said(info) {
    var video = info.stream && info.stream.video && info.stream.video.info, audio = info.stream && info.stream.audio && info.stream.audio.info
    var tracks = info.tracks && info.tracks.audio
    return (video ? ', ' + (video.fourCC || '') + ' ' + (video.Width || '?') + '×' + (video.Height || '?') : ', видео не назвал') +
      (audio && audio.fourCC ? ', звук ' + audio.fourCC : '') + (tracks ? ', дорожек ' + tracks.length : '')
  }
  /** This stream has led nowhere: the next one, or home with what there is to tell. */
  function next(why, shut) {
    log(name() + ': ' + why)
    refused = (shut && film.ways[tried].node) || ''
    // What is not opened at all is not opened by going another way to the place either.
    if (shut && film.ways[tried + 1] && film.ways[tried + 1].jump) tried++
    if (tried + 1 < film.ways.length) {
      tried++
      return tell('content:data', begin())
    }
    over = true
    // Which TV it is, only Media Station X knows; an old one may not answer.
    ask('info:extended', function (data) {
      var system = (data.info && data.info.system) || {}
      if (film && system.model) log('телевизор ' + system.model)
    })
    setTimeout(function () { if (film) { tell('player:eject'); home() } }, 1200)
  }
  function cut() {
    log('обрыв на ' + position + ' с')
    if (++cuts > 5) { over = true; return home() }
    tell('content:data', begin())
  }
  function place() { return film.id + ':' + (film.season === undefined ? '' : film.season) + ':' + film.video }
  /** Before the place where the film was left last time, and not because somebody went back: that place is kept. */
  function back() { return film.position > 60 && position < (film.straight ? film.position : 10) }
  function note() {
    if (!film || !(position > 0) || back()) return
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
