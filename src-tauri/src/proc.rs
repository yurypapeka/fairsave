//! Запуск дочерних процессов: без консоли на Windows, своя группа, убийство дерева, мгновенная
//! отмена, параллельное чтение stdout и stderr.

use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Выполнить блокирующую работу (процесс, распаковку) внутри асинхронного кода, не занимая поток
/// рантайма на минуты. `block_in_place` в асинхронной команде Tauri работает, а
/// `tauri::async_runtime::block_on` там паникует. Вне многопоточного рантайма (тесты) — просто вызов.
pub fn blocking<R>(f: impl FnOnce() -> R) -> R {
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(f),
        _ => f(),
    }
}

/// Замок, который переживает панику держателя: под ним — реестры и снимки, которые паника на
/// полпути не портит, а отказ всех следующих вызовов погасил бы движок до перезапуска.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Единственный способ создать дочерний процесс в этом приложении.
/// На Windows — без окна консоли (CREATE_NO_WINDOW, 0x08000000).
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Своя группа процессов: yt-dlp порождает ffmpeg и deno, и убивать надо всё дерево — иначе
/// осиротевший ffmpeg держит файл.
fn own_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    // На Windows группа не нужна: taskkill /T обходит дерево по родству.
    #[cfg(not(unix))]
    let _ = cmd;
}

/// Убить дерево процессов, начатое `pid`. Сразу SIGKILL: ffmpeg, ждущий сеть, SIGTERM не слышит и
/// пережил бы выход из приложения, а доводить до конца всё равно нечего — папка задания удаляется.
fn kill_tree(pid: u32) {
    #[cfg(unix)]
    // SAFETY: kill() не трогает память. pgid == pid (process_group(0)), и он ещё наш: до wait()
    // система его никому не отдаст, а Cancel::detach вызывается раньше.
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        // Стандартный способ без Job Object.
        let _ = command("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Ручка отмены. Клонируется в реестр заданий; `cancel()` убивает дерево процессов СРАЗУ, а не
/// на следующей строке вывода (иначе отмена ждёт конца склейки или загрузки).
#[derive(Clone, Default)]
pub struct Cancel(Arc<CancelInner>);

#[derive(Default)]
struct CancelInner {
    flag: AtomicBool,
    pid: Mutex<Option<u32>>,
}

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.flag.store(true, Ordering::SeqCst);
        // Замок держится, пока сигнал не ушёл: detach() ждёт, и pid не успеет достаться другому.
        let pid = lock(&self.0.pid);
        if let Some(pid) = *pid {
            kill_tree(pid);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.flag.load(Ordering::SeqCst)
    }

    /// Запомнить запущенный процесс. Если отмена пришла раньше — убить сразу.
    fn attach(&self, pid: u32) {
        let mut slot = lock(&self.0.pid);
        *slot = Some(pid);
        if self.is_cancelled() {
            kill_tree(pid);
        }
    }

    /// Забыть процесс ДО того, как он будет подобран wait(): после этого
    /// его pid может достаться чужому процессу, и сигнал ушёл бы не туда.
    fn detach(&self) {
        *lock(&self.0.pid) = None;
    }
}

/// Фоновые процессы без задания: установка провайдера токенов и его проба. У каждого своя
/// ручка, пока он идёт; [`Background::stop`] убивает все и всё, что начнётся после (одна общая
/// ручка не годится: она помнит один pid). Так `deno install` не переживает окно.
#[derive(Clone, Default)]
pub struct Background(Arc<Mutex<BackgroundInner>>);

#[derive(Default)]
struct BackgroundInner {
    live: Vec<Cancel>,
    stopped: bool,
}

/// Ручка одного фонового процесса; при drop уходит из реестра.
pub struct BackgroundCancel {
    cancel: Cancel,
    owner: Background,
}

impl std::ops::Deref for BackgroundCancel {
    type Target = Cancel;
    fn deref(&self) -> &Cancel {
        &self.cancel
    }
}

impl Drop for BackgroundCancel {
    fn drop(&mut self) {
        let mut inner = lock(&self.owner.0);
        inner.live.retain(|c| !Arc::ptr_eq(&c.0, &self.cancel.0));
    }
}

impl Background {
    /// Ручка для процесса. После [`Background::stop`] — уже отменённая: процесс
    /// убивается, едва запустившись.
    pub fn cancel(&self) -> BackgroundCancel {
        let cancel = Cancel::new();
        let mut inner = lock(&self.0);
        if inner.stopped {
            cancel.cancel();
        } else {
            inner.live.push(cancel.clone());
        }
        BackgroundCancel { cancel, owner: self.clone() }
    }

    /// Выход из приложения: убить всё идущее и не дать начаться новому.
    pub fn stop(&self) {
        let live = {
            let mut inner = lock(&self.0);
            inner.stopped = true;
            std::mem::take(&mut inner.live)
        };
        for c in live {
            c.cancel();
        }
    }
}

/// Кусок вывода дочернего процесса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    Out(String),
    Err(String),
}

