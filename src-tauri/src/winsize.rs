//! Размер окна между запусками.
//!
//! Не tauri-plugin-window-state: он хранит физические пиксели и с экраном не сверяется —
//! окно, растянутое на Retina, на мониторе 1× открылось бы вдвое больше. Здесь — логические
//! точки, подогнанные под рабочую область экрана; положение не храним.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{LogicalSize, Runtime, WebviewWindow, Window};

/// Файл рядом с данными приложения (Dirs::root).
pub const FILE: &str = "window.json";

/// Как minWidth/minHeight в tauri.conf.json.
pub const MIN: Size = Size { width: 360.0, height: 600.0 };

/// Сколько тишины после последнего изменения размера, прежде чем записать.
const SETTLE: Duration = Duration::from_millis(500);

/// Внутренний размер окна в логических точках.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    fn sane(self) -> bool {
        self.width.is_finite() && self.height.is_finite() && self.width > 0.0 && self.height > 0.0
    }
}

/// Сохранённый размер; испорченный руками файл — как будто его нет.
pub fn load(dir: &Path) -> Option<Size> {
    let raw = std::fs::read(dir.join(FILE)).ok()?;
    serde_json::from_slice::<Size>(&raw).ok().filter(|s| s.sane())
}

/// Записать целиком или никак: окно, закрытое посреди записи, не оставит полфайла.
pub fn save(dir: &Path, size: Size) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::files::write_atomic(&dir.join(FILE), &serde_json::to_vec(&size)?)
}

/// Какой размер поставить при запуске: сохранённый, но не меньше минимума окна и не
/// больше места на экране (растянули на большом мониторе — открыли на ноутбуке).
pub fn fit(saved: Size, room: Size) -> Size {
    Size {
        width: saved.width.clamp(MIN.width, room.width.max(MIN.width)),
        height: saved.height.clamp(MIN.height, room.height.max(MIN.height)),
    }
}

/// При запуске: сохранённый размер — и снова посередине экрана. Место — рабочая область
/// экрана минус рамка окна: на Windows заголовок родной, и внутренний размер меньше внешнего.
pub fn restore<R: Runtime>(window: &WebviewWindow<R>, dir: &Path) {
    let Some(saved) = load(dir) else { return };
    let room = room_for(window).unwrap_or(Size { width: f64::INFINITY, height: f64::INFINITY });
    let size = fit(saved, room);
    let _ = window.set_size(LogicalSize::new(size.width, size.height));
    let _ = window.center();
}

fn room_for<R: Runtime>(window: &WebviewWindow<R>) -> Option<Size> {
    let monitor = window.current_monitor().ok()??;
    let scale = monitor.scale_factor();
    let area = monitor.work_area().size.to_logical::<f64>(scale);
    let outer = window.outer_size().ok()?.to_logical::<f64>(scale);
    let inner = window.inner_size().ok()?.to_logical::<f64>(scale);
    Some(Size {
        width: area.width - (outer.width - inner.width).max(0.0),
        height: area.height - (outer.height - inner.height).max(0.0),
    })
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Окно поменяло размер — записать, когда тянуть перестали (SETTLE тишины), а не на
/// выходе: `tauri dev`, остановленный Ctrl+C, выхода не видит. Полный экран, развёрнутое
/// и свёрнутое окно — не его размер: их не запоминаем.
pub fn remember<R: Runtime>(window: &Window<R>, dir: PathBuf) {
    let off = |r: tauri::Result<bool>| r.unwrap_or(true);
    if off(window.is_fullscreen()) || off(window.is_maximized()) || off(window.is_minimized()) {
        return;
    }
    let (Ok(scale), Ok(inner)) = (window.scale_factor(), window.inner_size()) else {
        return;
    };
    let logical = inner.to_logical::<f64>(scale);
    let size = Size { width: logical.width, height: logical.height };
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        if GENERATION.load(Ordering::SeqCst) == generation {
            if let Err(e) = save(&dir, size) {
                eprintln!("[fairsave] window size not saved: {e}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    #[test]
    fn размер_окна_переживает_перезапуск() {
        let dir = scratch("winsize-roundtrip");
        assert_eq!(load(&dir), None, "первый запуск — размер из конфигурации");
        save(&dir, Size { width: 420.0, height: 731.5 }).unwrap();
        assert_eq!(load(&dir), Some(Size { width: 420.0, height: 731.5 }));
        assert!(!dir.join(format!("{FILE}.tmp")).exists());
        // Испорченный руками файл — как будто его нет
        for junk in
            [&b"{"[..], br#"{"width":"wide","height":700}"#, br#"{"width":-5,"height":700}"#, br#"{"width":400}"#]
        {
            std::fs::write(dir.join(FILE), junk).unwrap();
            assert_eq!(load(&dir), None, "{}", String::from_utf8_lossy(junk));
        }
    }

    #[test]
    fn размер_подгоняется_под_экран() {
        let laptop = Size { width: 1512.0, height: 944.0 };
        // Обычный случай — как сохранили
        let saved = Size { width: 400.0, height: 720.0 };
        assert_eq!(fit(saved, laptop), saved);
        // Растянули на внешнем мониторе во всю высоту — на ноутбуке не уходит за край
        assert_eq!(fit(Size { width: 400.0, height: 1400.0 }, laptop), Size { width: 400.0, height: 944.0 });
        // Меньше минимума окна не бывает
        assert_eq!(fit(Size { width: 200.0, height: 300.0 }, laptop), MIN);
        // Экран меньше минимума — минимум (macOS сам не даст окну стать меньше)
        assert_eq!(fit(Size { width: 400.0, height: 700.0 }, Size { width: 300.0, height: 500.0 }), MIN);
        // Экран неизвестен — только минимум
        let inf = Size { width: f64::INFINITY, height: f64::INFINITY };
        assert_eq!(fit(Size { width: 900.0, height: 1200.0 }, inf), Size { width: 900.0, height: 1200.0 });
    }
}
