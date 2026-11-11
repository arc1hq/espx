interface Artifact {
  target: string;
  file: string;
  sha256: string;
  size: number;
}

interface Release {
  version: string;
  published_at?: string;
  notes_url?: string;
  artifacts: Artifact[];
}

interface ToolArtifact {
  file: string;
  sha256: string;
  size: number;
}

interface Tool {
  version: string;
  upstream?: string;
  artifacts: Record<string, ToolArtifact>;
}

interface Manifest {
  releases: Release[];
  tools: Record<string, Tool>;
}

interface Env {
  RELEASES: R2Bucket;
  ASSETS: Fetcher;
}

type Fields = Record<string, unknown>;

const PAGES: Record<string, string> = {
  "/": "/index.md",
  "/index.html": "/index.md",
};

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;

    if (path === "/v1/manifest.json") {
      return json(await manifest(env));
    }
    if (path === "/v1/latest" || path === "/v1/latest.txt") {
      return resolve((await manifest(env)).releases, url, path.endsWith(".txt"));
    }
    if (path === "/v1/tools" || path === "/v1/tools.txt") {
      return tools((await manifest(env)).tools, url, path.endsWith(".txt"));
    }
    if (path.startsWith("/v1/download/")) {
      return download(path.slice("/v1/download/".length), env);
    }
    if (path.startsWith("/v1/")) {
      return json({ error: `unknown endpoint '${path}'`, docs: `${url.origin}/llms.txt` }, 404);
    }

    const markdown = PAGES[path];
    if (markdown) {
      return page(request, url, env, markdown);
    }

    const response = await env.ASSETS.fetch(request);
    return response.status === 404 ? notFound(request, url) : response;
  },
};

async function page(request: Request, url: URL, env: Env, markdown: string): Promise<Response> {
  const accept = request.headers.get("accept") ?? "";

  const target = accept.includes("text/markdown") ? new URL(markdown, url.origin) : request;
  const response = await env.ASSETS.fetch(target);

  const headers = new Headers(response.headers);
  headers.set("vary", "Accept, Accept-Encoding");
  headers.set("link", `<${url.origin}${markdown}>; rel="alternate"; type="text/markdown"`);
  if (accept.includes("text/markdown")) {
    headers.set("content-type", "text/markdown; charset=utf-8");
  }

  return new Response(response.body, { status: response.status, headers });
}

function notFound(request: Request, url: URL): Response {
  const body = `# 404: page not found

There is no page at \`${url.pathname}\` on esparc.arc1.io.

## Where to look instead

- [Home](${url.origin}/index.md): install, quick start, how it works, the API
- [llms.txt](${url.origin}/llms.txt): what esparc is, when to use it, how to call it
- [Sitemap](${url.origin}/sitemap.xml): every indexable page
- [Source](https://github.com/arc1hq/esparc)

The home page is served as markdown at \`/index.md\`, or with an
\`Accept: text/markdown\` header.
`;

  const accept = request.headers.get("accept") ?? "";
  if (accept.includes("text/html")) {
    return new Response(htmlNotFound(url, body), {
      status: 404,
      headers: {
        "content-type": "text/html; charset=utf-8",
        vary: "Accept, Accept-Encoding",
      },
    });
  }

  return new Response(body, {
    status: 404,
    headers: {
      "content-type": "text/markdown; charset=utf-8",
      vary: "Accept, Accept-Encoding",
    },
  });
}