/// Итог запуска.
#[derive(Debug)]
pub struct Exit {
    pub status: Option<ExitStatus>,
    pub cancelled: bool,
    pub timed_out: bool,
    /// Остановлен читателем вывода ([`run_streaming_until`]): он увидел достаточно
    pub stopped: bool,
}

impl Exit {
    pub fn success(&self) -> bool {
        !self.cancelled && !self.timed_out && !self.stopped && self.status.map(|s| s.success()).unwrap_or(false)
    }
}

/// Запустить процесс и отдавать его вывод построчно.
///
/// stdout и stderr читаются ОТДЕЛЬНЫМИ потоками в один канал: иначе при обрезке через ffmpeg
/// труба в 64 КБ переполняется (stderr ≈228 Б/с — за ≈270 с) и всё виснет навсегда, отмена
/// этого не снимает.
pub fn run_streaming(
    cmd: Command,
    cancel: &Cancel,
    deadline: Option<Duration>,
    mut on_chunk: impl FnMut(Chunk),
) -> io::Result<Exit> {
    run_streaming_until(cmd, cancel, deadline, |c| {
        on_chunk(c);
        true
    })
}

/// [`run_streaming`], но читатель вывода может остановить процесс: `false` из
/// `on_chunk` сразу убивает дерево (как отмена), дальше вывод не читается. Так проба
/// обрывает круг переадресаций, не дожидаясь потолка в 90 с (extract/probe.rs).
pub fn run_streaming_until(
    cmd: Command,
    cancel: &Cancel,
    deadline: Option<Duration>,
    on_chunk: impl FnMut(Chunk) -> bool,
) -> io::Result<Exit> {
    run(cmd, None, cancel, deadline, on_chunk)
}

/// Сколько ждать конца вывода у убитого дерева: трубу может держать процесс, ушедший в свою группу.
const PIPE_GRACE: Duration = Duration::from_secs(3);

/// Общий цикл: `input` уходит в stdin отдельным потоком (процесс, который не читает вход, не
/// держит чтение вывода); без него stdin — `Stdio::null()`.
fn run(
    mut cmd: Command,
    input: Option<&[u8]>,
    cancel: &Cancel,
    deadline: Option<Duration>,
    mut on_chunk: impl FnMut(Chunk) -> bool,
) -> io::Result<Exit> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_group(&mut cmd);
    let mut child = cmd.spawn()?;
    if let (Some(data), Some(mut stdin)) = (input, child.stdin.take()) {
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&data);
        });
    }
    let pid = child.id();
    cancel.attach(pid);
    let rx = drain(&mut child);

    let started = Instant::now();
    let mut timed_out = false;
    let mut stopped = false;
    let mut killed: Option<Instant> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => {
                if !stopped && !on_chunk(chunk) {
                    stopped = true;
                    kill_tree(pid);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !timed_out && deadline.is_some_and(|limit| started.elapsed() > limit) {
            timed_out = true;
            kill_tree(pid);
        }
        if (timed_out || stopped || cancel.is_cancelled())
            && killed.get_or_insert_with(Instant::now).elapsed() > PIPE_GRACE
        {
            break;
        }
    }
    cancel.detach();
    if killed.is_some() {
        let _ = child.kill();
    }
    let status = child.wait().ok();
    Ok(Exit { status, cancelled: cancel.is_cancelled(), timed_out, stopped })
}

/// Сколько stderr собирает [`capture`]: голова, дальше обычно повтор той же ошибки.
const ERR_HEAD: usize = 256 * 1024;

/// Собранный вывод процесса: строки через `\n`, пустые выпадают (см. [`read_lines`]).
pub struct Captured {
    pub exit: Exit,
    pub out: String,
    pub err: String,
}

