//! Безголовая проверка всей начинки — тем же кодом, что и окно.
//!
//!   depctl status [--json] [--offline] [--events]
//!                                            статус движка (EngineStatus); без --offline —
//!                                            проверка при старте: yt-dlp и компоненты параллельно
//!   depctl update [stable|nightly]           обновить yt-dlp (разово, канал не запоминается)
//!   depctl channel stable|nightly            запомнить канал и обновиться
//!   depctl rollback                          вернуть предыдущую версию yt-dlp
//!   depctl pot [install|remove]              провайдер PO-токенов
//!   depctl tools [status] [--json]           ffmpeg и deno: версия, откат, место, state.json
//!   depctl tools sync [--auto] [--only ffmpeg|deno] [--json|--events]
//!                                            проверить манифест и поставить нужное, как «Проверить
//!                                            обновления»; с --auto — как проверка при старте:
//!                                            отвергнутая здесь версия пропускается
//!   depctl tools rollback ffmpeg|deno [--json]
//!   depctl tools verify <tools-manifest.json> [--sig FILE] [--last-serial N] [--json]
//!                                            проверить манифест кодом приложения и ключами этой сборки
//!                                            (отладка: FAIRSAVE_TOOLS_MANIFEST включает ключ dev)
//!   depctl probe [--json] [--sb] [--id ID] <url>
//!   depctl get <url> [опции]                 скачать (с самовосстановлением, как окно)
//!       --id PROBE_ID         взять сохранённую пробу (--load-info-json, имя, пресеты)
//!       --preset max_quality|compact   (по умолчанию max_quality)
//!       --video ID --audio ID явный выбор (пустая строка = без дорожки)
//!       --out DIR             папка (по умолчанию <temp>/fairsave-get)
//!       --stem ИМЯ            имя файла вместо названия ролика
//!       --section A-B         обрезка, секунды
//!       --subs LANG[:auto]    встроенные субтитры
//!       --sponsorblock mark|remove
//!       --editor              webm → mkv
//!       --convert hevc        перекодировать в HEVC (.mp4) — строка «HEVC» окна; --video —
//!                             исходный формат (только macOS с аппаратным кодировщиком)
//!       --cancel-after MS     отменить через MS миллисекунд
//!       --cancel-on PHASE     отменить, как только придёт фаза (merging, remuxing…)
//!       --sync-after MS[,MS…] через MS мс — проверка компонентов в том же процессе, как
//!                             фоновая проверка окна во время задания; несколько — несколько
//!                             проверок за одно задание
//!       --events              каждое событие — строкой JSON, последней — DownloadResponse
//!
//! Все ответы в режиме --json/--events — ровно те байты, что получает окно:
//! depctl зовёт api::Service, как и команды Tauri. Каталоги — те же, что у
//! приложения (app_local_data_dir / app_cache_dir); в отладочной сборке
//! FAIRSAVE_DATA_DIR=<каталог> подменяет их (<каталог>/data, <каталог>/cache).

use fairsave_lib::api::{Check, Dirs, DownloadResponse, EngineStatus, ProbeResponse, Service};
use fairsave_lib::download::{Convert, Progress, SponsorMode, SubtitleChoice};
use fairsave_lib::engine::{DownloadRequest, EngineEvent};
use fairsave_lib::extract::MediaInfo;
use fairsave_lib::files::now_secs;
use fairsave_lib::formats::{Ladder, Policy, Presets, Size};
use fairsave_lib::manifest::{self, Freshness};
use fairsave_lib::supply::managed::{os_version, ComponentPhase, SyncEvent, SyncResult, ToolName};
use fairsave_lib::supply::{config, ytdlp::Channel};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::exit;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Строк в группе до «ещё» — как в окне (VISIBLE_ROWS в state/form.ts).
const VISIBLE_ROWS: usize = 4;

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    exit(2);
}

