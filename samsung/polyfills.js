// What a browser of 2013 lacks. All of it is ES5 already.
import 'core-js/stable'
import 'regenerator-runtime/runtime'
import 'whatwg-fetch'
import 'abortcontroller-polyfill/dist/abortcontroller-polyfill-only'
import ResizeObserver from 'resize-observer-polyfill'
import 'fast-text-encoding'
if (!window.ResizeObserver) window.ResizeObserver = ResizeObserver

// Of all that the app asks of a page's elements, the browser of 2016 lacks only this.
var element = window.Element.prototype
if (!element.matches) element.matches = element.webkitMatchesSelector
if (!element.closest) element.closest = function (selector) {
  var at = this
  while (at && at.nodeType === 1 && !at.matches(selector)) at = at.parentNode
  return at && at.nodeType === 1 ? at : null
}
