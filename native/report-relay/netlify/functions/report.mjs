// Netlify Functions entry point for the report relay (POST /report).
import { createLimiter, handle } from "../../relay.mjs";

const limiter = createLimiter();

function variable(name) {
  return globalThis.Netlify?.env?.get(name) ?? process.env[name];
}

export default async (request) =>
  handle(request, { GITHUB_TOKEN: variable("GITHUB_TOKEN"), REPORTS_REPO: variable("REPORTS_REPO") }, { limiter });

export const config = { path: "/report" };