/// Аргументы команды: `--ключ значение`, `--флаг` и позиционные. Незнакомое — отказ: опечатка в
/// `--sponsorblock` иначе скачала бы молча не то.
struct Args {
    pos: Vec<String>,
    opts: HashMap<String, String>,
}

impl Args {
    fn parse(raw: &[String], max_pos: usize, keys: &[&str], flags: &[&str]) -> Self {
        let (mut pos, mut opts) = (Vec::new(), HashMap::new());
        let mut it = raw.iter();
        while let Some(arg) = it.next() {
            match arg.strip_prefix("--") {
                Some(k) if keys.contains(&k) => {
                    let v = it.next().unwrap_or_else(|| die(&format!("{arg}: нужно значение")));
                    opts.insert(k.to_owned(), v.clone());
                }
                Some(k) if flags.contains(&k) => drop(opts.insert(k.to_owned(), String::new())),
                None if pos.len() < max_pos => pos.push(arg.clone()),
                _ => die(&format!("непонятный аргумент: {arg}")),
            }
        }
        Self { pos, opts }
    }

    fn flag(&self, k: &str) -> bool {
        self.opts.contains_key(k)
    }

    fn get(&self, k: &str) -> Option<&str> {
        self.opts.get(k).map(String::as_str)
    }

    fn number<T: FromStr>(&self, k: &str) -> Option<T> {
        self.get(k).map(|v| v.parse().unwrap_or_else(|_| die(&format!("--{k}: нужно число"))))
    }

    /// Единственный позиционный аргумент.
    fn one(&self, what: &str) -> &str {
        self.pos.first().map_or_else(|| die(&format!("нужен {what}")), String::as_str)
    }
}

fn service(print_pushes: bool) -> Arc<Service> {
    let dirs = Dirs::standard().unwrap_or_else(|| die("не удалось определить каталоги (нет HOME?)"));
    Service::new(dirs, move |st| {
        if print_pushes {
            eprintln!("  [engine://status] {}", json(st));
        }
    })
}

fn json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("сериализация")
}

fn pretty<T: Serialize>(v: &T) -> String {
    serde_json::to_string_pretty(v).expect("сериализация")
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, rest) = raw.split_first().map_or(("status", &raw[..]), |(cmd, rest)| (cmd.as_str(), rest));
    match cmd {
        "status" => status(rest).await,
        "update" => {
            let channel = rest.first().map(|name| channel(name));
            println!("{}", pretty(&service(true).update(channel.or(Some(Channel::Stable))).await));
        }
        "channel" => {
            let channel = channel(rest.first().map_or("", String::as_str));
            println!("{}", pretty(&service(true).set_channel(channel).await));
        }
        "rollback" => println!("{}", pretty(&service(true).rollback().await)),
        "pot" => pot(rest).await,
        "probe" => probe(rest).await,
        "get" => get(rest).await,
        "tools" => tools(rest).await,
        other => die(&format!(
            "неизвестная команда: {other}\nесть: status | update | channel | rollback | pot | tools | probe | get"
        )),
    }
}

fn channel(name: &str) -> Channel {
    match name {
        "stable" => Channel::Stable,
        "nightly" => Channel::Nightly,
        _ => die("канал: stable | nightly"),
    }
}

async fn status(rest: &[String]) {
    let a = Args::parse(rest, 0, &[], &["json", "offline", "events"]);
    let svc = service(a.flag("events"));
    let st = if a.flag("offline") { svc.refresh() } else { svc.startup().await };
    if a.flag("json") {
        return println!("{}", pretty(&st));
    }
    println!("данные       {}", svc.dirs().root.display());
    println!("кэш          {}", svc.dirs().cache.display());
    println!("yt-dlp       {}", st.ytdlp_version.as_deref().unwrap_or("—"));
    println!("канал        {:?}", st.channel);
    println!("обновление   {:?}", st.update);
    println!("откат        {}", svc.updater().rollback_version().as_deref().unwrap_or("нет"));
    let pot = svc.potoken();
    println!("провайдер    {:?}, {}", pot.status(), mb(pot.disk_usage()));
    println!("манифест     {}", manifest_source());
    print_components(&svc, &st);
    // Что из этого видит сам yt-dlp
    let mut cmd = svc.tools().ytdlp(svc.updater().exe()).command();
    let header = cmd.args(pot.ytdlp_args()).arg("-v").output().map(|o| o.stderr).unwrap_or_default();
    for line in String::from_utf8_lossy(&header).lines().filter_map(|l| l.strip_prefix("[debug] ")) {
        if ["exe versions", "JS runtimes", "Plugin directories"].iter().any(|k| line.starts_with(k)) {
            println!("  {line}");
        }
    }
}