/// Запустить и собрать вывод: stdout — целиком, stderr — первые 256 КиБ.
pub fn capture(cmd: Command, cancel: &Cancel, deadline: Option<Duration>) -> io::Result<Captured> {
    capture_with_input(cmd, None, cancel, deadline, ERR_HEAD)
}

/// [`capture`] с данными на stdin и своим потолком stderr (`usize::MAX` — целиком).
pub fn capture_with_input(
    cmd: Command,
    input: Option<&[u8]>,
    cancel: &Cancel,
    deadline: Option<Duration>,
    err_cap: usize,
) -> io::Result<Captured> {
    let (mut out, mut err) = (String::new(), String::new());
    let exit = run(cmd, input, cancel, deadline, |c| {
        match c {
            Chunk::Out(l) => {
                out.push_str(&l);
                out.push('\n');
            }
            Chunk::Err(l) if err.len() < err_cap => {
                err.push_str(&l);
                err.push('\n');
            }
            Chunk::Err(_) => {}
        }
        true
    })?;
    Ok(Captured { exit, out, err })
}

/// Последние строки вывода: для классификации отказа нужен конец, а не всё.
pub(crate) struct Tail {
    lines: std::collections::VecDeque<String>,
    max: usize,
}

impl Tail {
    pub(crate) fn new(max: usize) -> Self {
        Self { lines: std::collections::VecDeque::new(), max }
    }
    pub(crate) fn push(&mut self, line: String) {
        if self.lines.len() == self.max {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
    pub(crate) fn text(&self) -> String {
        self.lines.iter().cloned().collect::<Vec<_>>().join("\n")
    }
}

/// Два потока чтения в один канал. Строки режутся и по `\n`, и по `\r`:
/// статистика ffmpeg пишется через `\r`.
fn drain(child: &mut Child) -> Receiver<Chunk> {
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone();
        std::thread::spawn(move || read_lines(out, |l| tx.send(Chunk::Out(l)).is_ok()));
    }
    if let Some(err) = child.stderr.take() {
        std::thread::spawn(move || read_lines(err, |l| tx.send(Chunk::Err(l)).is_ok()));
    }
    rx
}

/// Строк в очереди: быстрее, чем их разбирают, процесс писать не может — ждёт на трубе.
const QUEUE: usize = 1024;

/// Потолок строки. JSON пробы — до десятка МиБ, а вывод без переводов строк занял бы всю память.
const MAX_LINE: usize = 64 << 20;

fn read_lines(mut r: impl Read, mut emit: impl FnMut(String) -> bool) {
    let mut line = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        for &b in &buf[..n] {
            // yt-dlp пишет повтор как report_error(f'\r[download] Got error: …'): резать по этому
            // \r значило бы оставить голое «ERROR:» без причины, поэтому после голого префикса
            // \r пропускаем.
            if b == b'\r' && is_bare_prefix(&line) {
                continue;
            }
            if b == b'\n' || b == b'\r' {
                if !line.is_empty() {
                    let s = String::from_utf8_lossy(&line).into_owned();
                    line.clear();
                    if !emit(s) {
                        return;
                    }
                }
            } else if line.len() < MAX_LINE {
                line.push(b);
            }
        }
    }
    if !line.is_empty() {
        emit(String::from_utf8_lossy(&line).into_owned());
    }
}

