// latest.json — откуда приложение берёт обновление: архив и подпись для каждой системы.
// node scripts/latest-json.mjs <каталог с архивами и .sig> <версия>
//
// Подписи сверяются с ключом из tauri.conf.json, как это сделает само приложение (selfupdate.rs): выпуск, который
// оно отвергнет, наружу не выйдет.
import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = dirname(dirname(fileURLToPath(import.meta.url)));

/** На macOS архив один на оба процессора */
const PLATFORMS = {
  "darwin-aarch64": "universal.app.tar.gz",
  "darwin-x86_64": "universal.app.tar.gz",
  "windows-x86_64": "x64-setup.exe",
  "windows-aarch64": "arm64-setup.exe",
};

const text = (base64) => Buffer.from(base64, "base64").toString("utf8").split("\n");
const bytes = (base64) => Buffer.from(base64, "base64");
const SPKI_ED25519 = Buffer.from("302a300506032b6570032100", "hex");

/** Подпись minisign верна и сделана для этого файла и этой версии; иначе — исключение. */
export function checkSignature({ pubkey, signature, data, name, version }) {
  const key = bytes(text(pubkey)[1]);
  const [, box, comment, global] = text(signature);
  const signed = bytes(box);
  if (signed.toString("latin1", 0, 2) !== "ED") throw new Error(`${name}: not a prehashed minisign signature`);
  if (!signed.subarray(2, 10).equals(key.subarray(2, 10))) throw new Error(`${name}: signed with another key`);
  const publicKey = createPublicKey({
    key: Buffer.concat([SPKI_ED25519, key.subarray(10)]),
    format: "der",
    type: "spki",
  });
  const sig = signed.subarray(10);
  const trusted = comment.replace("trusted comment: ", "");
  const hash = createHash("blake2b512").update(data).digest();
  if (!verify(null, hash, publicKey, sig)) throw new Error(`${name}: the file is not what was signed`);
  if (!verify(null, Buffer.concat([sig, Buffer.from(trusted)]), publicKey, bytes(global))) {
    throw new Error(`${name}: the trusted comment is not what was signed`);
  }
  const fields = trusted.split("\t");
  for (const field of [`file:${name}`, `version:${version}`]) {
    if (!fields.includes(field)) throw new Error(`${name}: "${field}" is not in the signature (${fields.join(", ")})`);
  }
}

export function latestJson(dir, version, { pubkey, endpoints }) {
  const base = endpoints[0].replace("/latest/download/latest.json", `/download/v${version}`);
  const entry = (suffix) => {
    const name = `FairSave_${version}_${suffix}`;
    const signature = readFileSync(join(dir, `${name}.sig`), "utf8").trim();
    checkSignature({ pubkey, signature, data: readFileSync(join(dir, name)), name, version });
    return { url: `${base}/${name}`, signature };
  };
  return { version, platforms: Object.fromEntries(Object.entries(PLATFORMS).map(([k, suffix]) => [k, entry(suffix)])) };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [dir, version] = process.argv.slice(2);
  const { updater } = JSON.parse(readFileSync(join(ROOT, "src-tauri/tauri.conf.json"), "utf8")).plugins;
  const json = `${JSON.stringify(latestJson(dir, version, updater), null, 2)}\n`;
  writeFileSync(join(dir, "latest.json"), json);
  process.stdout.write(json);
}