async fn pot(rest: &[String]) {
    let svc = service(false);
    match rest.first().map(String::as_str) {
        Some("install") => {
            println!("  ставлю провайдер (это надолго: ~150 МБ)…");
            let t = Instant::now();
            match svc.potoken().install().await {
                Ok(version) => println!("  готов {version} за {:.0} s", t.elapsed().as_secs_f32()),
                Err(e) => {
                    eprintln!("  ошибка: {e}");
                    exit(1);
                }
            }
        }
        Some("remove") => match svc.potoken().uninstall() {
            Ok(()) => println!("  удалён"),
            Err(e) => {
                eprintln!("  ошибка: {e}");
                exit(1);
            }
        },
        None => {
            let pot = svc.potoken();
            println!("  статус      {:?}", pot.status());
            println!("  на диске    {}", mb(pot.disk_usage()));
            println!("  аргументы   {}", pot.ytdlp_args().join(" "));
        }
        Some(other) => die(&format!("pot: install | remove (получено {other:?})")),
    }
}

async fn probe(rest: &[String]) {
    let a = Args::parse(rest, 1, &["id"], &["json", "sb"]);
    let id = a.get("id").map_or_else(|| format!("depctl-{}", std::process::id()), str::to_owned);
    let t = Instant::now();
    let on_event = |e: EngineEvent| eprintln!("  [event] {}", json(&e));
    let resp = service(false).probe(a.one("URL"), Some(&id), a.flag("sb"), &on_event).await;
    if a.flag("json") {
        println!("{}", pretty(&resp));
        eprintln!("  проба {id} за {:.2} s", t.elapsed().as_secs_f32());
    } else {
        print_probe(&resp, t.elapsed(), &id);
    }
}

/// Откуда манифест: релизная конфигурация или dev из окружения (только debug).
fn manifest_source() -> String {
    let c = config::active();
    format!("{}{}", if c.dev { "ключ dev, " } else { "" }, c.manifest_urls.join(", "))
}

fn mb(b: u64) -> String {
    format!("{:.1} МБ", b as f64 / 1e6)
}

fn print_components(svc: &Service, st: &EngineStatus) {
    let store = &svc.supply().store;
    for c in &st.components {
        let phase = match &c.phase {
            ComponentPhase::Idle => String::new(),
            ComponentPhase::Failed { reason, message } => format!(" · ОТКАЗ {reason:?}: {message}"),
            other => format!(" · {other:?}"),
        };
        let name = c.name.as_str();
        let previous = store.previous_of(name, &store.slot(name));
        println!(
            "  {name:<7} {:<18} откат {:<14} {:>9}{phase}",
            c.version.as_deref().unwrap_or("—"),
            previous.as_deref().unwrap_or("—"),
            mb(store.disk_usage(name)),
        );
        if let Some(l) = &c.license {
            let source = c.source_url.as_ref().map(|u| format!(", исходники {u}")).unwrap_or_default();
            println!("          лицензия {l}{source}");
        }
    }
}

fn tool_name(s: &str) -> ToolName {
    ToolName::parse(s).unwrap_or_else(|| die("компонент: ffmpeg | deno"))
}

