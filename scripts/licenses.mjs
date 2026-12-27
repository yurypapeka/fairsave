// Лицензии того, что входит в сборку: библиотеки Rust (cargo metadata) и npm (замыкание dependencies).
// Окно берёт их из virtual:licenses: список собирается при каждой сборке и не стареет.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = dirname(dirname(fileURLToPath(import.meta.url)));
const MODULE = "virtual:licenses";

const run = (cmd, args) => execFileSync(cmd, args, { encoding: "utf8", maxBuffer: 1 << 28 });

const MIT = (owner) => `MIT License

Copyright (c) ${owner}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
`;

const BSD3 = (owner) => `BSD 3-Clause License

Copyright (c) ${owner}

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
`;

/** Чужой код внутри пакета, о котором его лицензия молчит. */
const INSIDE = {
  // WebView2Loader вшивается в .exe статически, лицензия SDK — BSD
  "webview2-com-sys": [BSD3("Microsoft Corporation. All rights reserved.")],
};

/** Тексты лицензии из папки пакета. Предложен MIT на выбор — берём его: остальные тексты ни к чему не обязывают. */
function licenseFiles(dir, license, named) {
  // .spdx у Tauri — описание пакета, самой лицензии в нём нет
  const names = readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isFile() && /^(licen[cs]e|copying|unlicense|notice|copyright|patents)(?!.*\.spdx$)/i.test(e.name))
    .map((e) => e.name);
  if (named && existsSync(join(dir, named)) && !names.includes(named)) names.push(named);
  const mit = /\bMIT\b/.test(license) && !/\bAND\b/.test(license) && names.filter((n) => /mit/i.test(n));
  return (mit && mit.length ? mit : names.sort()).map((n) => readFileSync(join(dir, n), "utf8").trim() + "\n");
}

/** Пакет без текста лицензии: текст — по её названию, с именами авторов из описания пакета. */
function standardText({ name, license, authors }, all) {
  const owner = authors.map((a) => a.replace(/\s*<.*>/, "")).join(", ") || `the ${name} authors`;
  if (/\bMIT\b/.test(license)) return [MIT(owner)];
  if (/\bBSD-3-Clause\b/.test(license)) return [BSD3(owner)];
  // У MPL, BSL и Apache имён в тексте нет: он тот же, что у соседа под той же лицензией
  return all.find((l) => l.license === license && l.texts.length)?.texts ?? [];
}

/** Библиотеки Rust одной цели. По одной: названные вместе цели разных ОС роняют cargo metadata (1.98). */
function crates(target) {
  const manifest = join(ROOT, "src-tauri/Cargo.toml");
  const args = ["metadata", "--format-version=1", "--locked", "--manifest-path", manifest, "--filter-platform", target];
  const { packages, resolve } = JSON.parse(run("cargo", args));
  const byId = new Map(packages.map((p) => [p.id, p]));
  const nodes = new Map(resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set([resolve.root]);
  // Множество растёт по ходу обхода. Процедурные макросы и сборочные зависимости в приложение не попадают
  for (const id of seen) {
    for (const { pkg, dep_kinds } of nodes.get(id).deps) {
      const macro = byId.get(pkg).targets.some((t) => t.kind.includes("proc-macro"));
      if (!macro && dep_kinds.some((k) => k.kind === null)) seen.add(pkg);
    }
  }
  seen.delete(resolve.root);
  return { root: byId.get(resolve.root), libraries: [...seen].map((id) => byId.get(id)) };
}

function rustLibrary(p) {
  const license = (p.license ?? "").replaceAll("/", " OR ").replace(/\s+/g, " ");
  const texts = licenseFiles(dirname(p.manifest_path), license, p.license_file);
  const url = `https://crates.io/crates/${p.name}/${p.version}`;
  return { name: p.name, version: p.version, license, url, authors: p.authors, texts };
}

function npm() {
  const found = new Map();
  const visit = (dir, manifest) => {
    const peers = Object.keys(manifest.peerDependencies ?? {}).filter(
      (n) => !manifest.peerDependenciesMeta?.[n]?.optional,
    );
    for (const name of [...Object.keys(manifest.dependencies ?? {}), ...peers]) {
      let at = dir;
      while (!existsSync(join(at, "node_modules", name)) && at !== dirname(at)) at = dirname(at);
      const real = realpathSync(join(at, "node_modules", name));
      if (found.has(real)) continue;
      const pkg = JSON.parse(readFileSync(join(real, "package.json"), "utf8"));
      const license = (pkg.license ?? "").replace(/^\((.*)\)$/, "$1");
      const authors = [pkg.authors ?? pkg.author ?? []].flat().map((a) => a.name ?? a);
      const url = `https://www.npmjs.com/package/${name}/v/${pkg.version}`;
      const texts = licenseFiles(real, license);
      found.set(real, { name, version: pkg.version, license, url, authors, texts });
      visit(real, pkg);
    }
  };
  visit(ROOT, JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8")));
  return [...found.values()];
}

/** Стандартная библиотека Rust вшивается в каждый бинарник, а в cargo metadata её нет. */
function rustStd(version) {
  return {
    name: "Rust standard library",
    version,
    license: "MIT OR Apache-2.0",
    url: `https://github.com/rust-lang/rust/tree/${version}`,
    authors: [],
    texts: [MIT("The Rust Project Developers (see https://thanks.rust-lang.org)")],
  };
}

/** `universal-apple-darwin` — выдумка Tauri: для cargo это две цели. */
export function cargoTargets(triple) {
  return triple === "universal-apple-darwin" ? ["aarch64-apple-darwin", "x86_64-apple-darwin"] : [triple];
}

/** Одинаковые тексты лежат один раз: libraries[].texts — их номера. */
export function collect(targets) {
  const rustc = run("rustc", ["-vV"]);
  const field = (name) => rustc.match(new RegExp(`^${name}: (.+)$`, "m"))[1];
  const builds = (targets ?? [field("host")]).map(crates);
  const { root } = builds[0];
  const rust = new Map(builds.flatMap((b) => b.libraries).map((p) => [p.id, p]));
  const all = [...[...rust.values()].map(rustLibrary), ...npm(), rustStd(field("release"))];
  const texts = new Map();
  const libraries = all
    .map((lib) => {
      const own = lib.texts.length ? lib.texts : standardText(lib, all);
      const ids = [...own, ...(INSIDE[lib.name] ?? [])].map((t) => texts.get(t) ?? texts.set(t, texts.size).get(t));
      return { name: lib.name, version: lib.version, license: lib.license, url: lib.url, texts: ids };
    })
    .sort((a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version, "en"));
  const app = { license: root.license, url: root.repository, text: readFileSync(join(ROOT, "LICENSE"), "utf8") };
  return { app, libraries, texts: [...texts.keys()] };
}

export function licenses() {
  return {
    name: "fairsave-licenses",
    resolveId: (id) => (id === MODULE ? `\0${MODULE}` : null),
    load(id) {
      if (id !== `\0${MODULE}`) return null;
      const triple = process.env.TAURI_ENV_TARGET_TRIPLE;
      const json = JSON.stringify(collect(triple && cargoTargets(triple)));
      return `export default JSON.parse(${JSON.stringify(json)})`;
    },
  };
}
