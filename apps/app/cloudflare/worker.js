// The relay of app.dronerefly.com to the DJI API, which refuses requests whose Origin is another
// site and so can't be asked by a page. Every other path is a file of the web build, served
// without running this.
//
// The key is the user's when they set one, else the secret DJI_API_KEY, which never leaves here but
// for DJI. Never log a request.

const DJI = "https://dev.dji.com/openapi/v1/flight-records/keychains";
const PATH = "/dji-api/keychains";

/// A request holds a few hundred bytes per stretch of the flight: far under this
const MAX_BYTES = 1024 * 1024;

export default {
  async fetch(request, env) {
    if (new URL(request.url).pathname !== PATH) return refuse(404);
    if (request.method !== "POST") return refuse(405, { Allow: "POST" });
    // Browsers set it and pages can't: keeps other sites from using the relay
    if (request.headers.get("Sec-Fetch-Site") !== "same-origin") return refuse(403);

    // Without either, the app asks the user for a key
    const key = request.headers.get("Api-Key") || env.DJI_API_KEY;
    if (!key) return refuse(401);
    if (Number(request.headers.get("Content-Length")) > MAX_BYTES) return refuse(413);

    const address = request.headers.get("CF-Connecting-IP") ?? "unknown";
    const { success } = await env.RELAY_LIMIT.limit({ key: address });
    if (!success) return refuse(429, { "Retry-After": "60" });

    const body = await request.arrayBuffer();
    if (body.byteLength > MAX_BYTES) return refuse(413);

    let answer;
    try {
      // Only these headers: the browser's Origin is what DJI refuses
      answer = await fetch(DJI, {
        method: "POST",
        headers: { "Content-Type": "application/json", "Api-Key": key },
        body,
        // The key goes to this address only
        redirect: "manual",
      });
    } catch {
      return refuse(502);
    }
    if (answer.status >= 300 && answer.status < 400) return refuse(502);

    return new Response(answer.body, {
      status: answer.status,
      headers: { "Content-Type": "application/json", "Cache-Control": "no-store" },
    });
  },
};

/// An empty answer, which the app tells from DJI's own
function refuse(status, headers = {}) {
  return new Response(null, { status, headers: { "Cache-Control": "no-store", ...headers } });
}
