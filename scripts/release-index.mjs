import { createHash } from "node:crypto";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { basename } from "node:path";

const PRODUCTS = ["cli", "desktop"];
const CLI_TARGETS = [
  "aarch64-apple-darwin",
  "aarch64-unknown-linux-gnu",
  "x86_64-unknown-linux-gnu",
  "x86_64-pc-windows-msvc",
];
const VERSION = /^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$/;

function fail(message) {
  console.error(`release-index: ${message}`);
  process.exit(1);
}

function usage() {
  fail(
    "usage:\n" +
      "  release-index.mjs compare <a> <b>\n" +
      "  release-index.mjs latest <index.json> <product>\n" +
      "  release-index.mjs check <index.json> <product> <version>\n" +
      "  release-index.mjs add <index.json> <product> <version> <date> <notes-url> <out.json> <file>...\n" +
      "  release-index.mjs deprecate <index.json> <product> <version> <reason> <out.json>\n" +
      "  release-index.mjs keys <index.json> <product> <prefix>",
  );
}

function split(version) {
  const trimmed = version.trim().replace(/^v/, "");
  const cut = trimmed.search(/[-+]/);
  const core = cut === -1 ? trimmed : trimmed.slice(0, cut);
  const numbers = core.split(".").map((part) => {
    const number = Number.parseInt(part, 10);
    return Number.isNaN(number) ? 0 : number;
  });
  return { numbers, pre: cut !== -1 };
}

function compare(a, b) {
  const left = split(a);
  const right = split(b);
  for (let i = 0; i < Math.max(left.numbers.length, right.numbers.length); i++) {
    const x = left.numbers[i] ?? 0;
    const y = right.numbers[i] ?? 0;
    if (x !== y) return x > y ? 1 : -1;
  }
  if (left.pre === right.pre) return 0;
  return left.pre ? -1 : 1;
}

function product(name) {
  if (!PRODUCTS.includes(name)) fail(`unknown product '${name}', expected ${PRODUCTS.join(" or ")}`);
  return name;
}

function version(text) {
  if (!VERSION.test(text ?? "")) fail(`'${text}' is not a version like 0.1.0 or 0.2.0-rc.1`);
  return text;
}

function read(path, name) {
  if (!existsSync(path)) return { product: name, releases: [] };
  let index;
  try {
    index = JSON.parse(readFileSync(path, "utf8"));
  } catch (error) {
    fail(`${path} is not JSON: ${error.message}`);
  }
  if (index.product !== name) fail(`${path} is the index of '${index.product}', not '${name}'`);
  if (!Array.isArray(index.releases)) fail(`${path} has no releases array`);
  return index;
}

function highest(index) {
  return index.releases.map((release) => release.version).sort(compare).at(-1);
}

function refuse(index, name, wanted) {
  if (index.releases.some((release) => release.version === wanted)) {
    return `${name} ${wanted} is already in the index; files never change once published, so release a new version`;
  }
  const last = highest(index);
  if (last !== undefined && compare(wanted, last) <= 0) {
    return `${name} ${wanted} is not newer than ${last}, the last ${name} release published`;
  }
  return undefined;
}

function describe(name, wanted, path) {
  const file = basename(path);
  let target;
  let format;
  if (name === "cli") {
    const match = file.match(new RegExp(`^espx-(.+?)-(${CLI_TARGETS.join("|")})\\.tar\\.gz$`));
    if (!match || match[1] !== wanted) {
      fail(`${file} is not named espx-${wanted}-<target>.tar.gz for one of ${CLI_TARGETS.join(", ")}`);
    }
    target = match[2];
    format = "tar.gz";
  } else {
    const match = file.match(/^espx-(.+)-(macos-arm64|windows-x64)\.(zip|dmg)$/);
    if (!match || match[1] !== wanted || (match[2] === "windows-x64" && match[3] !== "zip")) {
      fail(`${file} is not named espx-${wanted}-macos-arm64.zip or .dmg, or espx-${wanted}-windows-x64.zip`);
    }
    target = match[2] === "macos-arm64" ? "aarch64-apple-darwin" : "x86_64-pc-windows-msvc";
    format = match[3];
  }
  if (!existsSync(`${path}.minisig`)) fail(`${file} has no signature beside it (${file}.minisig)`);
  const bytes = readFileSync(path);
  return {
    target,
    format,
    file,
    sha256: createHash("sha256").update(bytes).digest("hex"),
    size: statSync(path).size,
    signature: `${file}.minisig`,
  };
}

