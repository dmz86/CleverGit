import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const PORT = Number(process.env.PORT || 8080);
const MAX_BODY_BYTES = 8192;
export const MAX_UPSTREAM_RESPONSE_BYTES = 65536;

const CANONICAL_CLOUD_PROVIDERS = Object.freeze({
  gitlab: Object.freeze({
    origin: "https://gitlab.com",
    tokenUrl: "https://gitlab.com/oauth/token",
  }),
  github: Object.freeze({
    origin: "https://github.com",
    tokenUrl: "https://github.com/login/oauth/access_token",
  }),
  bitbucket: Object.freeze({
    origin: "https://bitbucket.org",
    tokenUrl: "https://bitbucket.org/site/oauth2/access_token",
  }),
  codeberg: Object.freeze({
    origin: "https://codeberg.org",
    tokenUrl: "https://codeberg.org/login/oauth/access_token",
  }),
  gitea: Object.freeze({
    origin: "https://gitea.com",
    tokenUrl: "https://gitea.com/login/oauth/access_token",
  }),
});

const ALLOWED_PROVIDERS = new Set(Object.keys(CANONICAL_CLOUD_PROVIDERS));

const NON_CANONICAL_HOST_ERROR =
  "Non-canonical host_url rejected: self-hosted instances must configure per-instance OAuth credentials directly in CleverGit rather than using the managed cloud broker.";

function loadSecrets() {
  const raw = process.env.CLEVERGIT_OAUTH_SECRETS_JSON || "";
  if (!raw.trim()) return {};
  try {
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    console.error("Failed to parse CLEVERGIT_OAUTH_SECRETS_JSON");
    return {};
  }
}

const SECRETS = loadSecrets();

function jsonResponse(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
  });
  res.end(body);
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    let size = 0;
    const chunks = [];
    req.on("data", (chunk) => {
      size += chunk.length;
      if (size > MAX_BODY_BYTES) {
        reject(new Error("Payload too large"));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => {
      try {
        const text = Buffer.concat(chunks).toString("utf8");
        resolve(text ? JSON.parse(text) : {});
      } catch {
        reject(new Error("Invalid JSON body"));
      }
    });
    req.on("error", reject);
  });
}

function isValidLoopbackRedirect(uri) {
  if (typeof uri !== "string" || !uri) return false;
  try {
    const u = new URL(uri);
    const isLoopback = u.hostname === "127.0.0.1" || u.hostname === "localhost";
    return u.protocol === "http:" && isLoopback && u.pathname === "/clevergit/oauth";
  } catch {
    return false;
  }
}

export function resolveTokenUrl(provider, hostUrl) {
  const canonical = Object.hasOwn(CANONICAL_CLOUD_PROVIDERS, provider)
    ? CANONICAL_CLOUD_PROVIDERS[provider]
    : null;
  if (!canonical) {
    throw new Error("Unsupported provider");
  }

  if (hostUrl !== undefined && hostUrl !== null) {
    if (typeof hostUrl !== "string") {
      throw new Error(NON_CANONICAL_HOST_ERROR);
    }
    const trimmed = hostUrl.trim();
    if (trimmed !== "") {
      let parsed;
      try {
        parsed = new URL(trimmed);
      } catch {
        throw new Error(NON_CANONICAL_HOST_ERROR);
      }
      const hasCleanRootPath = parsed.pathname === "/" || parsed.pathname === "";
      if (
        parsed.origin !== canonical.origin ||
        !hasCleanRootPath ||
        parsed.username !== "" ||
        parsed.password !== "" ||
        parsed.search !== "" ||
        parsed.hash !== ""
      ) {
        throw new Error(NON_CANONICAL_HOST_ERROR);
      }
    }
  }

  return canonical.tokenUrl;
}

class ResponseTooLargeError extends Error {
  constructor() {
    super(`Upstream response exceeded ${MAX_UPSTREAM_RESPONSE_BYTES} bytes`);
    this.name = "ResponseTooLargeError";
  }
}

async function readBoundedResponseText(resp, maxBytes) {
  const contentLengthHeader = resp.headers?.get("content-length");
  if (contentLengthHeader !== null && contentLengthHeader !== undefined) {
    const declared = Number(contentLengthHeader);
    if (Number.isFinite(declared) && declared > maxBytes) {
      if (resp.body) {
        await resp.body.cancel().catch(() => {});
      }
      throw new ResponseTooLargeError();
    }
  }

  if (!resp.body) {
    return "";
  }

  const reader = resp.body.getReader();
  const chunks = [];
  let totalBytes = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      const buf = Buffer.isBuffer(value) ? value : Buffer.from(value);
      totalBytes += buf.length;
      if (totalBytes > maxBytes) {
        await reader.cancel().catch(() => {});
        throw new ResponseTooLargeError();
      }
      chunks.push(buf);
    }
  } finally {
    reader.releaseLock();
  }
  return Buffer.concat(chunks, totalBytes).toString("utf8");
}

export async function postForm(url, params, basicAuth, fetchImpl = fetch) {
  const headers = {
    Accept: "application/json",
    "Content-Type": "application/x-www-form-urlencoded",
  };
  if (basicAuth) {
    headers.Authorization = `Basic ${basicAuth}`;
  }
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 10_000);
  try {
    let resp;
    try {
      resp = await fetchImpl(url, {
        method: "POST",
        headers,
        body: new URLSearchParams(params).toString(),
        redirect: "error",
        signal: controller.signal,
      });
    } catch (err) {
      if (err && err.name === "AbortError") {
        return { status: 504, json: { error: "upstream_timeout" } };
      }
      return { status: 502, json: { error: "upstream_fetch_failed" } };
    }

    let text;
    try {
      text = await readBoundedResponseText(resp, MAX_UPSTREAM_RESPONSE_BYTES);
    } catch (err) {
      if (err instanceof ResponseTooLargeError) {
        return { status: 502, json: { error: "upstream_response_too_large" } };
      }
      return { status: 502, json: { error: "upstream_read_failed" } };
    }

    let json;
    try {
      json = JSON.parse(text);
    } catch {
      json = { error: "invalid_upstream_response", status: resp.status };
    }
    return { status: resp.status, json };
  } finally {
    clearTimeout(timer);
  }
}

