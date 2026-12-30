import { afterEach, describe, expect, it } from 'vitest'
import { pieces, ways } from '../../samsung/start'
import film, { list } from '../../samsung/functions/film.mjs'

const given = 'https://a.b-static-03.cdntogo.net/hls/key/e/a4/file.mp4', base = given.replace('https', 'http')
const files = [['2160p', '03'], ['1080p', '02']].map(([quality, node]) => ({ quality, codec: 'h265', url: { http: `${quality}.mp4`, hls: `${given.replace('03', node)}/master-v1a1.m3u8?loc=nl` } }))
const audios = [{ codec: 'aac' }, { codec: 'ac3' }] as never

const as = (agent: string) => Object.defineProperty(navigator, 'userAgent', { configurable: true, value: agent })
afterEach(() => { Reflect.deleteProperty(navigator, 'userAgent') })

describe('a film for the TV of 2016', () => {
  it('goes to the player as DASH, and as the whole file only after that', () => {
    as('Tizen 2.4.0')
    const seen = (list: ReturnType<typeof ways>) => list.map(({ name, quality, node, straight, jump }) => [name, quality, node?.slice(9, 11), !!straight, !!jump])
    expect(seen(ways(files, '2160p'))).toEqual([
      ['DASH', '2160p', '03', false, false], ['DASH 2', '2160p', '03', false, true],
      // Should that server not answer, another is asked for the same.
      ['DASH', '2160p', '02', false, false], ['DASH', '1080p', '02', false, false], ['DASH 3', '2160p', '03', false, false],
      ['файл', '2160p', undefined, true, false], ['файл', '1080p', undefined, true, false],
    ])
    expect(seen(ways([files[0]], '2160p')).map(([name]) => name)).toEqual(['DASH', 'DASH 2', 'DASH 3', 'файл'])
    expect(ways(files, '1080p').map(({ name, node }) => `${name} ${node?.slice(9, 11)}`)).toEqual(['DASH 02', 'DASH 2 02', 'DASH 03', 'DASH 3 02', 'файл undefined'])
    expect(ways([{ quality: '2160p', codec: 'h265', url: { http: 'a.mp4' } }], '2160p').map(({ name }) => name)).toEqual(['файл'])
  })

  it('stays with HLS on newer TVs', () => {
    as('Tizen 5.0')
    expect(ways(files, '2160p')[0]).toMatchObject({ name: 'HLS', quality: '2160p' })
    expect(pieces(files, '2160p', 8744, audios)).toBeNull()
  })

  it('knows from the address of the HLS where the pieces lie', () => {
    as('Tizen 2.4.0')
    expect(pieces(files, '2160p', 8744, audios)).toEqual({ base: given, seconds: 8744, width: 3840, height: 2160, audio: 'ac' })
    expect(pieces(files, '1080p', 8744, audios)).toMatchObject({ width: 1920, height: 1080 })
    expect(pieces([{ quality: '1080p', codec: 'h264', url: { hls: 'a/master.m3u8' } }], '1080p')).toBeNull()
  })

  it('has its picture and one voice listed by ten seconds', () => {
    as('Tizen 2.4.0')
    const what = pieces(files, '2160p', 700, audios), text = list(what, 2, 'http')
    expect(text).toContain(`initialization="${base}/init-v1.mp4" media="${base}/seg-$Number$-v1.m4s"`)
    expect(text).toContain(`initialization="${base}/init-a2.mp4" media="${base}/seg-$Number$-a2.m4s"`)
    expect(text).toContain('codecs="ac-3"')
    expect(text).toContain('mediaPresentationDuration="PT700.000S"')
    expect(text).not.toMatch(/undefined|NaN|SegmentTimeline/)
    expect(new DOMParser().parseFromString(text, 'text/xml').querySelector('parsererror')).toBeNull()
    expect(list(what, 2, 'https')).toBe(text.replace(/http:\/\/a/g, 'https://a'))
    expect(list(what, 2, 'http', 'b-static-02.cdntogo.net')).toBe(text.replace(/b-static-03/g, 'b-static-02'))
  })

  it('is listed by the site only where it is Kino.watch’s', async () => {
    as('Tizen 2.4.0')
    const ask = (what: object, node = '') => film(new Request(`https://site/film/${Buffer.from(JSON.stringify(what)).toString('base64url')}/1/http${node}/film.mpd`))
    const what = pieces(files, '2160p', 700, audios)!, answer = await ask(what)
    expect([answer.status, answer.headers.get('content-type')]).toEqual([200, 'application/dash+xml'])
    expect(await answer.text()).toBe(list(what, 1, 'http'))
    expect(await (await ask(what, '/b-static-02.cdntogo.net')).text()).toBe(list(what, 1, 'http', 'b-static-02.cdntogo.net'))
    for (const node of ['/example.com', '/a.cdntogo.net.example.com', '/x%2F.cdntogo.net']) expect((await ask(what, node)).status).toBe(400)
    for (const other of ['https://example.com/hls/a', 'https://a.cdntogo.net.example.com/hls/a', `${given}?a`]) expect((await ask({ ...what, base: other })).status).toBe(400)
  })
})