/// `depctl tools …` — ffmpeg и deno тем же кодом, что у окна.
async fn tools(rest: &[String]) {
    let (sub, rest) = rest.split_first().map_or(("status", rest), |(sub, rest)| (sub.as_str(), rest));
    match sub {
        "status" => {
            let a = Args::parse(rest, 0, &[], &["json"]);
            let svc = service(false);
            let st = svc.refresh();
            if a.flag("json") {
                return println!("{}", pretty(&st));
            }
            let store = &svc.supply().store;
            println!("хранилище    {}", store.dir().display());
            println!("манифест     {}", manifest_source());
            println!("ОС           {} {}", manifest::current_platform(), os_version());
            print_components(&svc, &st);
            let state = store.state();
            println!("state.json   last_serial {}", state.last_serial);
            for (name, slot) in &state.components {
                println!(
                    "  {name:<7} current {:<20} previous {:<20} отвергнуты {:?}",
                    slot.current.as_deref().unwrap_or("—"),
                    slot.previous.as_deref().unwrap_or("—"),
                    slot.failed
                );
            }
        }
        "sync" => sync(rest).await,
        "rollback" => {
            let a = Args::parse(rest, 1, &[], &["json"]);
            let (svc, name) = (service(false), tool_name(a.one("компонент")));
            let st = svc.tools_rollback(name).await;
            if a.flag("json") {
                println!("{}", pretty(&st));
            } else {
                print_components(&svc, &st);
            }
            let failed = |phase: &ComponentPhase| matches!(phase, ComponentPhase::Failed { .. });
            if st.components.iter().any(|c| c.name == name && failed(&c.phase)) {
                exit(1);
            }
        }
        "verify" => verify(rest),
        other => die(&format!("tools: status | sync | rollback <имя> | verify <манифест> (получено {other:?})")),
    }
}

async fn sync(rest: &[String]) {
    let a = Args::parse(rest, 0, &["only"], &["auto", "events", "json"]);
    let only = a.get("only").map(tool_name);
    let (events, as_json) = (a.flag("events"), a.flag("json"));
    let svc = service(false);
    let t = Instant::now();
    let shown = Mutex::new(HashMap::<ToolName, u64>::new());
    let on = |e: &SyncEvent| {
        if events {
            return println!("{}", json(e));
        }
        if as_json {
            return;
        }
        // Человеку — проценты через каждые 10, а не 10 строк в секунду
        if let SyncEvent::Downloading { name, done, total: Some(total) } = e {
            let tens = done * 10 / (*total).max(1);
            if shown.lock().unwrap().insert(*name, tens) == Some(tens) {
                return;
            }
        }
        eprintln!("  {:>6.2}s {}", t.elapsed().as_secs_f32(), json(e));
    };
    let check = if a.flag("auto") { Check::Auto } else { Check::Manual };
    let report = svc.sync_tools(only, check, &on).await;
    let st = svc.status();
    if events || as_json {
        println!("{}", json(&st));
    } else {
        for (name, r) in &report.results {
            println!("  {:<7} {}", name.as_str(), json(r));
        }
        println!("  manifest serial {:?} · {:.1} s", report.serial, t.elapsed().as_secs_f32());
        print_components(&svc, &st);
    }
    if report.results.iter().any(|(_, r)| matches!(r, SyncResult::Failed { .. })) {
        exit(1);
    }
}

/// Что приложение сказало бы об этом манифесте.
#[derive(Default, Serialize)]
struct Verdict {
    accept: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    serial: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fresh: Option<Freshness>,
    entries: Vec<EntryVerdict>,
    /// Какие версии достались бы этой машине.
    selected: BTreeMap<&'static str, Option<String>>,
    lint: Vec<String>,
}

#[derive(Serialize)]
struct EntryVerdict {
    name: String,
    version: String,
    platform: String,
    check: String,
}

