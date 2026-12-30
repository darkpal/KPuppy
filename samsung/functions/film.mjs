// A film's pieces as a list that the TV's own player of 2016 takes. Kino.watch cuts HEVC into fragments of MP4 and
// lists them as HLS; that player knows such fragments only in DASH, and of DASH only what Samsung names for Tizen 2.4.
// All that is to be said comes in the address, from start.ts on the TV: nothing is asked for and nothing is kept here,
// and the player fetches the pieces from Kino.watch's own servers.
export const config = { path: ['/film/:what/:voice/:way/film.mpd', '/film/:what/:voice/:way/:node/film.mpd'] }

const attr = (value) => String(value).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`)
// What every film seen in HEVC was, or less than that: the player finds out by itself from the pieces.
const HEVC = 'hvc1.2.4.L153.B0', VOICES = { a: 'mp4a.40.2', c: 'ac-3', e: 'ec-3' }

/** The player counts by itself: the server numbers the pieces by the ten seconds in which their first picture is, and
 *  so the hundredth lies near the thousandth second whatever the length of a piece. A number in whose ten seconds no
 *  piece begins is an empty one. Alone the picture is told a quarter of a second late against the sound. `node` is the
 *  server to be asked, if not the one in the film's address. */
export function list(film, voice, way, node) {
  const { seconds, audio, width, height } = film, base = film.base.replace(/^https?/, way === 'https' ? 'https' : 'http')
    .replace(/^(\w+:\/\/[^./]+\.)[^/]+/, (all, start) => node ? start + node : all)
  const length = `PT${Number(seconds).toFixed(3)}S`, sound = VOICES[audio[voice - 1]] ?? VOICES.a
  const pieces = (track, late = 0) => `<SegmentTemplate timescale="1000" duration="10000" startNumber="1"${late ? ` presentationTimeOffset="${late}"` : ''} initialization="${attr(`${base}/init-${track}.mp4`)}" media="${attr(`${base}/seg-$Number$-${track}.m4s`)}"/>`
  return `<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" profiles="urn:mpeg:dash:profile:isoff-main:2011" type="static" mediaPresentationDuration="${length}" minBufferTime="PT10S">
<Period id="1" duration="${length}">
<AdaptationSet id="1" mimeType="video/mp4" codecs="${HEVC}" segmentAlignment="true" startWithSAP="1">
<Representation id="v1" mimeType="video/mp4" codecs="${HEVC}" width="${Number(width)}" height="${Number(height)}" sar="1:1" bandwidth="20000000">
${pieces('v1', 250)}
</Representation>
</AdaptationSet>
<AdaptationSet id="2" mimeType="audio/mp4" codecs="${sound}" segmentAlignment="true" startWithSAP="1">
<Representation id="a${voice}" mimeType="audio/mp4" codecs="${sound}" audioSamplingRate="48000" bandwidth="400000">
${pieces(`a${voice}`)}
</Representation>
</AdaptationSet>
</Period>
</MPD>
`
}

export default async (request) => {
  const headers = { 'access-control-allow-origin': '*', 'cache-control': 'no-store' }
  try {
    const [, , what, voice, way, ...rest] = new URL(request.url).pathname.split('/'), node = rest.length > 1 ? rest[0] : undefined
    const film = JSON.parse(Buffer.from(what, 'base64url').toString())
    // Only films of Kino.watch: this is not to make lists of anything else.
    if (!/^https?:\/\/[\w.-]+\.cdntogo\.net\/hls\/[\w\-./]+$/.test(film.base) || !/^\d{1,3}$/.test(voice) || !/^[\w.-]+\.cdntogo\.net$/.test(node ?? 'x.cdntogo.net')) throw new Error('not a film')
    return new Response(list(film, Number(voice), way, node), { headers: { ...headers, 'content-type': 'application/dash+xml' } })
  } catch {
    return new Response('no such film', { status: 400, headers })
  }
}
