import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { createLimiter, handle, issueFor, MAX_BODY_BYTES, PER_CLIENT, redact, validate } from "../relay.mjs";

// A report written by the app itself (native/src/report.rs), so the app
// and the relay agree on the format.
const sample = JSON.parse(readFileSync(new URL("./sample-report.json", import.meta.url), "utf8"));
const env = { GITHUB_TOKEN: "test-token", REPORTS_REPO: "owner/kpuppy-reports" };

function request(body, { method = "POST", type = "application/json", ip = "203.0.113.7" } = {}) {
  return new Request("https://relay.example/report", {
    method,
    headers: { "content-type": type, "cf-connecting-ip": ip },
    body: method === "POST" ? (typeof body === "string" ? body : JSON.stringify(body)) : undefined,
  });
}

function fakeGitHub(status = 201) {
  const calls = [];
  const fetch = async (url, init) => {
    calls.push({ url, init, body: JSON.parse(init.body) });
    return new Response(JSON.stringify({ number: 42 }), { status });
  };
  return { fetch, calls };
}

test("files a valid report as an issue and returns its number", async () => {
  const github = fakeGitHub();
  const res = await handle(request(sample), env, { fetch: github.fetch, limiter: createLimiter() });
  assert.equal(res.status, 201);
  assert.deepEqual(await res.json(), { number: 42 });
  assert.equal(github.calls.length, 1);
  const call = github.calls[0];
  assert.equal(call.url, "https://api.github.com/repos/owner/kpuppy-reports/issues");
  assert.equal(call.init.headers.authorization, "Bearer test-token");
  assert.equal(call.body.title, `Report ${sample.id} · v${sample.version}`);
  assert.deepEqual(call.body.labels, ["report"]);
  assert.match(call.body.body, /### Remote keys/);
  assert.match(call.body.body, /82 Up · 0x40000052/);
});

test("rejects what is not a well-formed report", async () => {
  const limiter = createLimiter();
  const deps = { fetch: fakeGitHub().fetch, limiter };
  const status = async (body, opts) => (await handle(request(body, opts), env, deps)).status;
  assert.equal(await status(sample, { method: "GET" }), 405);
  assert.equal(await status(sample, { type: "text/plain" }), 415);
  assert.equal(await status("{not json", { ip: "a" }), 400);
  assert.equal(await status({ ...sample, app: "com.other" }, { ip: "b" }), 400);
  assert.equal(await status({ ...sample, extra: 1 }, { ip: "c" }), 400);
  assert.equal(await status({ ...sample, id: "IIIIII" }, { ip: "d" }), 400);
  const big = { ...sample, sections: [{ title: "Journal", lines: Array(1400).fill("x".repeat(60)) }] };
  assert.equal(await status(big, { ip: "e" }), 413);
  assert.ok(JSON.stringify(big).length > MAX_BODY_BYTES);
});

test("needs its configuration", async () => {
  const res = await handle(request(sample), {}, { fetch: fakeGitHub().fetch, limiter: createLimiter() });
  assert.equal(res.status, 503);
});

test("limits reports per client", async () => {
  const limiter = createLimiter();
  const github = fakeGitHub();
  const statuses = [];
  for (let i = 0; i <= PER_CLIENT.limit; i++) {
    statuses.push((await handle(request(sample), env, { fetch: github.fetch, limiter })).status);
  }
  assert.deepEqual(statuses, [...Array(PER_CLIENT.limit).fill(201), 429]);
  const other = await handle(request(sample, { ip: "198.51.100.1" }), env, { fetch: github.fetch, limiter });
  assert.equal(other.status, 201);
});

test("the limit window passes", () => {
  let now = 0;
  const limiter = createLimiter({ now: () => now });
  for (let i = 0; i < PER_CLIENT.limit; i++) assert.ok(limiter.allow("x"));
  assert.ok(!limiter.allow("x"));
  now += PER_CLIENT.windowMs + 1;
  assert.ok(limiter.allow("x"));
});

test("hides GitHub failures from the client", async () => {
  const res = await handle(request(sample), env, { fetch: fakeGitHub(401).fetch, limiter: createLimiter() });
  assert.equal(res.status, 502);
  assert.deepEqual(await res.json(), { error: "could not file the report" });
});

test("cleans lines again before filing", async () => {
  const dirty = {
    ...sample,
    sections: [
      {
        title: "Journal",
        lines: [
          "GET https://api.service-kp.com/v1/items/12345?access_token=abc OK",
          "user john@mail.example.ua token=s3cret code: XK7Q2M",
          'json {"refresh_token": "eyJhbGci", "title": "Some Film"}',
          "Authorization: Bearer abc.def",
          "hash 5f2b8c1e9a7d4e3f2a1b0c9d end",
        ],
      },
    ],
  };
  const github = fakeGitHub();
  const res = await handle(request(dirty), env, { fetch: github.fetch, limiter: createLimiter() });
  assert.equal(res.status, 201);
  const body = github.calls[0].body.body;
  for (const secret of ["/v1/items", "abc OK", "john@", "s3cret", "XK7Q2M", "eyJhbGci", "Some Film", "abc.def", "5f2b8c1e"]) {
    assert.ok(!body.includes(secret), `leaked ${secret}`);
  }
  assert.match(body, /https:\/\/api\.service-kp\.com\/…/);
});

test("redaction keeps ordinary diagnostics", () => {
  for (const line of [
    "KEY scancode 482 WEBOS_BACK · keycode 0x400001e2 ?",
    "SDL 2.0.10 · driver wayland · /usr/lib/libSDL2-2.0.so.0",
    "Нажмите Back ещё раз, чтобы выйти",
    "screen diagnostics opened",
  ]) {
    assert.equal(redact(line), line);
  }
  assert.equal(redact("token=<redacted> again"), "token=<redacted> again");
});

test("issue bodies are fenced safely and capped", () => {
  const checked = validate({
    ...sample,
    sections: [
      { title: "Weird", lines: ["```", "````text"] },
      { title: "Journal", lines: Array(1400).fill("y".repeat(60)) },
    ],
  });
  assert.ok(checked.ok);
  const issue = issueFor(checked.report);
  assert.ok(!/^```(?!`)/m.test(issue.body.replace(/^````(text)?$/gm, "")), "inner fences neutralised");
  assert.ok(issue.body.length <= 60100);
});
