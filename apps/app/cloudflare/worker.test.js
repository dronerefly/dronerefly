import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";

import worker from "./worker.js";

const MAX_BYTES = 1024 * 1024;
const URL = "https://app.dronerefly.com/dji-api/keychains";
const HEADERS = {
  "Api-Key": "",
  "Content-Type": "application/json",
  "Sec-Fetch-Site": "same-origin",
  "CF-Connecting-IP": "192.0.2.1",
  Origin: "https://app.dronerefly.com",
  Cookie: "a=b",
};

const realFetch = globalThis.fetch;
let sent;
let answer;

beforeEach(() => {
  sent = [];
  answer = () => new Response('{"data":[]}', { headers: { "Set-Cookie": "acw_tc=1" } });
  globalThis.fetch = async (url, init) => {
    sent.push({ url, ...init });
    return answer();
  };
});
afterEach(() => {
  globalThis.fetch = realFetch;
});

function ask({ url = URL, method = "POST", headers = {}, body = "{}", allowed = true, secret = "secret" } = {}) {
  const all = Object.entries({ ...HEADERS, ...headers }).filter(([, value]) => value != null);
  const request = new Request(url, { method, headers: all, body: method === "GET" ? null : body });
  const limiter = { limit: async () => ({ success: allowed }) };
  return worker.fetch(request, { RELAY_LIMIT: limiter, DJI_API_KEY: secret });
}

test("passes on the request with the key, without the browser's headers", async () => {
  const response = await ask({ body: '{"version":14}' });
  assert.equal(response.status, 200);
  assert.equal(await response.text(), '{"data":[]}');
  assert.equal(response.headers.get("Set-Cookie"), null);
  assert.equal(response.headers.get("Cache-Control"), "no-store");

  assert.equal(sent.length, 1);
  assert.equal(sent[0].url, "https://dev.dji.com/openapi/v1/flight-records/keychains");
  assert.deepEqual(sent[0].headers, { "Content-Type": "application/json", "Api-Key": "secret" });
  assert.equal(new TextDecoder().decode(sent[0].body), '{"version":14}');
});

test("gives back DJI's refusal of a key as it is", async () => {
  const refusal = '{"result":{"code":403,"msg":"invalid open_api app_key"}}';
  answer = () => new Response(refusal, { status: 403 });
  const response = await ask();
  assert.equal(response.status, 403);
  assert.equal(await response.text(), refusal);
});

test("asks DJI nothing for the requests it refuses", async () => {
  const refused = [
    [404, { url: "https://app.dronerefly.com/other" }],
    [405, { method: "GET" }],
    [403, { headers: { "Sec-Fetch-Site": "cross-site" } }],
    [403, { headers: { "Sec-Fetch-Site": null } }],
    [503, { secret: "" }],
    [413, { body: "x".repeat(MAX_BYTES + 1) }],
    [413, { headers: { "Content-Length": String(MAX_BYTES + 1) } }],
    [429, { allowed: false }],
  ];
  for (const [status, request] of refused) {
    const response = await ask(request);
    assert.equal(response.status, status);
    assert.equal(await response.text(), "");
  }
  assert.equal(sent.length, 0);
});

test("never follows a redirect with the key", async () => {
  answer = () => new Response(null, { status: 302, headers: { Location: "https://example.com" } });
  assert.equal((await ask()).status, 502);
  assert.equal(sent[0].redirect, "manual");
});

test("says when DJI can't be reached", async () => {
  answer = () => {
    throw new TypeError("fetch failed");
  };
  assert.equal((await ask()).status, 502);
});
