import http from "node:http";

const PORT = Number(process.env.PORT || 8080);
const MAX_BODY_BYTES = 8192;
const ALLOWED_PROVIDERS = new Set(["bitbucket", "github", "gitlab", "codeberg", "gitea"]);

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

function isPrivateOrBlockedHost(hostname) {
  const h = hostname.toLowerCase();
  if (
    h === "localhost" ||
    h === "::1" ||
    h.endsWith(".local") ||
    h.endsWith(".internal") ||
    h === "metadata.google.internal"
  ) {
    return true;
  }
  const m = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(h);
  if (m) {
    const [a, b] = [Number(m[1]), Number(m[2])];
    if (
      a === 10 ||
      a === 127 ||
      a === 0 ||
      (a === 169 && b === 254) ||
      (a === 192 && b === 168) ||
      (a === 172 && b >= 16 && b <= 31)
    ) {
      return true;
    }
  }
  return false;
}

function resolveTokenUrl(provider, hostUrl) {
  if (provider === "bitbucket") return "https://bitbucket.org/site/oauth2/access_token";
  if (provider === "github") return "https://github.com/login/oauth/access_token";
  if (provider === "codeberg") return "https://codeberg.org/login/oauth/access_token";

  const fallback = provider === "gitlab" ? "https://gitlab.com" : "https://gitea.com";
  const baseRaw = typeof hostUrl === "string" && hostUrl.trim() ? hostUrl.trim() : fallback;
  let parsed;
  try {
    parsed = new URL(baseRaw);
  } catch {
    throw new Error("Invalid host_url");
  }
  if (parsed.protocol !== "https:" || isPrivateOrBlockedHost(parsed.hostname)) {
    throw new Error("Disallowed host_url");
  }
  const origin = parsed.origin;
  return provider === "gitlab"
    ? `${origin}/oauth/token`
    : `${origin}/login/oauth/access_token`;
}

async function postForm(url, params, basicAuth) {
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
    const resp = await fetch(url, {
      method: "POST",
      headers,
      body: new URLSearchParams(params).toString(),
      signal: controller.signal,
    });
    const text = await resp.text();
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

async function handleExchange(body) {
  const { provider, code, redirect_uri, code_verifier, host_url } = body;
  if (!ALLOWED_PROVIDERS.has(provider)) {
    return { status: 400, json: { error: "unsupported_provider" } };
  }
  if (typeof code !== "string" || !code.trim()) {
    return { status: 400, json: { error: "missing_code" } };
  }
  if (!isValidLoopbackRedirect(redirect_uri)) {
    return { status: 400, json: { error: "invalid_redirect_uri" } };
  }
  const creds = SECRETS[provider];
  if (!creds || !creds.client_id || !creds.client_secret) {
    return { status: 503, json: { error: "provider_not_configured" } };
  }

  const tokenUrl = resolveTokenUrl(provider, host_url);
  if (provider === "bitbucket") {
    const basic = Buffer.from(`${creds.client_id}:${creds.client_secret}`).toString("base64");
    return postForm(tokenUrl, { grant_type: "authorization_code", code, redirect_uri }, basic);
  }
  if (provider === "github") {
    return postForm(tokenUrl, {
      client_id: creds.client_id,
      client_secret: creds.client_secret,
      code,
      redirect_uri,
    });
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
  return postForm(tokenUrl, params);
}

async function handleRefresh(body) {
  const { provider, refresh_token, host_url } = body;
  if (!ALLOWED_PROVIDERS.has(provider)) {
    return { status: 400, json: { error: "unsupported_provider" } };
  }
  if (typeof refresh_token !== "string" || !refresh_token.trim()) {
    return { status: 400, json: { error: "missing_refresh_token" } };
  }
  const creds = SECRETS[provider];
  if (!creds || !creds.client_id || !creds.client_secret) {
    return { status: 503, json: { error: "provider_not_configured" } };
  }

  const tokenUrl = resolveTokenUrl(provider, host_url);
  if (provider === "bitbucket") {
    const basic = Buffer.from(`${creds.client_id}:${creds.client_secret}`).toString("base64");
    return postForm(tokenUrl, { grant_type: "refresh_token", refresh_token }, basic);
  }
  return postForm(tokenUrl, {
    client_id: creds.client_id,
    client_secret: creds.client_secret,
    grant_type: "refresh_token",
    refresh_token,
  });
}

const server = http.createServer(async (req, res) => {
  const path = (req.url || "/").split("?")[0];
  if (req.method === "GET" && path === "/health") {
    return jsonResponse(res, 200, {
      status: "ok",
      providers: Object.keys(SECRETS).filter((k) => ALLOWED_PROVIDERS.has(k)),
    });
  }
  if (req.method !== "POST" || (path !== "/oauth/exchange" && path !== "/oauth/refresh")) {
    return jsonResponse(res, 404, { error: "not_found" });
  }
  try {
    const body = await readJsonBody(req);
    const out = path === "/oauth/exchange" ? await handleExchange(body) : await handleRefresh(body);
    console.log(`${req.method} ${path} provider=${body.provider || "-"} status=${out.status}`);
    return jsonResponse(res, out.status, out.json);
  } catch (err) {
    const msg = err instanceof Error ? err.message : "bad_request";
    console.error(`${req.method} ${path} error=${msg}`);
    return jsonResponse(res, 400, { error: msg });
  }
});

server.listen(PORT, "0.0.0.0", () => {
  console.log(
    `CleverGit OAuth Broker listening on :${PORT} (providers: ${Object.keys(SECRETS).join(",") || "none"})`
  );
});
