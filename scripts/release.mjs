#!/usr/bin/env node
/**
 * Release build with automatic versioning.
 *
 *   pnpm release                 bump the patch number, then build   (0.0.1 → 0.0.2)
 *   pnpm release --bump minor    bump minor instead                  (0.0.2 → 0.1.0)
 *   pnpm release --bump major                                        (0.1.0 → 1.0.0)
 *   pnpm release --set 0.3.0     name an exact version, then build (no bump)
 *   pnpm release --no-bump       rebuild the current version
 *   pnpm release --no-build      only update the version files
 *   pnpm release --dry-run       show what would happen
 *
 * `VERSION` (repo root) is the single source of truth. A successful build
 * writes the new number into src-tauri/Cargo.toml and
 * src-tauri/tauri.conf.json (the app shows it on the General page), builds
 * the optimized binary without bundling, and copies it to
 * releases/prism-<version> (plus a prism-latest symlink and a builds.log
 * line). If the build fails, every file is restored and VERSION is not
 * advanced, so a failed build never burns a number.
 */
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, appendFileSync, rmSync, symlinkSync, statSync, writeFileSync, chmodSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const p = (...a) => join(root, ...a);

const args = process.argv.slice(2);
const flag = (name) => args.includes(name);
const value = (name) => {
  const i = args.indexOf(name);
  return i === -1 ? null : args[i + 1];
};

const SEMVER = /^\d+\.\d+\.\d+$/;
function bump(v, kind) {
  const [maj, min, pat] = v.split(".").map(Number);
  if (kind === "major") return `${maj + 1}.0.0`;
  if (kind === "minor") return `${maj}.${min + 1}.0`;
  return `${maj}.${min}.${pat + 1}`;
}

const current = readFileSync(p("VERSION"), "utf8").trim();
if (!SEMVER.test(current)) fail(`VERSION contains "${current}", expected MAJOR.MINOR.PATCH`);

let next;
if (value("--set")) {
  next = value("--set");
  if (!SEMVER.test(next)) fail(`--set needs MAJOR.MINOR.PATCH, got "${next}"`);
} else if (flag("--no-bump")) {
  next = current;
} else {
  const kind = value("--bump") ?? "patch";
  if (!["patch", "minor", "major"].includes(kind)) fail(`--bump must be patch, minor or major`);
  next = bump(current, kind);
}

// package.json's version is deliberately NOT touched: pnpm records it in
// node_modules/.pnpm-workspace-state-v1.json and treats a change as a stale
// install (it then tries to purge node_modules). Tauri reads the version
// from tauri.conf.json and Cargo.toml, so nothing needs it there.
const targets = [
  { file: p("src-tauri", "tauri.conf.json"), re: /("version"\s*:\s*")[^"]+(")/ },
  // Only the [package] version: first `version = "..."` line in Cargo.toml.
  { file: p("src-tauri", "Cargo.toml"), re: /^(version\s*=\s*")[^"]+(")/m },
];

console.log(`prism ${current} -> ${next}${flag("--no-build") ? " (version files only)" : ""}`);
if (flag("--dry-run")) {
  for (const t of targets) console.log(`  would update ${t.file.replace(root + "/", "")}`);
  if (!flag("--no-build")) console.log("  would run: pnpm tauri build --no-bundle");
  process.exit(0);
}

// Snapshot so a failed build leaves the tree exactly as it was.
const backups = targets.map((t) => ({ ...t, original: readFileSync(t.file, "utf8") }));
const lockFile = p("src-tauri", "Cargo.lock");
const lockOriginal = existsSync(lockFile) ? readFileSync(lockFile, "utf8") : null;

function setVersions(v) {
  for (const t of backups) {
    if (!t.re.test(t.original)) fail(`could not find a version field in ${t.file}`);
    writeFileSync(t.file, t.original.replace(t.re, `$1${v}$2`));
  }
}
function restore() {
  for (const t of backups) writeFileSync(t.file, t.original);
  if (lockOriginal !== null) writeFileSync(lockFile, lockOriginal);
}
function fail(msg) {
  console.error(`error: ${msg}`);
  process.exit(1);
}

// CHANGELOG.md: move what was written under "## Unreleased" under a heading for this version. Run only after
// the build succeeded, so a failed build never stamps a version that was not made. A rebuild of the current
// version (--no-bump) leaves the file alone.
function stampChangelog(v) {
  const file = p("CHANGELOG.md");
  if (v === current || !existsSync(file)) return;
  const text = readFileSync(file, "utf8");
  const m = text.match(/^## Unreleased[ \t]*\n([\s\S]*?)(?=^## )/m);
  if (!m || !m[1].trim()) {
    console.warn(`warning: CHANGELOG.md has no entries under "## Unreleased" for ${v}`);
    return;
  }
  const date = new Date().toISOString().slice(0, 10);
  writeFileSync(file, text.replace(m[0], `## Unreleased\n\n## ${v} (${date})\n${m[1]}`));
  console.log(`CHANGELOG.md: Unreleased -> ${v}`);
}

setVersions(next);
if (flag("--no-build")) {
  writeFileSync(p("VERSION"), next + "\n");
  stampChangelog(next);
  console.log("version files updated.");
  process.exit(0);
}

console.log("building (optimized, no bundle) — this takes a few minutes the first time…");
const t0 = Date.now();
const build = spawnSync("pnpm", ["tauri", "build", "--no-bundle"], { cwd: root, stdio: "inherit" });
if (build.status !== 0) {
  restore();
  fail(`build failed (exit ${build.status}); version files restored, VERSION still ${current}`);
}

const bin = p("src-tauri", "target", "release", "prism");
if (!existsSync(bin)) {
  restore();
  fail(`build reported success but ${bin} is missing`);
}

writeFileSync(p("VERSION"), next + "\n");
stampChangelog(next);

const outDir = p("releases");
mkdirSync(outDir, { recursive: true });
const out = join(outDir, `prism-${next}`);
copyFileSync(bin, out);
chmodSync(out, 0o755);
const latest = join(outDir, "prism-latest");
rmSync(latest, { force: true });
symlinkSync(`prism-${next}`, latest);

const git = (a) => {
  try {
    return execFileSync("git", a, { cwd: root, encoding: "utf8" }).trim();
  } catch {
    return "";
  }
};
const hash = git(["rev-parse", "--short", "HEAD"]) || "nogit";
const dirty = git(["status", "--porcelain"]) ? "+dirty" : "";
const mb = (statSync(out).size / 1024 / 1024).toFixed(1);
const secs = Math.round((Date.now() - t0) / 1000);
appendFileSync(
  join(outDir, "builds.log"),
  `${new Date().toISOString()}  v${next}  ${hash}${dirty}  ${mb} MB  ${secs}s\n`,
);

console.log(`\nbuilt prism ${next} (${mb} MB, ${secs}s)`);
console.log(`  ${out.replace(root + "/", "")}`);
console.log(`  releases/prism-latest -> prism-${next}`);
console.log(`\nrun it:  ./releases/prism-latest`);
