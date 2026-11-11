import { createHash } from "node:crypto";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const TARGETS = ["aarch64-apple-darwin", "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"];
const UPSTREAM = {
  espflash: "esp-rs/espflash",
  "cargo-espflash": "esp-rs/espflash",
  "esp-generate": "esp-rs/esp-generate",
  espup: "esp-rs/espup",
};

const [mode, ...rest] = process.argv.slice(2);

function usage() {
  console.error(
    "usage: manifest.mjs release <version> <notes-url> <dir> <previous.json> <out.json>\n" +
      "       manifest.mjs tools <dir> <previous.json> <out.json>",
  );
  process.exit(1);
}

function readPrevious(path) {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch {
    console.error("no usable previous manifest, starting a fresh one");
    return {};
  }
}

function describe(dir, file) {
  const bytes = readFileSync(join(dir, file));
  return { file, sha256: createHash("sha256").update(bytes).digest("hex"), size: bytes.length };
}

function release([version, notesUrl, dir, previousPath, outPath]) {
  if (!version || !dir || !outPath) usage();

  const artifacts = readdirSync(dir)
    .filter((file) => file.startsWith(`esparc-${version}-`) && file.endsWith(".tar.gz"))
    .map((file) => ({
      target: file.replace(`esparc-${version}-`, "").replace(/\.tar\.gz$/, ""),
      ...describe(dir, file),
    }))
    .sort((a, b) => a.target.localeCompare(b.target));

  if (artifacts.length === 0) {
    console.error(`no esparc-${version}-*.tar.gz artifacts found in ${dir}`);
    process.exit(1);
  }

  const previous = readPrevious(previousPath);
  const releases = (previous.releases ?? []).filter((r) => r.version !== version);
  releases.unshift({
    version,
    published_at: new Date().toISOString(),
    notes_url: notesUrl || undefined,
    artifacts,
  });

  writeFileSync(outPath, JSON.stringify({ ...previous, releases }, null, 2) + "\n");
  console.log(`manifest: ${version} with ${artifacts.length} artifacts, ${releases.length} releases total`);
}

function tools([dir, previousPath, outPath]) {
  if (!dir || !outPath) usage();

  const pattern = new RegExp(`^(.+)-(\\d+\\.\\d+\\.\\d+)-(${TARGETS.join("|")})\\.tar\\.gz$`);
  const tools = {};
  for (const file of readdirSync(dir).sort()) {
    const match = pattern.exec(file);
    if (!match) continue;
    const [, name, version, target] = match;
    const repo = UPSTREAM[name];
    if (!repo) {
      console.error(`unknown tool '${name}' in ${file}`);
      process.exit(1);
    }
    tools[name] ??= {
      version,
      upstream: `https://github.com/${repo}/releases/tag/v${version}`,
      artifacts: {},
    };
    if (tools[name].version !== version) {
      console.error(`${name} appears at both ${tools[name].version} and ${version}`);
      process.exit(1);
    }
    tools[name].artifacts[target] = describe(dir, file);
  }

  for (const [name, tool] of Object.entries(tools)) {
    const missing = TARGETS.filter((t) => !tool.artifacts[t]);
    if (missing.length) {
      console.error(`${name} ${tool.version} is missing builds for ${missing.join(", ")}`);
      process.exit(1);
    }
  }
  if (Object.keys(tools).length === 0) {
    console.error(`no tool archives found in ${dir}`);
    process.exit(1);
  }

  const previous = readPrevious(previousPath);
  writeFileSync(outPath, JSON.stringify({ ...previous, tools }, null, 2) + "\n");
  console.log(
    `manifest: tools ${Object.entries(tools)
      .map(([name, tool]) => `${name} ${tool.version}`)
      .join(", ")}`,
  );
}

if (mode === "release") release(rest);
else if (mode === "tools") tools(rest);
else usage();
