//! Отладочный прогон окна (src/lib/e2e.ts): сценарий — из FAIRSAVE_E2E, строки «[e2e] …» — в stdout и, если задан
//! FAIRSAVE_E2E_LOG, в этот файл: stdout приложения из Finder не виден. В релиз не попадает.

use std::io::Write;

/// Что окну сделать без рук, JSON.
#[tauri::command]
pub fn e2e_script() -> Option<serde_json::Value> {
    serde_json::from_str(&std::env::var("FAIRSAVE_E2E").ok()?).ok()
}

#[tauri::command]
pub fn e2e_log(line: String) {
    log(&line);
}

pub fn log(line: &str) {
    println!("[e2e] {line}");
    if let Some(path) = std::env::var_os("FAIRSAVE_E2E_LOG") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "[e2e] {line}");
        }
    }
}
