import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const tool = fileURLToPath(new URL("./release-index.mjs", import.meta.url));
const work = mkdtempSync(join(tmpdir(), "release-index-"));
after(() => rmSync(work, { recursive: true, force: true }));

const reason = "It downloads its tools from esparc.arc1.io. Update to the latest release.";

function release(version, yanked = false) {
  return {
    version,
    date: "2026-11-14",
    notes_url: `https://www.espx.dev/changelog#${version}`,
    yanked,
    files: [
      {
        target: "aarch64-apple-darwin",
        format: "tar.gz",
        file: `espx-${version}-aarch64-apple-darwin.tar.gz`,
        sha256: "0".repeat(64),
        size: 1,
        signature: `espx-${version}-aarch64-apple-darwin.tar.gz.minisig`,
      },
    ],
  };
}

let count = 0;
function index(...releases) {
  const path = join(work, `index-${count++}.json`);
  writeFileSync(path, JSON.stringify({ product: "cli", releases }));
  return path;
}

function run(...args) {
  const result = spawnSync(process.execPath, [tool, ...args], { encoding: "utf8" });
  return { status: result.status, stdout: result.stdout, stderr: result.stderr };
}

test("deprecate marks a release with its reason and leaves the rest as it was", () => {
  const path = index(release("0.2.0"), release("0.1.1"), release("0.1.0"));
  const out = join(work, "out.json");
  const result = run("deprecate", path, "cli", "0.1.1", `  ${reason}\n`, out);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /0\.1\.1 deprecated \(0\.2\.0 is newer\)/);
  const written = JSON.parse(readFileSync(out, "utf8"));
  const before = JSON.parse(readFileSync(path, "utf8"));
  assert.equal(written.product, "cli");
  assert.deepEqual(
    written.releases.map((entry) => [entry.version, entry.deprecated]),
    [
      ["0.2.0", undefined],
      ["0.1.1", reason],
      ["0.1.0", undefined],
    ],
  );
  const { deprecated, ...rest } = written.releases[1];
  assert.equal(typeof deprecated, "string");
  assert.deepEqual(rest, before.releases[1]);
  assert.equal(written.releases[1].yanked, false);
});

test("deprecating twice keeps the newest reason", () => {
  const path = index(release("0.2.0"), { ...release("0.1.0"), deprecated: "Old reason." });
  const out = join(work, "again.json");
  assert.equal(run("deprecate", path, "cli", "0.1.0", reason, out).status, 0);
  assert.equal(JSON.parse(readFileSync(out, "utf8")).releases[1].deprecated, reason);
});

test("deprecate refuses a release with nothing newer to update to", () => {
  const out = join(work, "refused.json");
  const latest = run("deprecate", index(release("0.1.1"), release("0.1.0")), "cli", "0.1.1", reason, out);
  assert.equal(latest.status, 1);
  assert.match(latest.stderr, /no newer release that is not yanked/);
  const yanked = run("deprecate", index(release("0.2.0", true), release("0.1.1")), "cli", "0.1.1", reason, out);
  assert.equal(yanked.status, 1);
  const prerelease = run("deprecate", index(release("0.2.0-rc.1"), release("0.2.0")), "cli", "0.2.0", reason, out);
  assert.equal(prerelease.status, 1);
});

test("deprecate refuses an unknown version, an empty reason, a missing index and the wrong product", () => {
  const path = index(release("0.2.0"), release("0.1.0"));
  const out = join(work, "never.json");
  assert.match(run("deprecate", path, "cli", "0.0.9", reason, out).stderr, /not in the index/);
  assert.match(run("deprecate", path, "cli", "0.1.0", "   ", out).stderr, /reason is empty/);
  assert.match(run("deprecate", join(work, "missing.json"), "cli", "0.1.0", reason, out).stderr, /does not exist/);
  assert.match(run("deprecate", path, "desktop", "0.1.0", reason, out).stderr, /index of 'cli'/);
  assert.equal(run("deprecate", path, "cli", "0.1.0", reason).status, 1);
});

test("compare orders a pre-release before its release", () => {
  assert.equal(run("compare", "0.2.0-rc.1", "0.2.0").stdout.trim(), "-1");
  assert.equal(run("compare", "0.10.0", "0.9.9").stdout.trim(), "1");
});
