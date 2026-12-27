// Подпись настоящая, сделана `tauri signer sign` разовым ключом: файл «hello\n» с именем установщика, версия 0.1.0.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { checkSignature, latestJson } from "./latest-json.mjs";

const good = {
  pubkey:
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEQ4MzcwOEFDMjBEQTcwQkIKUldTN2NOb2dyQWczMkVFcnhTRVNXMjYzQit5M2VCTHc5TS9xQVpSVkl6UDUrcU5ERFNZZlZJVlUK",
  signature:
    "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTN2NOb2dyQWczMkZyOWYrQzZUM0d3aFFZUW5iSHByYTBrK1FUYk84TEs5NFpOVkZxOWdxN0xJUjB0T3JYL3phYXQ0NDRoSUxBKy9WWS9DMnFaR1c1RWV6b0JuZFh3ZEFvPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4MzI4MTA4CWZpbGU6RmFpclNhdmVfMC4xLjBfeDY0LXNldHVwLmV4ZQl2ZXJzaW9uOjAuMS4wCmJlMmlYOUZ2WXM2QXJrUnpyUEp3MmFQcWFkcUUvR2g2YUd2OTAzQ2FXaUQ2SHhWZDRTcFpMYWRDdXYwdTl3TjZEb2NCZDFob0pqYVRWSUI4dCtzWUJBPT0K",
  data: Buffer.from("hello\n"),
  name: "FairSave_0.1.0_x64-setup.exe",
  version: "0.1.0",
};

/** Подпись с переписанным комментарием: версия или имя, которых не подписывали. */
const reworded = (from, to) =>
  Buffer.from(Buffer.from(good.signature, "base64").toString().replace(from, to)).toString("base64");

describe("подпись обновления", () => {
  it("своя — принята", () => {
    expect(() => checkSignature(good)).not.toThrow();
  });

  it.each([
    ["другой файл", { data: Buffer.from("hellO\n") }, "the file is not what was signed"],
    ["архив под чужим именем", { name: "FairSave_0.1.0_arm64-setup.exe" }, "file:FairSave_0.1.0_arm64-setup.exe"],
    ["старая сборка под новым номером", { version: "0.2.0" }, "version:0.2.0"],
    [
      "номер версии переписан в самой подписи",
      { version: "0.2.0", signature: reworded("version:0.1.0", "version:0.2.0") },
      "the trusted comment is not what was signed",
    ],
    [
      "чужой ключ",
      { pubkey: Buffer.from(`x\n${Buffer.alloc(42, 7).toString("base64")}\n`).toString("base64") },
      "signed with another key",
    ],
  ])("%s — отказ", (_, change, reason) => {
    expect(() => checkSignature({ ...good, ...change })).toThrow(reason);
  });

  it("нет архива одной из систем — нет и выпуска", () => {
    const dir = mkdtempSync(join(tmpdir(), "fairsave-latest-"));
    try {
      writeFileSync(join(dir, good.name), good.data);
      writeFileSync(join(dir, `${good.name}.sig`), good.signature);
      const updater = { pubkey: good.pubkey, endpoints: ["https://x/releases/latest/download/latest.json"] };
      expect(() => latestJson(dir, "0.1.0", updater)).toThrow("FairSave_0.1.0_universal.app.tar.gz");
    } finally {
      rmSync(dir, { recursive: true });
    }
  });
});
