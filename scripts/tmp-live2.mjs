// Временный: живая проверка на Windows, часть 2. В main не попадёт.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { copyFileSync, createReadStream, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";

const live = resolve("live");
const shots = resolve("shots");
const root = existsSync("D:\\") ? "D:\\t" : "C:\\t";
mkdirSync(shots, { recursive: true });
mkdirSync(root, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const log = (...a) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}]`, ...a);
const ps = (script) => {
  const r = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  if (r.stderr?.trim()) console.log(`      ps: ${r.stderr.trim().split(/\r?\n/)[0]}`);
  return r.stdout?.trim();
};
const shot = (name) =>
  ps(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $i.Save('${join(shots, `${name}.png`)}')`);
const keys = (k) => ps(`Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('${k}')`);
const user32 = `Add-Type -Namespace W -Name U -MemberDefinition '
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr i);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  public struct R { public int L, T, Right, B; }'
  $h = (Get-Process fairsave | Where-Object { $_.MainWindowHandle -ne 0 }).MainWindowHandle
  $r = New-Object W.U+R; [void][W.U]::GetWindowRect($h, [ref]$r)
`;
/** Щелчок в точке окна: x и y — от левого верхнего угла рамки */
const click = (x, y, right = false) =>
  ps(`${user32}
    [void][W.U]::SetCursorPos($r.L + ${x}, $r.T + ${y})
    [W.U]::mouse_event(${right ? 8 : 2}, 0, 0, 0, [UIntPtr]::Zero); [W.U]::mouse_event(${right ? 16 : 4}, 0, 0, 0, [UIntPtr]::Zero)`);

const www = join(root, "www");
const setups = readdirSync(live).filter((n) => n.endsWith("-setup.exe"));
const [one, two] = ["0.1.0", "0.2.0"].map((v) => setups.find((n) => n.includes(v)));
mkdirSync(www, { recursive: true });
copyFileSync(join(live, two), join(www, "setup.exe"));
const sig = readFileSync(join(live, `${two}.sig`), "utf8").trim();
const arch = process.arch === "arm64" ? "windows-aarch64" : "windows-x86_64";
writeFileSync(join(www, "latest.json"), JSON.stringify({ version: "0.2.0", platforms: { [arch]: { url: "http://127.0.0.1:8123/setup.exe", signature: sig } } }));
let serving = false;
createServer((req, res) => {
  if (!serving) return res.writeHead(404).end();
  log(`HTTP ${req.method} ${req.url}`);
  const f = join(www, req.url.endsWith("latest.json") ? "latest.json" : "setup.exe");
  res.setHeader("content-length", statSync(f).size);
  createReadStream(f).pipe(res);
}).listen(8123, "127.0.0.1");

const exe = join(process.env.LOCALAPPDATA, "FairSave QA", "fairsave.exe");
const version = () => ps(`(Get-Item '${exe}').VersionInfo.ProductVersion`);
const running = () => ps(`Get-Process | Where-Object { $_.Name -match '^(yt-dlp|ffmpeg|ffprobe|deno|fairsave)' } | ForEach-Object { "$($_.Name)#$($_.Id)" }`)?.replace(/\r?\n/g, " ") || "нет";
const install = () => {
  rmSync(join(root, "fs/data/app-update.json"), { force: true });
  execFileSync(join(live, one), ["/S"]);
  log(`поставлена ${version()}`);
};
const start = (script) => {
  const env = { ...process.env, FAIRSAVE_DATA_DIR: join(root, "fs"), RUST_BACKTRACE: "1", FAIRSAVE_E2E: JSON.stringify(script) };
  const child = spawn(exe, [], { env, stdio: ["ignore", "pipe", "pipe"] });
  const app = { child, text: "", exited: false };
  for (const s of [child.stdout, child.stderr]) s.on("data", (d) => (app.text += d));
  child.on("exit", (code) => ((app.exited = true), log(`процесс ${child.pid} вышел, код ${code}`)));
  app.until = async (what, ms) => {
    const end = Date.now() + ms;
    const ok = () => (typeof what === "string" ? app.text.includes(what) : what(app));
    while (Date.now() < end && !ok()) await sleep(200);
    return ok();
  };
  app.show = (n) => console.log(app.text.trim().split(/\r?\n/).slice(-n).map((l) => `      ${l.slice(0, 300)}`).join("\n"));
  return app;
};
const close = () => ps(`(Get-Process fairsave | Where-Object { $_.MainWindowHandle -ne 0 }).CloseMainWindow()`);
const DASH = "https://dash.akamaized.net/akamai/bbb_30fps/bbb_30fps.mpd";