/// «ERROR: » или «WARNING: » без текста — начало строки, а не строка.
fn is_bare_prefix(line: &[u8]) -> bool {
    let t = line.trim_ascii_end();
    t == b"ERROR:" || t == b"WARNING:"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (случай, сырые байты, строки). `\r` — разрыв строки, кроме «ERROR: » без текста.
    #[test]
    fn строки_с_возвратом_каретки() {
        let cases: &[(&str, &[u8], &[&str])] = &[
            (
                // Настоящие байты stderr yt-dlp при обрыве сети: «ERROR: \r[d…»
                "ERROR с \\r после префикса не рвётся",
                b"ERROR: \r[download] Got error: HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused. Giving up after 10 retries\n\r\n",
                &["ERROR: [download] Got error: HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused. Giving up after 10 retries"],
            ),
            (
                // Статистика ffmpeg завершается \r, а не \n
                "статистика ffmpeg режется по \\r",
                b"frame=   13 fps= 13 q=-1.0 size=      61KiB time=-00:00:00.46 bitrate=N/A speed=N/A elapsed=0:00:01.00    \rframe=  441 fps= 55\n",
                &["frame=   13 fps= 13 q=-1.0 size=      61KiB time=-00:00:00.46 bitrate=N/A speed=N/A elapsed=0:00:01.00    ", "frame=  441 fps= 55"],
            ),
        ];
        for (label, raw, want) in cases {
            let mut lines = Vec::new();
            read_lines(*raw, |l| {
                lines.push(l);
                true
            });
            assert_eq!(&lines, want, "{label}");
        }
    }

    #[test]
    fn отмена_убивает_процесс_сразу() {
        // sleep 30 молчит: без мгновенного убийства отмена ждала бы следующей строки вывода
        let cancel = Cancel::new();
        let c2 = cancel.clone();
        let t = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            c2.cancel();
        });
        let mut cmd = command("sleep");
        cmd.arg("30");
        let exit = run_streaming(cmd, &cancel, None, |_| {}).unwrap();
        assert!(exit.cancelled);
        assert!(t.elapsed() < Duration::from_secs(5), "отмена заняла {:?}", t.elapsed());
    }

    /// ffmpeg, ждущий сеть, SIGTERM не слышит — как и этот скрипт.
    #[cfg(unix)]
    #[test]
    fn отмена_не_ждёт_процесс_глухой_к_sigterm() {
        let cancel = Cancel::new();
        let c2 = cancel.clone();
        let mut cmd = command("sh");
        cmd.args(["-c", "trap '' TERM; echo ready; while :; do sleep 1; done"]);
        let started = Instant::now();
        let exit = run_streaming(cmd, &cancel, None, |_| c2.cancel()).unwrap();
        assert!(exit.cancelled);
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    }

    /// `set -m` уводит фоновый процесс в свою группу: сигнал его минует, а труба остаётся открытой.
    #[cfg(unix)]
    #[test]
    fn чужая_группа_с_нашей_трубой_не_держит_отмену() {
        let cancel = Cancel::new();
        let c2 = cancel.clone();
        let mut cmd = command("sh");
        cmd.args(["-c", "set -m; sleep 8 & echo ready; wait"]);
        let started = Instant::now();
        let exit = run_streaming(cmd, &cancel, None, |_| c2.cancel()).unwrap();
        assert!(exit.cancelled);
        assert!(started.elapsed() < PIPE_GRACE + Duration::from_secs(2), "{:?}", started.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn отменённое_до_запуска_не_работает() {
        let cancel = Cancel::new();
        cancel.cancel();
        let mut cmd = command("sleep");
        cmd.arg("30");
        let started = Instant::now();
        assert!(run_streaming(cmd, &cancel, None, |_| {}).unwrap().cancelled);
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn stderr_не_блокирует_stdout() {
        // 200 КБ в stderr — втрое больше трубы в 64 КБ
        let script = "i=0; while [ $i -lt 2000 ]; do printf '%0100d\\n' 0 1>&2; i=$((i+1)); done; echo done";
        let mut out = Vec::new();
        let mut cmd = command("sh");
        cmd.args(["-c", script]);
        let exit = run_streaming(cmd, &Cancel::new(), Some(Duration::from_secs(20)), |c| {
            if let Chunk::Out(l) = c {
                out.push(l);
            }
        })
        .unwrap();
        assert!(exit.success(), "{exit:?}");
        assert_eq!(out, vec!["done"]);
    }

    #[cfg(unix)]
    #[test]
    fn таймаут_срабатывает() {
        let mut cmd = command("sleep");
        cmd.arg("30");
        let exit = run_streaming(cmd, &Cancel::new(), Some(Duration::from_millis(300)), |_| {}).unwrap();
        assert!(exit.timed_out);
        assert!(!exit.success());
    }

    #[cfg(unix)]
    #[test]
    fn читатель_вывода_останавливает_процесс_сразу() {
        let mut cmd = command("sh");
        cmd.args(["-c", "echo a; echo b; sleep 30; echo c"]);
        let started = Instant::now();
        let mut seen = Vec::new();
        let exit = run_streaming_until(cmd, &Cancel::new(), Some(Duration::from_secs(60)), |c| {
            let Chunk::Out(l) = c else { return true };
            let stop = l == "b";
            seen.push(l);
            !stop
        })
        .unwrap();
        assert!(exit.stopped && !exit.timed_out && !exit.cancelled, "{exit:?}");
        assert!(!exit.success());
        assert_eq!(seen, vec!["a", "b"]);
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }
}