export async function handleExchange(body, secrets = SECRETS, fetchImpl = fetch) {
  const { provider, code, redirect_uri, code_verifier, host_url } = body || {};
  if (!ALLOWED_PROVIDERS.has(provider)) {
    return { status: 400, json: { error: "unsupported_provider" } };
  }
  if (typeof code !== "string" || !code.trim()) {
    return { status: 400, json: { error: "missing_code" } };
  }
  if (!isValidLoopbackRedirect(redirect_uri)) {
    return { status: 400, json: { error: "invalid_redirect_uri" } };
  }

  let tokenUrl;
  try {
    tokenUrl = resolveTokenUrl(provider, host_url);
  } catch (err) {
    return { status: 400, json: { error: err instanceof Error ? err.message : NON_CANONICAL_HOST_ERROR } };
  }

  const creds = Object.hasOwn(secrets, provider) ? secrets[provider] : null;
  if (!creds || !creds.client_id || !creds.client_secret) {
    return { status: 503, json: { error: "provider_not_configured" } };
  }

  if (provider === "bitbucket") {
    const basic = Buffer.from(`${creds.client_id}:${creds.client_secret}`).toString("base64");
    const primary = await postForm(
      tokenUrl,
      { grant_type: "authorization_code", code },
      basic,
      fetchImpl
    );
    if (primary.status >= 200 && primary.status < 300) {
      return primary;
    }
    return postForm(
      tokenUrl,
      { grant_type: "authorization_code", code, redirect_uri },
      basic,
      fetchImpl
    );
  }
  if (provider === "github") {
    return postForm(
      tokenUrl,
      {
        client_id: creds.client_id,
        client_secret: creds.client_secret,
        code,
        redirect_uri,
      },
      undefined,
      fetchImpl
    );
  }
  const params = {
    client_id: creds.client_id,
    client_secret: creds.client_secret,
    code,
    grant_type: "authorization_code",
    redirect_uri,
  };
  if (typeof code_verifier === "string" && code_verifier.trim()) {
    params.code_verifier = code_verifier.trim();
  }
  return postForm(tokenUrl, params, undefined, fetchImpl);
}

export async function handleRefresh(body, secrets = SECRETS, fetchImpl = fetch) {
  const { provider, refresh_token, host_url } = body || {};
  if (!ALLOWED_PROVIDERS.has(provider)) {
    return { status: 400, json: { error: "unsupported_provider" } };
  }
  if (typeof refresh_token !== "string" || !refresh_token.trim()) {
    return { status: 400, json: { error: "missing_refresh_token" } };
  }

  let tokenUrl;
  try {
    tokenUrl = resolveTokenUrl(provider, host_url);
  } catch (err) {
    return { status: 400, json: { error: err instanceof Error ? err.message : NON_CANONICAL_HOST_ERROR } };
  }

  const creds = Object.hasOwn(secrets, provider) ? secrets[provider] : null;
  if (!creds || !creds.client_id || !creds.client_secret) {
    return { status: 503, json: { error: "provider_not_configured" } };
  }

  if (provider === "bitbucket") {
    const basic = Buffer.from(`${creds.client_id}:${creds.client_secret}`).toString("base64");
    return postForm(tokenUrl, { grant_type: "refresh_token", refresh_token }, basic, fetchImpl);
  }
  return postForm(
    tokenUrl,
    {
      client_id: creds.client_id,
      client_secret: creds.client_secret,
      grant_type: "refresh_token",
      refresh_token,
    },
    undefined,
    fetchImpl
  );
}

export function createBrokerServer(secrets = SECRETS, fetchImpl = fetch) {
  return http.createServer(async (req, res) => {
    const reqPath = (req.url || "/").split("?")[0];
    if (req.method === "GET" && reqPath === "/health") {
      return jsonResponse(res, 200, {
        status: "ok",
        providers: Object.keys(secrets).filter((k) => ALLOWED_PROVIDERS.has(k)),
      });
    }
    if (req.method !== "POST" || (reqPath !== "/oauth/exchange" && reqPath !== "/oauth/refresh")) {
      return jsonResponse(res, 404, { error: "not_found" });
    }
    try {
      const body = await readJsonBody(req);
      const out =
        reqPath === "/oauth/exchange"
          ? await handleExchange(body, secrets, fetchImpl)
          : await handleRefresh(body, secrets, fetchImpl);
      console.log(`${req.method} ${reqPath} provider=${body.provider || "-"} status=${out.status}`);
      return jsonResponse(res, out.status, out.json);
    } catch (err) {
      const msg = err instanceof Error ? err.message : "bad_request";
      console.error(`${req.method} ${reqPath} error=${msg}`);
      return jsonResponse(res, 400, { error: msg });
    }
  });
}

const isMainModule =
  Boolean(process.argv[1]) &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMainModule) {
  const server = createBrokerServer();
  server.listen(PORT, "0.0.0.0", () => {
    console.log(
      `CleverGit OAuth Broker listening on :${PORT} (providers: ${Object.keys(SECRETS).join(",") || "none"})`
    );
  });
}
