// Collects the licenses of everything that ships inside BeSide: the Rust crates the app links
// (normal and build dependencies, all platforms) and the npm packages of the frontend bundle
// (no dev dependencies). Writes src/generated/licenses.json for the "About" dialog.
// Runs before every `npm run build`; run it by hand with `node scripts/licenses.mjs`.

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

function rustCrates() {
  const out = execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
    cwd: join(root, "src-tauri"),
    maxBuffer: 256 * 1024 * 1024,
    encoding: "utf8",
    shell: process.platform === "win32",
  });
  const meta = JSON.parse(out);
  const byId = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const rootId = meta.resolve.root;
  // Walk from the app over normal and build edges only (dev dependencies do not ship).
  const seen = new Set();
  const stack = [rootId];
  while (stack.length) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const dep of nodes.get(id)?.deps ?? []) {
      if (dep.dep_kinds.some((k) => k.kind !== "dev")) stack.push(dep.pkg);
    }
  }
  seen.delete(rootId);
  return [...seen]
    .map((id) => byId.get(id))
    .map((p) => ({ name: p.name, version: p.version, license: p.license ?? p.license_file ?? "?", url: p.repository ?? p.homepage ?? "" }));
}

function npmPackages() {
  const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  return Object.entries(lock.packages)
    .filter(([path, p]) => path.startsWith("node_modules/") && !p.dev)
    .map(([path, p]) => ({
      name: path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length),
      version: p.version,
      license: p.license ?? "?",
      url: "",
    }));
}

const sort = (list) => {
  const unique = new Map(list.map((x) => [`${x.name}@${x.version}`, x]));
  return [...unique.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
};

const result = { rust: sort(rustCrates()), npm: sort(npmPackages()) };
const target = join(root, "src", "generated", "licenses.json");
mkdirSync(dirname(target), { recursive: true });
writeFileSync(target, JSON.stringify(result, null, 1) + "\n");
console.log(`licenses: ${result.rust.length} crates, ${result.npm.length} npm packages`);
