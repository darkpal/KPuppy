// The web app for Samsung TVs of 2016 and newer: translated to ES5, with what
// their browsers lack. Usage: node samsung/build.mjs https://address.of.the.site
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { parse } from 'acorn'
import { transformAsync } from '@babel/core'
import presetEnv from '@babel/preset-env'
import postcss from 'postcss'
import autoprefixer from 'autoprefixer'
import customProperties from 'postcss-custom-properties'
import calc from 'postcss-calc'
import * as esbuild from '../node_modules/esbuild/lib/main.js'

const here = (path) => fileURLToPath(new URL(path, import.meta.url))
const TARGETS = { safari: '7', chrome: '47' }
const site = here('./out/site')
const address = process.argv[2]?.replace(/\/+$/, '')
if (!/^https?:\/\//.test(address ?? '')) {
  console.error('Which site will it lie on? node samsung/build.mjs https://address.of.the.site')
  process.exit(1)
}

execFileSync('npx', ['vite', 'build', '--config', here('./vite.config.ts'), '--logLevel', 'warn'], { cwd: here('..'), stdio: 'inherit' })
rmSync(site, { recursive: true, force: true })
mkdirSync(site, { recursive: true })

/** `inset` and gaps between flex items came years later. */
const later = () => ({
  postcssPlugin: 'later',
  Rule(rule) {
    const own = (prop) => rule.nodes?.find((node) => node.prop === prop)
    const gap = own('gap')
    if (!gap || own('display')?.value === 'grid') return
    const [down, across = down] = gap.value.split(/\s+/)
    const column = /^column/.test(own('flex-direction')?.value ?? '')
    const next = rule.clone({ selectors: rule.selectors.map((s) => `${s} > * + *`), nodes: [] })
    next.append({ prop: column ? 'margin-top' : 'margin-left', value: column ? down : across })
    gap.remove()
    rule.after(next)
  },
  Declaration: {
    inset(node) {
      const [top, right = top, bottom = top, left = right] = node.value.split(/\s+/)
      node.replaceWith(...Object.entries({ top, right, bottom, left }).map(([prop, value]) => node.clone({ prop, value })))
    },
  },
})
later.postcss = true

const styles = readdirSync(here('./out/es2015')).filter((f) => f.endsWith('.css'))
const css = [...styles.map((f) => here(`./out/es2015/${f}`)), here('./samsung.css')].map((f) => readFileSync(f, 'utf8')).join('\n')
const prefixed = await postcss([
  later(),
  customProperties({ preserve: false }),
  calc(),
  autoprefixer({ overrideBrowserslist: ['safari 7', 'chrome 47'], grid: false }),
]).process(css, { from: undefined })

const app = await transformAsync(readFileSync(here('./out/es2015/app.js'), 'utf8'), {
  configFile: false, babelrc: false, compact: false, sourceType: 'script',
  presets: [[presetEnv, { targets: TARGETS, modules: false }]],
})
const small = async (code) => (await esbuild.transform(code, { minify: true, target: 'es5', charset: 'utf8' })).code
const polyfills = await esbuild.build({ entryPoints: [here('./polyfills.js')], bundle: true, format: 'iife', target: 'es5', minify: true, write: false, legalComments: 'none' })
const files = {
  'polyfills.js': polyfills.outputFiles[0].text,
  'app.js': await small(app.code),
  'app.css': (await esbuild.transform(prefixed.css, { loader: 'css', minify: true, target: ['safari7'] }).catch(() => ({ code: prefixed.css }))).code,
}
const shim = await small(readFileSync(here('./shim.js'), 'utf8'))
const outside = await small(readFileSync(here('./outside.js'), 'utf8'))
for (const [name, code] of [...Object.entries(files).filter(([n]) => n.endsWith('.js')), ['shim', shim], ['outside', outside]]) {
  parse(code, { ecmaVersion: 5 })
  console.log(name, 'is ES5,', Math.round(code.length / 1024), 'KB')
}
const list = readFileSync(here('./functions/film.mjs'), 'utf8')
const id = createHash('sha256').update(Object.values(files).join('') + shim + outside + list).digest('hex').slice(0, 8)
for (const [name, code] of Object.entries(files)) writeFileSync(`${site}/${name.replace('.', `-${id}.`)}`, code)
writeFileSync(`${site}/index.html`, `<!DOCTYPE html>
<html lang="ru">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=1920, user-scalable=no">
<title>KPuppy</title>
<link rel="stylesheet" href="app-${id}.css">
<script>window.__TRIAL__='${id}'</script>
<script src="$WEBAPIS/webapis/webapis.js"></script>
<script>${shim.replace(/<\/script/g, '<\\/script')}</script>
</head>
<body>
<div id="app"></div>
<script src="polyfills-${id}.js"></script>
<script>window.__wrapFetch&&window.__wrapFetch()</script>
<script src="app-${id}.js"></script>
<script>window.__alive=true</script>
</body>
</html>
`)
cpSync(here('./public'), site, { recursive: true })
cpSync(here('./functions'), here('./out/functions'), { recursive: true })
cpSync(here('./netlify.toml'), here('./out/netlify.toml'))

// What Media Station X asks for once the address is typed in.
const msx = {
  'start.json': { name: 'KPuppy', version: '0.2', parameter: `content:request:interaction:init@${address}/msx/player.html?first` },
  // The address of before: whoever still has it is led to the same list. A Media Station X that does
  // not follow `reference` shows the list below, and outside.js comes in by the page's action.
  'kpuppy.json': {
    reference: `request:interaction:init@${address}/msx/player.html?first`,
    type: 'list',
    headline: 'KPuppy',
    restore: false,
    // The page's own action, known since 0.1.112, brings in outside.js. `ready` came only with 0.1.142, and
    // the action of the whole list would take the place of the list.
    pages: [{
      action: `interaction:load:${address}/msx/player.html`,
      items: [{ type: 'control', layout: '0,0,8,1', icon: 'play-arrow', label: 'KPuppy', action: `link:${address}/` }],
    }],
  },
}
mkdirSync(`${site}/msx`, { recursive: true })
for (const [name, value] of Object.entries(msx)) writeFileSync(`${site}/msx/${name}`, JSON.stringify(value, null, 2))
writeFileSync(`${site}/msx/player.html`, `<!DOCTYPE html>\n<meta charset="utf-8">\n<title>KPuppy</title>\n<script>window.__TRIAL__='${id}'</script>\n<script>${outside}</script>\n`)
console.log('built', id)
