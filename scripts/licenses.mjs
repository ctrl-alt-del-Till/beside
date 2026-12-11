// Collects the licenses of everything that ships inside BeSide: the Rust crates the app links
// (normal and build dependencies, all platforms) and the npm packages of the frontend bundle
// (no dev dependencies). Writes
//   src/generated/licenses.json        names, versions and license ids (for the "About" dialog)
//   public/third-party-licenses.txt    the full license texts, as MIT/Apache/BSD require when
//                                      the program is passed on (loaded by the "About" dialog)
// Runs before every `npm run build`; run it by hand with `node scripts/licenses.mjs`.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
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
    .map((p) => ({ name: p.name, version: p.version, license: p.license ?? p.license_file ?? "?", url: p.repository ?? p.homepage ?? "", dir: dirname(p.manifest_path) }));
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
      dir: join(root, path),
    }));
}

const sort = (list) => {
  const unique = new Map(list.map((x) => [`${x.name}@${x.version}`, x]));
  return [...unique.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
};

const LICENSE_FILE = /^(licen[cs]e|copying|notice|unlicense|copyright)([-._].*)?$/i;

/** License files in a package's folder (LICENSE, LICENSE-MIT, COPYING, NOTICE …). */
function licenseFiles(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isFile() && LICENSE_FILE.test(e.name) && !/\.(rs|js|ts|json|toml|html)$/i.test(e.name))
    .map((e) => ({ name: e.name, text: readFileSync(join(dir, e.name), "utf8").replace(/\r\n/g, "\n").trim() }))
    .sort((a, b) => a.name.localeCompare(b.name));
}

const rust = sort(rustCrates());
const npm = sort(npmPackages());
const strip = (list) => list.map(({ dir: _dir, ...rest }) => rest);
const result = { rust: strip(rust), npm: strip(npm) };
const target = join(root, "src", "generated", "licenses.json");
mkdirSync(dirname(target), { recursive: true });
writeFileSync(target, JSON.stringify(result, null, 1) + "\n");

// Full texts, each distinct text once with the packages that use it.
const byText = new Map();
const withoutFile = [];
for (const p of [...rust.map((x) => ({ ...x, kind: "Rust" })), ...npm.map((x) => ({ ...x, kind: "npm" }))]) {
  const files = licenseFiles(p.dir);
  if (!files.length) {
    withoutFile.push(p);
    continue;
  }
  for (const f of files) {
    const entry = byText.get(f.text) ?? { file: f.name, users: [] };
    entry.users.push(`${p.name} ${p.version} (${p.kind}, ${p.license})`);
    byText.set(f.text, entry);
  }
}
const rule = "=".repeat(78);
let out = `BeSide includes the following third-party software. Their licenses are reproduced below.\n` +
  `The Rust standard library is included under the MIT or Apache-2.0 license (see the texts below).\n\n`;
for (const [text, { file, users }] of byText) {
  out += `${rule}\n${file} — used by:\n  ${users.join("\n  ")}\n${rule}\n\n${text}\n\n`;
}
if (withoutFile.length) {
  out += `${rule}\nThese packages ship no license file; the standard text of the named license applies\n` +
    `(https://spdx.org/licenses/), as reproduced above for the same license:\n  ` +
    withoutFile.map((p) => `${p.name} ${p.version} (${p.kind}, ${p.license})`).join("\n  ") + `\n${rule}\n`;
}
const textTarget = join(root, "public", "third-party-licenses.txt");
mkdirSync(dirname(textTarget), { recursive: true });
writeFileSync(textTarget, out);
console.log(`licenses: ${rust.length} crates, ${npm.length} npm packages, ${byText.size} distinct texts, ${withoutFile.length} without a file`);
