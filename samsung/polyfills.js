// What a browser of 2013 lacks. All of it is ES5 already.
import 'core-js/stable'
import 'regenerator-runtime/runtime'
import 'whatwg-fetch'
import 'abortcontroller-polyfill/dist/abortcontroller-polyfill-only'
import ResizeObserver from 'resize-observer-polyfill'
import 'fast-text-encoding'
if (!window.ResizeObserver) window.ResizeObserver = ResizeObserver
