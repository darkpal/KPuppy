// KPuppy Native report relay.
//
// Accepts a report from the TV app (POST, JSON), checks its size and
// format, limits how often reports arrive, cleans every line once more and
// files the report as an issue in a private GitHub repository with the
// relay's own token. The app never holds a GitHub key. The response is
// {"number": <issue number>}, which the TV shows as the report number.
//
// No dependencies. Runs as a Cloudflare Worker as is (the default export),
// and on Netlify through netlify/functions/report.mjs.
//
// Configuration (environment variables or secrets):
//   GITHUB_TOKEN  fine-grained token: Issues read/write on REPORTS_REPO only
//   REPORTS_REPO  "owner/name" of the private repository for reports

export const MAX_BODY_BYTES = 64 * 1024;
export const MAX_SECTIONS = 12;
export const MAX_LINES = 1500;
export const MAX_LINE_CHARS = 400;
export const MAX_TITLE_CHARS = 80;
export const PER_CLIENT = { limit: 5, windowMs: 10 * 60 * 1000 };
export const OVERALL = { limit: 100, windowMs: 24 * 60 * 60 * 1000 };
const APP_ID = "com.kpuppy.native";
const ISSUE_BODY_LIMIT = 60000;

/** Rate limits kept in memory: per client address and overall. Best effort,
 * since a platform may run several instances; the per-report size limit and
 * a token scoped to one private repository bound the damage either way. */
export function createLimiter({ now = () => Date.now() } = {}) {
  const clients = new Map();
  let overall = [];
  return {
    allow(client) {
      const t = now();
      overall = overall.filter((x) => t - x < OVERALL.windowMs);
      const hits = (clients.get(client) || []).filter((x) => t - x < PER_CLIENT.windowMs);
      if (hits.length >= PER_CLIENT.limit || overall.length >= OVERALL.limit) {
        clients.set(client, hits);
        return false;
      }
      hits.push(t);
      overall.push(t);
      clients.set(client, hits);
      if (clients.size > 10000) clients.clear();
      return true;
    },
  };
}

const SENSITIVE_KEYS = [
  "access_token", "refresh_token", "token", "client_secret", "secret", "password", "passwd",
  "authorization", "device_code", "user_code", "code", "email", "login", "username", "user",
  "name", "title", "query", "search", "q", "id", "item", "item_id", "media_id", "episode", "season",
];
const KEY_VALUE = new RegExp(
  `(^|[^A-Za-z0-9_])(${SENSITIVE_KEYS.join("|")})("?\\s*[=:]\\s*)("[^"]*"?|'[^']*'?|[^\\s&,;})]+)`,
  "gi",
);

/** The app cleans lines when it writes them; the relay repeats the same
 * rules in case an older or modified app sends something it should not. */
