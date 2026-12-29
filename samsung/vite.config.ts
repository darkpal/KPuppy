import { defineConfig, type Plugin } from 'vite'
import preact from '@preact/preset-vite'
import { fileURLToPath } from 'node:url'
import pkg from '../package.json'

const here = (path: string) => fileURLToPath(new URL(path, import.meta.url))

/** The few places where the web app speaks of LG; its own files stay as they are. */
function forSamsung(): Plugin {
  const seen = new Set<string>()
  const changes: Array<[RegExp, string, string]> = [
    [/BACK: 461,/, 'BACK: 10009,', 'back'],
    [/PLAY_PAUSE: 463,/, 'PLAY_PAUSE: 10252,', 'play/pause'],
    [/'Web OS TV \(Kinopub TV\)'/, "'Tizen TV (Kinopub TV)'", 'device'],
    [/supportSsl: 1,/, 'supportSsl: (window as unknown as { __trusts?: () => boolean }).__trusts?.() === false ? 0 : 1,', 'ssl'],
    [/video\.play\(\)\.catch\(/g, 'Promise.resolve(video.play()).catch(', 'play'],
    [/display: 'flex'/g, "display: '-webkit-flex'", 'flex'],
    [/export function platformBack\(\): void \{/, 'export function platformBack(): void {\n  ;(window as unknown as { __leave?: () => void }).__leave?.()', 'leave'],
    // HEVC, and 4K with it, goes to the TV's own player, by way of Media Station X.
    [/support4k: 1,\n {4}supportHevc: 1,\n {4}supportHdr: 1,/, "...samsung.together('support4k', samsung.takes4k()),", 'defaults'],
    [/( {8}const initialQuality = [^\n]+\n[^\n]+\n {10}: available\[0\]\n)/, `$1        if (samsung.outside(files, initialQuality)) {
          const { itemId: currentItemId, seriesId, selectedMenuId } = stateRef.current
          saveReturnTo({ itemId: currentItemId, seriesId, selectedMenuId, screenFocus: screenFocusRef.current })
          samsung.handOver({
            files: files || [], quality: initialQuality, title, poster: item.posters?.wide || item.posters?.big, position: startTime, seconds: durationForResume || 0,
            id: itemId, video: videoNumber, season: isSeries ? season : undefined, voice: initialAudioIndex, audios
          })
          return
        }
`, 'hand over'],
    // The rest plays in the page: the file that can, through HLS or whole, and a way on where it does not start.
    [/const qualityOrder = \[\.\.\.QUALITY_ORDER\]/, 'const qualityOrder = getAvailableQualities(files)', 'best quality'],
    [/files\.find\(f => f\.quality === (\w+)\)/g, 'samsung.best(files, $1)', 'file that plays'],
    [/(options\?\.preferClassicHls && url\.hls\) \{\n    return )url\.hls/, '$1samsung.classic(selectedFile)', 'its stream'],
    [/( +)(quality: String\(raw\.quality \|\| ''\),)/, "$1$2\n$1codec: String(raw.codec || ''),", 'codec'],
    [/video\.currentTime = (startTime|target)\n/g, 'samsung.seek(video, $1)\n', 'resume'],
    [/( {2}const clearSubtitleApplyTimer = useCallback)/, `  samsung.useStart({
    video: videoRef, url, files, qualities: availableQualities, quality: controls.selectedQuality,
    load: (quality) => {
      const video = videoRef.current
      const src = getStreamUrl(files, quality, streamingType, { preferClassicHls: true })
      if (!video || !src) return
      const at = video.currentTime || startTime
      setControls(prev => ({ ...prev, selectedQuality: quality, activePanel: 'none' }))
      setErrorMessage(null)
      samsung.release(video)
      window.setTimeout(() => {
        if (videoRef.current === video) reloadStream(withHlsAudioIndex(src, controls.selectedAudioIndex), at, false)
      }, 1000)
    }
  })

$1`, 'start'],
    // No colour keys on this remote: «down» leads to the buttons, all in one row, and OK presses.
    [/( +)(\.\.\.\(onPlayNextEpisode \? \['next' as const\] : \[\]\))\n/, `$1$2,
$1...(availableQualities.length > 1 ? ['quality' as const] : []),
$1...(audios.length > 0 ? ['audio' as const] : []),
$1...(hasSubtitles ? ['subtitles' as const] : []),
$1...(hasEpisodesPanel ? ['episodes' as const] : [])
`, 'row'],
    [/( +)(else if \(primaryControlFocus === 'next'\) .+)\n/, `$1$2
$1else if (primaryControlFocus === 'quality') openQualityPanel()
$1else if (primaryControlFocus === 'audio') openAudioPanel()
$1else if (primaryControlFocus === 'subtitles') openSubtitlesPanel()
$1else if (primaryControlFocus === 'episodes') openEpisodesPanel()
`, 'row, OK'],
    [/if \(controls\.visible && \(onPlayPreviousEpisode \|\| onPlayNextEpisode\)\) \{\n( +)setPrimaryControlsActive\(true\)\n +setPrimaryControlFocus\('play'\)/,
      `if (primaryControlFocus) {
$1setPrimaryControlsActive(true)
$1setPrimaryControlFocus(last => last !== 'play' ? last : availableQualities.length > 1 ? 'quality' : audios.length > 0 ? 'audio' : 'play')`, 'row, down'],
    [/class="player-hint player-hint-(quality|audio|subtitles|episodes)"/g, "class={`player-hint player-hint-$1 ${primaryControlsActive && primaryControlFocus === '$1' ? 'focused' : ''}`}", 'row, focus'],
    // The journal is opened from the settings.
    [/( {2}\{ id: 'language', .+\n)/, "$1  { id: 'journal', labelKey: 'language', type: 'action', section: 'local' },\n", 'journal row'],
    [/\{t\[item\.labelKey\]\}/, "{item.id === 'journal' ? samsung.journalLabel(language) : t[item.labelKey]}", 'journal label'],
    [/(const activateItem = useCallback\(async \(item: SettingItem\) => \{\n)/, "$1    if (item.id === 'journal') { samsung.showJournal(); return }\n", 'journal opens'],
    // 4K, HEVC and HDR go together, and links given before a change are of no use after it.
    [/ {2}\{ id: 'supportHevc', .+\n {2}\{ id: 'supportHdr', .+\n/, '', 'HEVC and HDR rows'],
    [/updateDeviceSettings\(deviceId, \{ \[key\]: value \}\)/, 'updateDeviceSettings(deviceId, samsung.together(key, value))', 'one switch'],
    [/(await response\.json\(\)\n {2}invalidateCache\('device:info'\))\n/, "$1\n  invalidateCache('media-links')\n  invalidateCache('item')\n", 'fresh links'],
    // Asked again of TVs that signed in with an earlier trial.
    [/'kpuppy_device_defaults_applied'/, "'kpuppy_device_defaults_samsung'", 'defaults once more'],
    // There is no player of the system to hand a film to, and the player here chooses the stream itself.
    [/ {2}\{ id: 'player', .+\n/, '', 'player row'],
    [/ {2}\{ id: 'streamingType', .+\n/, '', 'stream row'],
  ]
  return {
    name: 'for-samsung',
    enforce: 'pre',
    transform(code, id) {
      if (!id.includes('/src/')) return null
      let out = code
      for (const [from, to, name] of changes) {
        if (out.search(from) >= 0) { seen.add(name); out = out.replace(from, to) }
      }
      if (/\bsamsung\.\w+\(/.test(out)) out = `import * as samsung from '${here('./start.ts')}'\n${out}`
      return out === code ? null : { code: out, map: null }
    },
    buildEnd() {
      const missing = changes.filter(([, , name]) => !seen.has(name)).map(([, , name]) => name)
      if (missing.length) throw new Error(`not found in the web app: ${missing.join(', ')}`)
    },
  }
}

export default defineConfig({
  root: here('.'),
  publicDir: false,
  plugins: [forSamsung(), preact()],
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  resolve: {
    alias: [
      { find: '@sentry/browser', replacement: here('./stub-sentry.ts') },
      { find: 'hls.js/dist/hls.light.mjs', replacement: here('./stub-hls.ts') },
    ],
  },
  build: {
    target: 'es2015',
    outDir: here('./out/es2015'),
    emptyOutDir: true,
    minify: false,
    cssCodeSplit: false,
    rollupOptions: {
      input: here('../src/index.tsx'),
      output: { format: 'iife', entryFileNames: 'app.js', assetFileNames: '[name][extname]' },
    },
  },
})
