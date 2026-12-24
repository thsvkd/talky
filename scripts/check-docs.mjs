// Validate repository-relative paths (including case) even on Windows.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { posix } from "node:path";

const files = new Set(
  execFileSync("git", ["ls-files", "-z"], { encoding: "utf8" }).split("\0").filter(Boolean),
);
let links = 0;
let examples = 0;
for (const file of files) {
  if (!file.endsWith(".md")) continue;
  const source = readFileSync(file, "utf8");
  for (const [, json] of source.matchAll(/^\x60{3}json\r?\n([\s\S]*?)^\x60{3}/gm)) {
    JSON.parse(json);
    examples++;
  }
  const prose = source.replace(/^\x60{3}[^\n]*\n[\s\S]*?^\x60{3}/gm, "");
  for (const match of prose.matchAll(/\]\(([^)\s]+)\)|(?:href|src)="([^"]+)"/g)) {
    const url = match[1] ?? match[2];
    if (/^(https?:|mailto:|#)/.test(url)) continue;
    const path = posix.join(posix.dirname(file), decodeURIComponent(url.split("#")[0]));
    if (!files.has(path)) throw new Error(file + " links to missing file " + path);
    links++;
  }
}
console.log("Verified %d relative links and %d JSON examples.", links, examples);