export function redact(line) {
  return String(line)
    .replace(/(https?:\/\/)(?:[^\s/?#"'<>@]*@)?([^\s/?#"'<>)\],]+)[^\s"'<>)\],]*/gi, (m, scheme, host) => {
      const rest = m.slice(m.indexOf(host) + host.length);
      return scheme.toLowerCase() + host + (rest ? "/…" : "");
    })
    .replace(/[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}/g, "<email>")
    .replace(/(bearer\s+)[^\s"',]+/gi, "$1<redacted>")
    .replace(KEY_VALUE, (m, pre, key, sep, value) => {
      if (value === "<redacted>" || value === '"<redacted>"' || value === "'<redacted>'") return m;
      const quote = value[0] === '"' || value[0] === "'" ? value[0] : "";
      return `${pre}${key}${sep}${quote}<redacted>${quote && value.endsWith(quote) && value.length > 1 ? quote : ""}`;
    })
    .replace(/[A-Za-z0-9_\-+=]{20,}/g, (run) => (/[A-Za-z]/.test(run) && /[0-9]/.test(run) ? "<redacted>" : run));
}

function isString(value, max) {
  return typeof value === "string" && value.length <= max;
}

/** Checks a parsed report against the format the app sends (schema 1) and
 * returns a cleaned copy. */
export function validate(report) {
  const fail = (error) => ({ ok: false, error });
  if (!report || typeof report !== "object" || Array.isArray(report)) return fail("report must be an object");
  const allowed = ["schema", "app", "version", "build", "id", "created", "sections"];
  const extra = Object.keys(report).filter((k) => !allowed.includes(k));
  if (extra.length) return fail(`unknown fields: ${extra.join(", ")}`);
  if (report.schema !== 1) return fail("schema must be 1");
  if (report.app !== APP_ID) return fail(`app must be ${APP_ID}`);
  if (!isString(report.version, 32) || !/^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$/.test(report.version)) {
    return fail("bad version");
  }
  if (!isString(report.build, 64)) return fail("bad build");
  if (!isString(report.id, 6) || !/^[0-9A-HJKMNP-TV-Z]{6}$/.test(report.id)) return fail("bad id");
  if (!isString(report.created, 20) || !/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(report.created)) {
    return fail("bad created");
  }
  const sections = report.sections;
  if (!Array.isArray(sections) || sections.length === 0 || sections.length > MAX_SECTIONS) {
    return fail(`sections must be 1..${MAX_SECTIONS}`);
  }
  let lines = 0;
  const cleaned = [];
  for (const section of sections) {
    if (!section || typeof section !== "object" || Array.isArray(section)) return fail("bad section");
    const keys = Object.keys(section);
    if (keys.length !== 2 || !keys.includes("title") || !keys.includes("lines")) return fail("bad section fields");
    if (!isString(section.title, MAX_TITLE_CHARS)) return fail("bad section title");
    if (!Array.isArray(section.lines)) return fail("bad section lines");
    for (const line of section.lines) {
      if (!isString(line, MAX_LINE_CHARS)) return fail(`each line must be a string of at most ${MAX_LINE_CHARS} chars`);
    }
    lines += section.lines.length;
    if (lines > MAX_LINES) return fail(`at most ${MAX_LINES} lines`);
    cleaned.push({ title: redact(section.title), lines: section.lines.map(redact) });
  }
  return {
    ok: true,
    report: { ...report, build: redact(report.build), sections: cleaned },
  };
}

/** The GitHub issue for a validated report. */
export function issueFor(report) {
  const fence = (text) => text.replace(/`{3,}/g, (m) => "ʼ".repeat(m.length));
  const head = [
    `Report \`${report.id}\` from ${report.app} ${report.version} (${report.build}), created ${report.created} by the TV clock.`,
    "",
  ];
  const parts = [];
  for (const section of report.sections) {
    parts.push(`### ${fence(section.title)}`, "", "````text", ...section.lines.map(fence), "````", "");
  }
  let body = [...head, ...parts].join("\n");
  if (body.length > ISSUE_BODY_LIMIT) {
    body = body.slice(0, ISSUE_BODY_LIMIT) + "\n````\n\n(cut to fit the issue size limit)";
  }
  return { title: `Report ${report.id} · v${report.version}`, body, labels: ["report"] };
}

function json(status, value) {
  return new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json; charset=utf-8", "cache-control": "no-store" },
  });
}

function clientAddress(request) {
  const h = request.headers;
  return (
    h.get("cf-connecting-ip") ||
    h.get("x-nf-client-connection-ip") ||
    (h.get("x-forwarded-for") || "").split(",")[0].trim() ||
    "unknown"
  );
}

/** Handles one request. `deps.fetch` and `deps.limiter` are replaceable for
 * tests. */
export async function handle(request, env, deps = {}) {
  const doFetch = deps.fetch || globalThis.fetch;
  const limiter = deps.limiter || sharedLimiter;
  if (request.method !== "POST") return json(405, { error: "POST a report" });
  if (!env || !env.GITHUB_TOKEN || !env.REPORTS_REPO || !/^[\w.-]+\/[\w.-]+$/.test(env.REPORTS_REPO)) {
    return json(503, { error: "relay is not configured" });
  }
  if (!(request.headers.get("content-type") || "").toLowerCase().startsWith("application/json")) {
    return json(415, { error: "send application/json" });
  }
  const declared = Number(request.headers.get("content-length") || 0);
  if (declared > MAX_BODY_BYTES) return json(413, { error: "report too large" });
  const text = await request.text();
  if (new TextEncoder().encode(text).length > MAX_BODY_BYTES) return json(413, { error: "report too large" });
  if (!limiter.allow(clientAddress(request))) return json(429, { error: "too many reports, try later" });

  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch {
    return json(400, { error: "invalid JSON" });
  }
  const checked = validate(parsed);
  if (!checked.ok) return json(400, { error: checked.error });

  const response = await doFetch(`https://api.github.com/repos/${env.REPORTS_REPO}/issues`, {
    method: "POST",
    headers: {
      authorization: `Bearer ${env.GITHUB_TOKEN}`,
      accept: "application/vnd.github+json",
      "x-github-api-version": "2022-11-28",
      "user-agent": "kpuppy-report-relay",
      "content-type": "application/json",
    },
    body: JSON.stringify(issueFor(checked.report)),
  });
  if (!response.ok) return json(502, { error: "could not file the report" });
  const issue = await response.json();
  return json(201, { number: issue.number });
}

const sharedLimiter = createLimiter();

// Cloudflare Workers entry point.
export default {
  async fetch(request, env) {
    return handle(request, env);
  },
};
