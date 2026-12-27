// Ставит собранное приложение, как поставит человек, запускает и ждёт, пока оно само скачает свои инструменты.
// Только для раннеров GitHub: пишет в настоящую папку данных.
//
//   node scripts/smoke.mjs <каталог с .dmg или -setup.exe> <куда снимки экрана>
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const SETUP_MS = 180_000;
const [from, pictures] = process.argv.slice(2).map((p) => resolve(p));
const windows = process.platform === "win32";
if (!process.env.CI) throw new Error("only for CI: it installs the app and writes to its real data folder");

const local = windows ? process.env.LOCALAPPDATA : join(homedir(), "Library/Application Support");
const data = join(local, "app.fairsave.desktop");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function until(done, limit) {
  const began = Date.now();
  while (!done() && Date.now() - began < limit) await sleep(500);
  return Date.now() - began;
}

/** Снимки и рабочий стол под них — чтобы посмотреть глазами: не вышло — не беда. */
function attempt(command, args) {
  try {
    execFileSync(command, args, { timeout: 60_000 });
  } catch (e) {
    console.log(`not done: ${e.message}`);
  }
}
const powershell = (script) => attempt("powershell", ["-NoProfile", "-Command", script]);

function screenshot(name) {
  mkdirSync(pictures, { recursive: true });
  const file = join(pictures, `${name}.png`);
  if (!windows) return attempt("screencapture", ["-x", file]);
  powershell(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $i.Save('${file}')`);
}

async function start() {
  const file = join(
    from,
    readdirSync(from).find((n) => n.endsWith(windows ? "-setup.exe" : ".dmg")),
  );
  if (windows) {
    // Рабочий стол раннера с Windows 11 закрыт экраном «Choose privacy settings», а под ним — открытый «Пуск»
    powershell(`Stop-Process -Force -ErrorAction SilentlyContinue -Name WWAHost, CloudExperienceHostBroker, UserOOBEBroker
      Start-Sleep 3
      (New-Object -ComObject WScript.Shell).SendKeys('{ESC}')`);
    execFileSync(file, ["/S"]);
    spawn(join(local, "FairSave/fairsave.exe"), { detached: true, stdio: "ignore" }).unref();
    return;
  }
  const image = "/Volumes/FairSave";
  execFileSync("open", [file]);
  await until(() => existsSync(`${image}/FairSave.app`), 60_000);
  await sleep(3000);
  screenshot("image");
  execFileSync("ditto", [`${image}/FairSave.app`, "/Applications/FairSave.app"]);
  execFileSync("hdiutil", ["detach", "-quiet", "-force", image]);
  execFileSync("open", ["/Applications/FairSave.app"]);
}

function running() {
  try {
    const list = windows ? ["tasklist", ["/FI", "IMAGENAME eq fairsave.exe"]] : ["pgrep", ["-x", "fairsave"]];
    return /fairsave|^\d+$/m.test(execFileSync(...list, { encoding: "utf8" }));
  } catch {
    return false;
  }
}

/** Инструменты ставит бэкенд, а settings.json при первом запуске пишет окно: значит, работает и оно. */
function missing() {
  const state = join(data, "tools/state.json");
  const components = existsSync(state) ? JSON.parse(readFileSync(state, "utf8")).components : {};
  const tools = ["ytdlp", "ffmpeg", "deno"].filter((name) => !components[name]?.current);
  return existsSync(join(data, "settings.json")) ? tools : [...tools, "settings.json"];
}

await start();
await until(running, 30_000);
const ms = await until(() => !missing().length || !running(), SETUP_MS);
await sleep(2000);
const alive = running();
screenshot("window");
const left = missing().join(", ");
if (left || !alive) throw new Error(`${alive ? "the app is running" : "the app has quit"}, not there: ${left || "-"}`);
console.log(`the window and the tools were ready in ${Math.round(ms / 1000)} s`);