function htmlNotFound(url: URL, markdown: string): string {
  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>404, page not found</title>
    <meta name="robots" content="noindex" />
    <meta name="color-scheme" content="light dark" />
    <link rel="icon" href="/favicon.svg" type="image/svg+xml" />
    <link rel="stylesheet" href="/style.css" />
  </head>
  <body>
    <main>
      <nav>
        <a class="brand" href="/">
          <svg class="mark" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M12 4a8 8 0 1 0 8 8" />
            <circle cx="18.4" cy="5.6" r="2.2" />
          </svg>
          esparc
        </a>
        <span id="version">404</span>
        <div class="links">
          <a href="/index.md">docs</a>
          <a href="https://github.com/arc1hq/esparc">github</a>
        </div>
      </nav>
      <section class="hero">
        <h1>Not found.</h1>
        <p class="lede">There is no page at <code>${escapeHtml(url.pathname)}</code>.</p>
      </section>
      <h2>Where to look instead</h2>
      <pre>${escapeHtml(markdown)}</pre>
    </main>
  </body>
</html>
`;
}

function escapeHtml(text: string): string {
  return text.replace(
    /[&<>"]/g,
    (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c] as string,
  );
}

function resolve(all: Release[], url: URL, asText: boolean): Response {
  const pinned = url.searchParams.get("version")?.replace(/^v/, "");
  const release = pinned ? all.find((r) => r.version === pinned) : all[0];

  if (!release) {
    const error = pinned ? `unknown release '${pinned}'` : "no releases published yet";
    return send({ error }, 404, asText);
  }

  const target = url.searchParams.get("target");
  const current = url.searchParams.get("current");

  const fields: Fields = {
    version: release.version,
    published_at: release.published_at,
    notes_url: release.notes_url,
  };
  if (current) {
    fields.current = current;
    fields.update_available = compare(release.version, current) > 0;
  }

  if (!target) {
    fields.targets = release.artifacts.map((a) => a.target);
    return send(fields, 200, asText);
  }

  const artifact = release.artifacts.find((a) => a.target === target);
  if (!artifact) {
    fields.error = `no build for target '${target}'`;
    fields.targets = release.artifacts.map((a) => a.target);
    return send(fields, 404, asText);
  }

  return send(
    { ...fields, ...artifact, url: `${url.origin}/v1/download/${release.version}/${artifact.file}` },
    200,
    asText,
  );
}

function tools(all: Record<string, Tool>, url: URL, asText: boolean): Response {
  const names = Object.keys(all).sort();
  if (names.length === 0) {
    return send({ error: "no tools published yet" }, 404, asText);
  }

  const target = url.searchParams.get("target");
  if (!target) {
    const fields: Fields = {};
    for (const name of names) {
      fields[name] = { version: all[name].version, targets: Object.keys(all[name].artifacts).sort() };
    }
    return send(fields, 200, asText);
  }

  const fields: Fields = {};
  for (const name of names) {
    const tool = all[name];
    const artifact = tool.artifacts[target];
    if (!artifact) {
      return send(
        { error: `no ${name} build for target '${target}'`, targets: Object.keys(tool.artifacts).sort() },
        404,
        asText,
      );
    }
    fields[name] = {
      version: tool.version,
      ...artifact,
      url: `${url.origin}/v1/download/tools/${name}/${tool.version}/${artifact.file}`,
    };
  }
  return send(fields, 200, asText);
}

async function download(name: string, env: Env): Promise<Response> {
  if (!name || name.includes("..")) {
    return json({ error: "bad download path" }, 400);
  }

  const key = name.startsWith("tools/") ? name : `releases/${name}`;
  const object = await env.RELEASES.get(key);
  if (!object) {
    return json({ error: `not found: ${name}` }, 404);
  }

  return new Response(object.body, {
    headers: {
      ...CORS,
      "content-type": "application/gzip",
      "content-length": String(object.size),
      etag: object.httpEtag,
      "cache-control": "public, max-age=31536000, immutable",
    },
  });
}

async function manifest(env: Env): Promise<Manifest> {
  const object = await env.RELEASES.get("manifest.json");
  if (!object) return { releases: [], tools: {} };
  const data = await object.json<Partial<Manifest>>();
  const releases = (data.releases ?? [])
    .map((r) => ({ ...r, artifacts: r.artifacts ?? [] }))
    .sort((a, b) => compare(b.version, a.version));
  return { releases, tools: data.tools ?? {} };
}

function compare(a: string, b: string): number {
  const parts = (v: string) =>
    v.replace(/^v/, "").split(/[.+-]/).map((n) => (/^\d+$/.test(n) ? Number(n) : 0));
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
}

const CORS = { "access-control-allow-origin": "*" };

function send(fields: Fields, status: number, asText: boolean): Response {
  return asText ? text(fields, status) : json(fields, status);
}

function body(payload: unknown, status: number, type: string): Response {
  return new Response(payload as BodyInit, {
    status,
    headers: {
      ...CORS,
      "content-type": type,
      "cache-control": status === 200 ? "public, max-age=60" : "no-store",
    },
  });
}

function json(fields: unknown, status = 200): Response {
  return body(JSON.stringify(fields, null, 2) + "\n", status, "application/json; charset=utf-8");
}

function text(fields: Fields, status = 200): Response {
  return body(flatten(fields).join("\n") + "\n", status, "text/plain; charset=utf-8");
}

function flatten(fields: Fields, prefix = ""): string[] {
  const lines: string[] = [];
  for (const [k, v] of Object.entries(fields)) {
    if (v === null || v === undefined || v === "") continue;
    if (Array.isArray(v)) lines.push(`${prefix}${k}=${v.join(" ")}`);
    else if (typeof v === "object") lines.push(...flatten(v as Fields, `${prefix}${k}.`));
    else lines.push(`${prefix}${k}=${v}`);
  }
  return lines;
}