/// Проверить манифест с диска ровно так, как его проверит приложение: подпись
/// ключами этой сборки, serial против пола, срок, каждая запись (URL, суммы,
/// пути) и какая запись досталась бы этой машине.
fn verify(rest: &[String]) {
    let a = Args::parse(rest, 1, &["sig", "last-serial"], &["json"]);
    let path = a.one("путь к tools-manifest.json");
    let sig = a.get("sig").map_or_else(|| format!("{path}.minisig"), str::to_owned);
    let bytes = std::fs::read(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    let signature = std::fs::read_to_string(&sig).unwrap_or_else(|e| die(&format!("{sig}: {e}")));
    let last = a.number("last-serial").unwrap_or(0);
    let trust = config::active().trust;
    let verdict = match manifest::accept(&bytes, &signature, &trust, last, now_secs()) {
        Err(e) => Verdict { error: Some(e.to_string()), ..Verdict::default() },
        Ok((m, fresh)) => {
            let (platform, os) = (manifest::current_platform(), os_version());
            let app = env!("CARGO_PKG_VERSION");
            let pick = |n: ToolName| manifest::select(&m, n.as_str(), &platform, app, &os).map(|e| e.version.clone());
            let checked = m.components.iter().map(|e| EntryVerdict {
                name: e.name.clone(),
                version: e.version.clone(),
                platform: e.platform.clone(),
                check: manifest::check_entry(e, &trust).err().unwrap_or_else(|| "ok".into()),
            });
            let entries: Vec<_> = checked.collect();
            Verdict {
                accept: entries.iter().all(|e| e.check == "ok"),
                error: None,
                serial: Some(m.serial),
                fresh: Some(fresh),
                entries,
                selected: ToolName::ALL.map(|n| (n.as_str(), pick(n))).into(),
                lint: manifest::lint(&m, &trust),
            }
        }
    };
    if a.flag("json") {
        println!("{}", pretty(&verdict));
    } else {
        println!("манифест     {path} ({} байт)", bytes.len());
        if let Some(e) = &verdict.error {
            println!("ОТКАЗ        {e}");
        }
        if let (Some(serial), Some(fresh)) = (verdict.serial, verdict.fresh) {
            println!("serial       {serial} ({fresh:?}), пол {last}");
        }
        for e in &verdict.entries {
            println!("  {:<7} {:<18} {:<16} {}", e.name, e.version, e.platform, e.check);
        }
        for (name, version) in &verdict.selected {
            println!("этой машине  {name} {}", version.as_deref().unwrap_or("—"));
        }
        for l in &verdict.lint {
            println!("  замечание  {l}");
        }
    }
    if !verdict.accept {
        exit(1);
    }
}

/// Имя и пресеты — из сохранённой пробы; если её нет, проба делается сейчас (одно извлечение,
/// его JSON затем идёт в --load-info-json).
async fn media(svc: &Arc<Service>, a: &Args, url: &str) -> (String, MediaInfo, Presets) {
    if let Some((id, (media, presets))) = a.get("id").and_then(|id| Some((id, svc.saved_probe(id)?))) {
        return (id.to_owned(), media, presets);
    }
    let id = format!("depctl-{}", std::process::id());
    match svc.probe(url, Some(&id), a.flag("sponsorblock"), &|_| {}).await {
        ProbeResponse::Ok { media, presets, .. } => (id, media, presets),
        ProbeResponse::Failed { problem } => {
            println!("{}", json(&DownloadResponse::Failed { problem }));
            exit(1);
        }
    }
}

/// Запрос скачивания по флагам — тот же, что собирает окно.
async fn request(svc: &Arc<Service>, a: &Args) -> (DownloadRequest, String) {
    let url = a.one("URL");
    let (probe_id, media, presets) = media(svc, a, url).await;
    let choice = match a.get("preset").unwrap_or("max_quality") {
        "max_quality" => presets.max_quality,
        "compact" => presets.compact,
        other => die(&format!("--preset {other}: max_quality | compact")),
    };
    let pick = |k: &str, preset: Option<String>| match a.get(k) {
        Some("") => None,
        Some(v) => Some(v.to_owned()),
        None => preset,
    };
    let section = a.get("section").map(|s| {
        let second = |v: &str| v.parse::<f64>().unwrap_or_else(|_| die("--section: секунды"));
        let (from, to) = s.split_once('-').unwrap_or_else(|| die("--section A-B"));
        (second(from), second(to))
    });
    let subtitles = a.get("subs").map(|s| {
        let lang = s.strip_suffix(":auto");
        SubtitleChoice { lang: lang.unwrap_or(s).to_owned(), auto: lang.is_some() }
    });
    let sponsorblock = a.get("sponsorblock").map(|m| match m {
        "remove" => SponsorMode::Remove,
        "mark" => SponsorMode::Mark,
        _ => die("--sponsorblock mark|remove"),
    });
    let convert = a.get("convert").map(|c| match c {
        "hevc" => Convert::Hevc,
        _ => die("--convert hevc"),
    });
    let out_dir = a.get("out").map_or_else(|| std::env::temp_dir().join("fairsave-get"), PathBuf::from);
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        die(&format!("{}: {e}", out_dir.display()));
    }
    let req = DownloadRequest {
        job_id: format!("get-{}", std::process::id()),
        probe_id: Some(probe_id),
        url: url.to_owned(),
        video: pick("video", choice.video),
        audio: pick("audio", choice.audio),
        out_dir,
        file_stem: a.get("stem").map_or(media.file_stem, str::to_owned),
        editor_ready: a.flag("editor"),
        section,
        subtitles,
        sponsorblock,
        convert,
    };
    (req, media.title)
}

