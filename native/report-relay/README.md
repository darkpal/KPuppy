# KPuppy Native report relay

**Not in use.** Since 0.6.0 reports go to the owner's Sentry project together
with crashes (`src/sentry.rs`), so no relay has to be kept running. It was
never deployed; it stays here in case reports should become GitHub issues.

A single function between the TV app and GitHub (native/SPEC.md, section 8).
The app sends a report here; the relay checks it and files it as an issue in
the owner's private reports repository with its own token. The app never
holds a GitHub key, so nothing in the IPK can be used to write to GitHub.

Deploying it, creating the private repository and issuing the token are the
owner's steps: see [`DEPLOY.md`](DEPLOY.md) (in Russian).

## API

`POST /report` with `Content-Type: application/json`, at most 64 KiB:

```json
{
  "schema": 1,
  "app": "com.kpuppy.native",
  "version": "0.1.0",
  "build": "abc1234 2026-12-20",
  "id": "66MXG3",
  "created": "2026-12-20T21:09:10Z",
  "sections": [
    { "title": "Summary", "lines": ["uptime 9 s", "..."] },
    { "title": "Journal, this run", "lines": ["    1.000 key   scancode 482 WEBOS_BACK · ..."] }
  ]
}
```

- No other top-level fields; `id` is six characters of Crockford base32;
  at most 12 sections, 1500 lines, 400 characters per line, 80 per title.
- `201 {"number": 17}` — the issue number, shown on the TV as the report
  number.
- `400` malformed report, `405` not POST, `413` too large, `415` not JSON,
  `429` too many reports from one address (5 per 10 minutes) or overall
  (100 per day), `502` GitHub refused, `503` relay not configured.

The app writes exactly this format (`native/src/report.rs`);
`test/sample-report.json` is a report produced by the app and is part of
the tests.

## What the relay does to a report

1. Checks method, type, size, the per-address and overall rate limits, and
   every field against the format above.
2. Cleans every line again with the same rules as the app's journal
   (`native/src/journal.rs`): URLs keep only scheme and host, e-mail
   addresses and values of sensitive keys (tokens, codes, account names,
   titles, searches, ids) become `<redacted>`, and so do bearer tokens and
   long opaque strings. The app already does this when it writes the
   journal; the relay repeats it in case an older or modified app does not.
3. Creates the issue `Report <id> · v<version>` with label `report`; each
   section becomes a heading with its lines in a code block.

Rate limits are kept in memory, so they are per instance and best effort.
The size limit and a token that can only write issues in one private
repository bound what a misbehaving client could do.

## Configuration

| Variable       | Value                                                         |
|----------------|---------------------------------------------------------------|
| `GITHUB_TOKEN` | fine-grained token: Issues read and write, the reports repository only (secret) |
| `REPORTS_REPO` | `owner/name` of the private reports repository                |

Neither value is ever committed.

## Files

- `relay.mjs` — the function. As a module it is also a complete Cloudflare
  Worker (default export).
- `netlify/functions/report.mjs`, `netlify.toml`, `public/` — the same
  function as a Netlify Function at `/report` (base directory
  `native/report-relay`).
- `test/relay.test.mjs` — tests (`npm test`, Node 20+, no dependencies);
  CI runs them in `.github/workflows/native.yml`.
