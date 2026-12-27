// Временный: живая проверка на Windows, часть 3 — как человек: Ctrl+V, папка, «Скачать», «Показать в проводнике».
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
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
  const r = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8", timeout: 25_000 });
  if (r.error) log(`ps: ${r.error.message}`);
  if (r.stderr?.trim()) console.log(`      ps: ${r.stderr.trim().split(/\r?\n/)[0]}`);
  return r.stdout?.trim();
};
const shot = (name) =>
  ps(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $i.Save('${join(shots, `${name}.png`)}')`);
const keys = (k) =>
  ps(`Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('${k}')`);
const user32 = `Add-Type -Namespace W -Name U -MemberDefinition '
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr i);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  public struct R { public int L, T, Right, B; }'
  $h = (Get-Process fairsave | Where-Object { $_.MainWindowHandle -ne 0 }).MainWindowHandle
  $r = New-Object W.U+R; [void][W.U]::GetWindowRect($h, [ref]$r)
`;
/** Щелчок в точке окна: x и y — от левого верхнего угла рамки */
const click = (x, y, { right = false, times = 1 } = {}) =>
  ps(`${user32}
    [void][W.U]::SetCursorPos($r.L + ${x}, $r.T + ${y})
    1..${times} | ForEach-Object { [W.U]::mouse_event(${right ? 8 : 2}, 0, 0, 0, [UIntPtr]::Zero); [W.U]::mouse_event(${right ? 16 : 4}, 0, 0, 0, [UIntPtr]::Zero) }`);

log(
  `окна: ${ps(`Get-Process | Where-Object { $_.MainWindowTitle -or $_.Name -match 'OOBE|CloudExp|WWAHost' } | ForEach-Object { "$($_.Name)[$($_.MainWindowTitle)]" }`)?.replace(/\r?\n/g, " · ")}`,
);
shot("desk");
// Экран «Choose privacy settings» закрывает рабочий стол раннера ARM и забирает клавиши
ps("Stop-Process -Force -ErrorAction SilentlyContinue -Name WWAHost, CloudExperienceHostBroker, UserOOBEBroker");
await sleep(1500);
shot("desk-after");

const exe = join(process.env.LOCALAPPDATA, "FairSave QA", "fairsave.exe");
// «Готово» с галочкой «Запустить»: приложение запускает сам установщик
execFileSync(
  join(
    live,
    readdirSync(live).find((n) => n.endsWith("-setup.exe") && n.includes("0.1.0")),
  ),
  ["/P", "/R"],
);
await sleep(6000);
shot("icon-first");
ps("Get-Process fairsave | Stop-Process -Force");
await sleep(1500);
const env = {
  ...process.env,
  FAIRSAVE_DATA_DIR: join(root, "fs"),
  RUST_BACKTRACE: "1",
  FAIRSAVE_E2E: JSON.stringify({ then: ["settle", "wait:150000"] }),
};
const child = spawn(exe, [], { env, stdio: ["ignore", "pipe", "pipe"] });
let text = "";
let exited = false;
for (const s of [child.stdout, child.stderr]) s.on("data", (d) => (text += d));
child.on("exit", (code) => ((exited = true), log(`процесс вышел, код ${code}`)));
const until = async (what, ms) => {
  const end = Date.now() + ms;
  while (Date.now() < end && !text.includes(what)) await sleep(200);
  return text.includes(what);
};
log(`инструменты: ${await until('"step":"settle"', 240_000)}`);

ps(`Set-Clipboard "https://test-videos.co.uk/vids/bigbuckbunny/mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4"`);
click(224, 560);
keys("^v");
log(`Ctrl+V мимо поля: форма ${await until('"to":"ready"', 60_000)}`);
await sleep(1200);
shot("ready");
// Правый щелчок по полю со ссылкой
click(150, 64, { right: true });
await sleep(1200);
shot("menu-field");
keys("{ESC}");
await sleep(300);
// Выделенное слово названия и меню у него
click(60, 108, { times: 2 });
await sleep(500);
click(60, 108, { right: true });
await sleep(1200);
shot("menu-selection");
keys("{ESC}");
// Папка справа в тандеме
click(419, 594);
await sleep(3000);
shot("folder");
keys("{ESC}");
await sleep(800);
click(200, 594);
log(`«Скачать»: готово ${await until('"to":"done"', 90_000)}`);
await sleep(1000);
shot("done");
for (const dir of [join(homedir(), "Downloads")])
  log(
    `${dir}: ${
      existsSync(dir)
        ? readdirSync(dir)
            .map((f) => `${f} (${statSync(join(dir, f)).size})`)
            .join("; ")
        : "нет папки"
    }`,
  );
click(234, 301);
await sleep(6000);
shot("explorer");
log(
  `Проводник: ${ps("(New-Object -ComObject Shell.Application).Windows() | ForEach-Object { $_.LocationURL + ' | ' + (($_.Document.SelectedItems() | ForEach-Object { $_.Name }) -join ',') }")}`,
);
console.log(
  text
    .split(/\r?\n/)
    .filter((l) => l.includes("tmp-menu") || /panick|error/i.test(l))
    .map((l) => `      ${l.slice(0, 200)}`)
    .join("\n"),
);
ps(`${user32} [void][W.U]::SetForegroundWindow($h)`);
await sleep(800);
click(306, 301);
await sleep(7000);
shot("open");
ps(`${user32} [void][W.U]::SetForegroundWindow($h)`);
ps(`(Get-Process fairsave | Where-Object { $_.MainWindowHandle -ne 0 }).CloseMainWindow()`);
for (let i = 0; i < 40 && !exited; i++) await sleep(250);
log(`вышло: ${exited}`);
process.exit(0);
