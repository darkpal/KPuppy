// The page in a browser of the TV's age, PhantomJS 2.1.1: keys in, pictures out.
// phantomjs walk.js wait:9000 ok wait:2500 shot:card.png ok wait:3000 down shot:player.png
var page = require('webpage').create(), system = require('system');
page.viewportSize = { width: 1920, height: 1080 };
page.clipRect = { left: 0, top: 0, width: 1920, height: 1080 };
page.settings.userAgent = 'Mozilla/5.0 (SMART-TV; Linux; Tizen 2.4.0) AppleWebKit/538.1 (KHTML, like Gecko) Version/2.4.0 TV Safari/538.1';
page.onConsoleMessage = function (m) { console.log('console: ' + m); };
page.onError = function (m, trace) { console.log('ERROR ' + m + ' ' + (trace || []).slice(0, 4).map(function (t) { return t.file.split('/').pop() + ':' + t.line; }).join(' < ')); };
// Never the real service: here nobody signs in.
page.onResourceRequested = function (data, request) { if (!/^(http:\/\/127\.0\.0\.1:812[345]\/|data:|blob:|about:)/.test(data.url)) { console.log('not let out: ' + data.url.replace(/^(\w+:\/\/[^\/]+).*/, '$1')); request.abort(); } };
// PhantomJS has no video at all: a made-up video element, as the TV's is without promises.
page.onInitialized = function () { page.evaluate(function (EARLY) {
  var p = HTMLUnknownElement.prototype;
  ['src', 'currentSrc'].forEach(function (name) { Object.defineProperty(p, name, { configurable: true, get: function () { return this.getAttribute('src') || ''; }, set: function (v) { this.setAttribute('src', v); } }); });
  p.readyState = 0; p.textTracks = []; p.buffered = { length: 1, start: function () { return 0; }, end: function () { return 40; } }; p.paused = true; p.duration = NaN; p.currentTime = 0; p.videoWidth = 1920; p.videoHeight = 1080;
  function fire(v, type) { var e = document.createEvent('Event'); e.initEvent(type, false, false); v.dispatchEvent(e); }
  p.play = function () {
    if (/slow/.test(this.src) && !this.__held) { this.__held = true; for (var end = Date.now() + 20000; Date.now() < end;) {} }
    this.paused = false; fire(this, 'play'); fire(this, 'playing'); };
  p.pause = function () { this.paused = true; fire(this, 'pause'); };
  p.load = function () {};
  setInterval(function () { [].forEach.call(document.querySelectorAll('video'), function (v) {
    var src = v.getAttribute('src') || v.src; if (!src) { v.__of = ''; return; }
    if (/stuck/.test(src)) { if (v.__of !== src) { v.__of = src; v.currentTime = 0; v.duration = NaN; v.paused = true; v.readyState = 0; fire(v, 'loadstart'); } return; }
    if (v.__of !== src) { v.__of = src; v.currentTime = 0; v.duration = 6300; v.readyState = 4; fire(v, 'loadstart'); fire(v, 'durationchange'); fire(v, 'loadedmetadata'); fire(v, 'canplay'); }
    else if (!v.paused) { v.currentTime += 0.25; fire(v, 'timeupdate'); }
  }); }, EARLY);
}, +(system.env.EARLY || 250)); };
var steps = system.args.slice(1);
var names = { left: 37, up: 38, right: 39, down: 40, ok: 13, back: 10009, yellow: 405, red: 403, green: 404, blue: 406 };
function key(code) {
  page.evaluate(function (code) {
    ['keydown', 'keyup'].forEach(function (type) {
      var e = document.createEvent('Event'); e.initEvent(type, true, true); e.keyCode = code; e.which = code;
      (document.activeElement || document.body).dispatchEvent(e);
    });
  }, code);
}
page.open(system.env.START || 'http://127.0.0.1:8123/', function (status) {
  console.log('opened: ' + status);
  (function next() {
    var step = steps.shift();
    if (!step) { console.log(page.evaluate(function () { return window.__journal ? window.__journal.text() : 'no journal'; })); phantom.exit(); return; }
    var m;
    if ((m = step.match(/^wait:(\d+)$/))) { setTimeout(next, +m[1]); return; }
    if ((m = step.match(/^shot:(.+)$/))) { page.render(m[1]); console.log('shot ' + m[1]); next(); return; }
    if ((m = step.match(/^eval:(.+)$/))) { console.log('= ' + page.evaluate(function (code) { try { return String(eval(code)); } catch (e) { return 'threw ' + e; } }, m[1])); next(); return; }
    m = step.match(/^([a-z]+)(?:\*(\d+))?$/);
    var n = +(m[2] || 1);
    (function press() { if (!n--) { next(); return; } key(names[m[1]]); setTimeout(press, 180); })();
  })();
});
