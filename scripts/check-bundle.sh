#!/usr/bin/env bash
# Fails when the initial interface bundle is 1,500,000 bytes or more (spec §2, §9).
# Counts what index.html loads up front: the entry script, the chunks Vite
# preloads for its static imports, and stylesheets. Lazy chunks are not counted.
# Usage: scripts/check-bundle.sh [dist-dir]   (default: dist)
set -euo pipefail

dist="${1:-dist}"

node - "$dist" <<'JS'
const fs = require("node:fs");
const path = require("node:path");

const LIMIT = 1_500_000;
const dist = process.argv[2];
const indexPath = path.join(dist, "index.html");
if (!fs.existsSync(indexPath)) {
  console.error(`check-bundle: ${indexPath} not found; run vite build first`);
  process.exit(1);
}

const html = fs.readFileSync(indexPath, "utf8");
const files = new Set();
for (const tag of html.match(/<(script|link)\b[^>]*>/g) ?? []) {
  const isScript = tag.startsWith("<script");
  const rel = /\brel="([^"]*)"/.exec(tag)?.[1];
  if (!isScript && rel !== "stylesheet" && rel !== "modulepreload") continue;
  const url = /\b(?:src|href)="([^"]+)"/.exec(tag)?.[1];
  if (url && !/^[a-z]+:/i.test(url)) files.add(url.replace(/^\.?\//, ""));
}

let total = 0;
for (const file of files) {
  const size = fs.statSync(path.join(dist, file)).size;
  console.log(`${String(size).padStart(10)}  ${file}`);
  total += size;
}

if (total >= LIMIT) {
  console.error(`check-bundle: initial bundle is ${total} bytes; limit is under ${LIMIT}`);
  process.exit(1);
}
console.log(`check-bundle: initial bundle ${total} bytes (limit under ${LIMIT})`);
JS
