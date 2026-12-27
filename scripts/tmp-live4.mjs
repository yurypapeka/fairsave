// Временный: почему в панели задач Windows после установки общий значок. node tmp-live4.mjs <вариант>
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";

const variant = process.argv[2];
const live = resolve("live");
const shots = resolve("shots");
const root = existsSync("D:\\") ? "D:\\t" : "C:\\t";
mkdirSync(shots, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const log = (...a) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}]`, ...a);
const ps = (script) => {
  const r = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8", timeout: 40_000 });
  if (r.error) log(`ps: ${r.error.message}`);
  if (r.stderr?.trim()) console.log(`      ps: ${r.stderr.trim().split(/\r?\n/).slice(0, 2).join(" ")}`);
  return r.stdout?.trim();
};
const capture = (name) => `Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $i.Save("${join(shots, `${name}.png`)}")
`;
let n = 0;
const shot = (name) => {
  ps(capture(`${String(++n).padStart(2, "0")}-${name}`));
  log(`снимок ${name}`);
};
const dir = join(process.env.LOCALAPPDATA, "FairSave QA");
const exe = join(dir, "fairsave.exe");
const env = { ...process.env, FAIRSAVE_DATA_DIR: join(root, "fs") };
const start = () => {
  const c = spawn(exe, [], { env, stdio: "ignore" });
  c.on("exit", () => log("приложение вышло"));
};
const stop = async () => {
  ps("Get-Process fairsave -ErrorAction SilentlyContinue | Stop-Process -Force");
  await sleep(1500);
};
/** Чужая программа тем же путём: своя папка, ярлык в «Пуске», сразу запуск */
const control = async () => {
  const to = join(process.env.LOCALAPPDATA, "Control");
  mkdirSync(to, { recursive: true });
  cpSync("C:\\Program Files\\7-Zip", to, { recursive: true });
  ps(
    `$s = (New-Object -ComObject WScript.Shell).CreateShortcut("$env:APPDATA\\Microsoft\\Windows\\Start Menu\\Programs\\Control.lnk"); $s.TargetPath = "${join(to, "7zFM.exe")}"; $s.Save()`,
  );
  spawn(join(to, "7zFM.exe"), [], { stdio: "ignore" });
  await sleep(4000);
  shot("control");
};
const install = () => {
  execFileSync(
    join(
      live,
      readdirSync(live).find((f) => f.endsWith("-setup.exe") && f.includes("0.1.0")),
    ),
    ["/S"],
  );
  log("поставлено");
};
log(`проводник запущен: ${ps("(Get-Process explorer | Select-Object -First 1).StartTime")}, сейчас ${ps("Get-Date")}`);

if (variant === "control-first") await control();
const links = [
  `$env:APPDATA\\Microsoft\\Windows\\Start Menu\\Programs\\FairSave QA.lnk`,
  `$env:USERPROFILE\\Desktop\\FairSave QA.lnk`,
];
if (variant.startsWith("human")) {
  // Окно установщика, Enter раз в N секунд до запуска приложения — как человек, который жмёт «Далее»
  const setup = readdirSync(live).find((f) => f.endsWith("-setup.exe") && f.includes("0.1.0"));
  spawn(join(live, setup), [], { env, stdio: "ignore" }).on("exit", () => log("установщик вышел"));
  const look = variant === "human-look";
  console.log(
    ps(`$w = New-Object -ComObject WScript.Shell; $t = Get-Date
    for ($k = 0; $k -lt 90; $k++) {
      Start-Sleep -Milliseconds ${look ? 3000 : 1000 * Number(variant.slice(5))}
      if (Get-Process fairsave -ErrorAction SilentlyContinue) { break }
      ${look ? capture("page-$k") : ""}
      $lnk = Test-Path "${links[0]}"
      $w.SendKeys('~')
      "$([math]::Round(((Get-Date) - $t).TotalSeconds, 1)) Enter, ярлык: $lnk, окно: $((Get-Process | Where-Object { $_.MainWindowTitle -match 'FairSave' }).MainWindowTitle)"
    }
    "$([math]::Round(((Get-Date) - $t).TotalSeconds, 1)) приложение запущено"`),
  );
  await sleep(5000);
  shot("5s");
  process.exit(0);
} else if (variant === "passive") {
  // Как «Готово» с галочкой «Запустить»: приложение запускает сам установщик
  execFileSync(
    join(
      live,
      readdirSync(live).find((f) => f.endsWith("-setup.exe") && f.includes("0.1.0")),
    ),
    ["/P", "/R"],
    { env },
  );
  log("поставлено и запущено установщиком");
} else {
  install();
}
if (variant.startsWith("wait")) await sleep(1000 * (Number(variant.slice(4)) || 30));
if (variant === "relink")
  for (const l of links)
    ps(
      `$s = (New-Object -ComObject WScript.Shell).CreateShortcut("${l}"); $p = $s.TargetPath; Remove-Item "${l}"; $n = (New-Object -ComObject WScript.Shell).CreateShortcut("${l}"); $n.TargetPath = '${exe}'; $n.Save(); "$p"`,
    );
if (variant === "flush")
  ps(`Add-Type -Namespace W -Name S -MemberDefinition '[DllImport("shell32.dll", CharSet = CharSet.Unicode)] public static extern void SHChangeNotify(int e, uint f, string a, IntPtr b);'
    foreach ($l in "${links[0]}", "${links[1]}") { [W.S]::SHChangeNotify(2, 0x1005, $l, [IntPtr]::Zero); [W.S]::SHChangeNotify(0x2000, 0x1005, $l, [IntPtr]::Zero) }`);
log("запуск");
if (variant !== "passive") start();
await sleep(5000);
shot("5s");
if (variant === "big") {
  // Большой значок окна — снаружи: он живёт, пока жив PowerShell, поэтому снимок — там же
  ps(`Add-Type -Namespace W -Name U -MemberDefinition '
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] public static extern uint ExtractIconEx(string f, int i, out IntPtr big, out IntPtr small, uint n);'
    $h = (Get-Process fairsave | Where-Object { $_.MainWindowHandle -ne 0 }).MainWindowHandle
    $big = [IntPtr]::Zero; $small = [IntPtr]::Zero
    [void][W.U]::ExtractIconEx('${exe}', 0, [ref]$big, [ref]$small, 1)
    [void][W.U]::SendMessage($h, 0x80, [IntPtr]1, $big)
    Start-Sleep 3
    ${capture("02-icon-big")}`);
  n++;
  log("снимок с ICON_BIG");
  await sleep(1000);
  shot("after-icon-big");
}
if (variant === "notify") {
  ps(`Add-Type -Namespace W -Name S -MemberDefinition '[DllImport("shell32.dll")] public static extern void SHChangeNotify(int e, uint f, IntPtr a, IntPtr b);'
    [W.S]::SHChangeNotify(0x08000000, 0x1000, [IntPtr]::Zero, [IntPtr]::Zero)`);
  await sleep(4000);
  shot("after-notify");
}
await sleep(10_000);
shot("later");
await stop();
start();
await sleep(5000);
shot("second-start");
process.exit(0);