function add([path, name, wanted, date, notesUrl, out, ...files]) {
  if (!out || files.length === 0) usage();
  product(name);
  version(wanted);
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) fail(`'${date}' is not a date like 2026-11-14`);
  const index = read(path, name);
  const reason = refuse(index, name, wanted);
  if (reason) fail(reason);
  const entries = files.map((file) => describe(name, wanted, file));
  const seen = new Set();
  for (const entry of entries) {
    const key = `${entry.target} ${entry.format}`;
    if (seen.has(key)) fail(`two files for ${key}`);
    seen.add(key);
  }
  const release = { version: wanted, date, notes_url: notesUrl, yanked: false, files: entries };
  const releases = [release, ...index.releases].sort((a, b) => compare(b.version, a.version));
  writeFileSync(out, `${JSON.stringify({ ...index, product: name, releases }, null, 2)}\n`);
  console.log(`${name}.json: ${wanted} with ${entries.length} files, ${releases.length} releases in all`);
}

function deprecate([path, name, wanted, reason, out]) {
  if (out === undefined) usage();
  product(name);
  version(wanted);
  const why = reason.replace(/\s+/g, " ").trim();
  if (why === "") {
    fail("the reason is empty; say why the release is deprecated and what to do, such as 'Update to the latest release.'");
  }
  if (!existsSync(path)) fail(`${path} does not exist; fetch the ${name} index first`);
  const index = read(path, name);
  const release = index.releases.find((entry) => entry.version === wanted);
  if (!release) fail(`${name} ${wanted} is not in the index`);
  const newer = index.releases
    .filter((entry) => !entry.yanked && compare(entry.version, wanted) > 0)
    .map((entry) => entry.version)
    .sort(compare)
    .at(-1);
  if (newer === undefined) {
    fail(`${name} ${wanted} has no newer release that is not yanked; publish the release that replaces it first`);
  }
  const releases = index.releases.map((entry) => (entry === release ? { ...entry, deprecated: why } : entry));
  writeFileSync(out, `${JSON.stringify({ ...index, releases }, null, 2)}\n`);
  console.log(`${name}.json: ${wanted} deprecated (${newer} is newer): ${why}`);
}

function keys([path, name, prefix]) {
  if (prefix === undefined) usage();
  const index = read(path, product(name));
  for (const release of index.releases) {
    for (const file of release.files ?? []) {
      console.log(`${prefix}releases/${release.version}/${file.file}`);
      if (file.signature) console.log(`${prefix}releases/${release.version}/${file.signature}`);
    }
  }
}

const [mode, ...rest] = process.argv.slice(2);
switch (mode) {
  case "compare": {
    const [a, b] = rest;
    if (b === undefined) usage();
    console.log(compare(version(a), version(b)));
    break;
  }
  case "latest": {
    const [path, name] = rest;
    if (name === undefined) usage();
    const last = highest(read(path, product(name)));
    if (last !== undefined) console.log(last);
    break;
  }
  case "check": {
    const [path, name, wanted] = rest;
    if (wanted === undefined) usage();
    const reason = refuse(read(path, product(name)), name, version(wanted));
    if (reason) fail(reason);
    break;
  }
  case "add":
    add(rest);
    break;
  case "deprecate":
    deprecate(rest);
    break;
  case "keys":
    keys(rest);
    break;
  default:
    usage();
}