async fn get(rest: &[String]) {
    const KEYS: [&str; 13] = [
        "id",
        "preset",
        "video",
        "audio",
        "out",
        "stem",
        "section",
        "subs",
        "sponsorblock",
        "convert",
        "cancel-after",
        "cancel-on",
        "sync-after",
    ];
    let a = Args::parse(rest, 1, &KEYS, &["editor", "events"]);
    let cancel_after = a.number::<u64>("cancel-after");
    let ms = |v: &str| v.trim().parse().unwrap_or_else(|_| die("--sync-after: миллисекунды через запятую"));
    let sync_at: Vec<u64> = a.get("sync-after").map(|v| v.split(',').map(ms).collect()).unwrap_or_default();
    let events = a.flag("events");
    let svc = service(false);
    let (req, title) = request(&svc, &a).await;
    if !events {
        println!("  {title} — -f {}", Ladder::selector(req.video.as_deref(), req.audio.as_deref()));
    }
    if let Some(ms) = cancel_after {
        let (svc, id) = (svc.clone(), req.job_id.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            eprintln!("  >>> отменяю через {ms} мс");
            svc.cancel(&id);
        });
    }
    // Проверки компонентов посреди задания — в этом же процессе: только здесь видно, что его версии целы
    let syncs = tokio::spawn({
        let (svc, t) = (svc.clone(), Instant::now());
        async move {
            for ms in sync_at {
                tokio::time::sleep(Duration::from_millis(ms).saturating_sub(t.elapsed())).await;
                eprintln!("  >>> проверка компонентов на {ms} мс (идёт заданий: {})", svc.downloads_running());
                let r = svc.sync_tools(None, Check::Auto, &|_| {}).await;
                for (name, res) in &r.results {
                    eprintln!("  >>> serial {:?} {}: {}", r.serial, name.as_str(), json(res));
                }
            }
        }
    });

    let (t, count, cancelled) = (Instant::now(), AtomicUsize::new(0), AtomicBool::new(false));
    let on_event = |e: EngineEvent| {
        count.fetch_add(1, Ordering::Relaxed);
        let at = t.elapsed().as_secs_f32();
        match &e {
            _ if events => println!("{}", json(&e)),
            EngineEvent::Progress { progress: Progress::Downloading { track, done, total, fraction, .. } } => {
                let percent = fraction.map_or_else(|| "?".into(), |f| format!("{:.0}%", f * 100.0));
                let total = total.map(|x| format!(" из {}", mb(x))).unwrap_or_default();
                eprintln!("  {at:>6.2}s {track:?} {percent:>5} {}{total}", mb(*done));
            }
            other => eprintln!("  {at:>6.2}s {}", json(other)),
        }
        if let (Some(phase), EngineEvent::Progress { progress }) = (a.get("cancel-on"), &e) {
            if progress.phase_name() == phase && !cancelled.swap(true, Ordering::SeqCst) {
                eprintln!("  >>> отменяю на фазе {phase}");
                svc.cancel(&req.job_id);
            }
        }
    };
    let resp = svc.download(&req, &on_event).await;
    if let Err(e) = syncs.await {
        eprintln!("  >>> проверка компонентов упала: {e}");
    }
    if events {
        println!("{}", json(&resp));
    } else {
        eprintln!("  событий: {} за {:.1} s", count.load(Ordering::Relaxed), t.elapsed().as_secs_f32());
        println!("{}", pretty(&resp));
    }
    if matches!(resp, DownloadResponse::Failed { .. }) {
        exit(1);
    }
}