// 1. значок в панели задач: когда появляется после установки
install();
const outDir = join(root, "win-out");
mkdirSync(outDir, { recursive: true });
let app = start({ then: ["settle", "licenses"] });
const shown = Date.now();
log(`инструменты: ${await app.until('"step":"settle"', 240_000)}`);
for (const s of [5, 15, 30, 60, 90]) {
  await sleep(Math.max(0, shown + s * 1000 - Date.now()));
  shot(`icon-${s}`);
}
log(`ICON_SMALL2/BIG/SMALL: ${ps(`${user32} "$([W.U]::SendMessage($h, 0x7F, [IntPtr]2, [IntPtr]0)) $([W.U]::SendMessage($h, 0x7F, [IntPtr]1, [IntPtr]0)) $([W.U]::SendMessage($h, 0x7F, [IntPtr]0, [IntPtr]0))"`)}`);
// Настройки и «О программе»: шестерёнка в правом верхнем углу
click(414, 317);
await sleep(1500);
shot("settings");
keys("{ESC}");
await sleep(800);
// Правый щелчок: по пустому месту и по полю
click(224, 560, true);
await sleep(1000);
shot("menu-page");
keys("{ESC}");
click(150, 317, true);
await sleep(1000);
shot("menu-field");
keys("{ESC}");
close();
log(`вышло без вопроса: ${await app.until((a) => a.exited, 10_000)}`);

// 2. скачивание: сон, клавиши браузера, правый щелчок
app = start({ url: DASH, download: true, outDir });
log(`пошло: ${await app.until('"to":"downloading"', 90_000)}`);
await sleep(1500);
log(`powercfg:\n${ps("powercfg /requests").split(/\r?\n/).slice(0, 12).map((l) => `      ${l}`).join("\n")}`);
const before = app.text.length;
for (const k of ["{F5}", "^r", "^+r", "{BROWSER_REFRESH}", "^p", "^f", "{F12}", "^+i"]) {
  if (!k.startsWith("{BROWSER")) keys(k);
  await sleep(300);
}
await sleep(1000);
shot("after-keys");
const after = app.text.slice(before);
log(`после F5, Ctrl+R, Ctrl+Shift+R, Ctrl+P, Ctrl+F, F12, Ctrl+Shift+I: скачивание идёт — ${/"to":"downloading"/.test(after) && !/"from":"idle"|"e2e":"start"/.test(after)}`);
click(224, 330, true);
await sleep(1000);
shot("menu-downloading");
keys("{ESC}");
// Alt+F4 — та же красная кнопка
keys("%{F4}");
await sleep(1500);
shot("alt-f4");
keys("{ESC}");
await sleep(500);
log(`живо: ${!app.exited}; ждём файл`);
log(`готово: ${await app.until('"to":"done"', 180_000)}`);
await sleep(1200);
shot("done");
log(`файлы: ${readdirSync(outDir).map((f) => `${f} (${statSync(join(outDir, f)).size})`).join("; ")}`);
log(`powercfg после задания:\n${ps("powercfg /requests").split(/\r?\n/).slice(0, 5).map((l) => `      ${l}`).join("\n")}`);
close();
log(`вышло без вопроса: ${await app.until((a) => a.exited, 10_000)}; процессы: ${running()}`);

// 3. «Перезапустить»
serving = true;
install();
app = start({ then: ["app_check", "app_restart"] });
log(`старая вышла: ${await app.until((a) => a.exited, 60_000)}`);
app.show(3);
for (let i = 0; i < 60 && version() !== "0.2.0"; i++) await sleep(500);
await sleep(6000);
log(`версия: ${version()}; процессы: ${running()}`);
shot("after-restart");
close();
await sleep(2500);
log(`процессы после выхода: ${running()}`);
log(`данные: ${readdirSync(join(root, "fs/data")).join(" ")}`);
process.exit(0);