fn print_probe(resp: &ProbeResponse, took: Duration, id: &str) {
    let (media, ladder, presets, repairs) = match resp {
        ProbeResponse::Ok { media, ladder, presets, repairs } => (media, ladder, presets, repairs),
        ProbeResponse::Failed { problem } => {
            println!("  ОТКАЗ за {:.2} s", took.as_secs_f32());
            println!("  класс      {:?}", problem.failure);
            println!("  действие   {:?}", problem.recovery);
            println!("  подробно   {}", problem.detail);
            for r in &problem.repairs {
                println!("  починка    {r:?}");
            }
            return;
        }
    };
    println!("  УСПЕХ за {:.2} s (проба {id})", took.as_secs_f32());
    println!("  название   {}", media.title);
    println!("  файл       {}", media.file_stem);
    println!("  длина      {}", media.duration.map_or_else(|| "—".into(), |d| format!("{d:.0} s")));
    println!(
        "  heatmap    {} точек, главы {}, субтитры {}",
        media.heatmap.len(),
        media.chapters.len(),
        media.subtitles.len()
    );
    println!("  sponsor    {:?}", media.sponsor_segments);
    for r in repairs {
        println!("  починка    {r:?}");
    }
    let size = |s: &Size| match s {
        Size::Exact { bytes } => mb(*bytes),
        Size::Estimated { bytes } => format!("~{}", mb(*bytes)),
        Size::Unknown => "?".into(),
    };
    let more = |rows: usize| {
        if rows > VISIBLE_ROWS {
            println!("    … ещё {}", rows - VISIBLE_ROWS);
        }
    };
    let (video, audio) = (&ladder.video, &ladder.audio);
    println!("\n  {} форматов → {} строк видео и {} аудио", ladder.source_count, video.len(), audio.len());
    println!("  VIDEO");
    for r in video.iter().take(VISIBLE_ROWS) {
        let Some(v) = r.pick(Policy::MaxQuality) else { continue };
        println!(
            "    {:>9}{}  {:>6} {:>7} кбит/с {:>9}  [{}]",
            r.label(),
            if r.upscaled { " AI" } else { "" },
            v.codec.label(),
            v.bitrate.unwrap_or(0.0).round(),
            size(&v.size),
            r.variants.iter().map(|x| x.format_id.as_str()).collect::<Vec<_>>().join(" ")
        );
    }
    more(video.len());
    println!("  AUDIO");
    for a in audio.iter().take(VISIBLE_ROWS) {
        let original = if a.original { " (оригинал)" } else { "" };
        println!("    {:>28}  {:>7}  {}{original}", a.label(), size(&a.size), a.format_id);
    }
    more(audio.len());
    for (name, c) in [("max_quality", &presets.max_quality), ("compact", &presets.compact)] {
        println!("    пресет {name:<12} -f {}", Ladder::selector(c.video.as_deref(), c.audio.as_deref()));
    }
}
