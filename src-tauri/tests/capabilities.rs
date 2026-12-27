//! Права окна и CSP — то, что может сделать чужой скрипт, если попадёт в окно: оно рисует метаданные с сайтов,
//! вторая линия обороны нужна.

/// Каждое право — вызов, который делает само окно (src/lib/api.ts). Своего хранилища, файлов и процессов у него нет:
/// настройки, открытие и показ файла — команды бэкенда.
#[test]
fn у_окна_только_те_права_которыми_оно_пользуется() {
    let conf: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
    let allowed = serde_json::json!([
        "core:app:allow-version",
        "core:event:allow-listen",
        "core:event:allow-unlisten",
        "core:path:allow-resolve-directory",
        "core:window:allow-start-dragging",
        // Двойной щелчок по полосе заголовка на macOS
        "core:window:allow-internal-toggle-maximize",
        "core:window:allow-set-progress-bar",
        // «Скопировать» пишет через navigator.clipboard: право записи дало бы менять буфер без жеста
        "clipboard-manager:allow-read-text",
        "dialog:allow-open",
        {
            "identifier": "opener:allow-open-url",
            // Исходники и лицензии компонентов и библиотек, страница выпуска, «Угостить кофе»
            "allow": [
                {"url": "https://github.com/*"},
                {"url": "https://ffmpeg.org/*"},
                {"url": "https://buymeacoffee.com/*"},
                {"url": "https://crates.io/*"},
                {"url": "https://www.npmjs.com/*"}
            ]
        }
    ]);
    assert_eq!(conf["permissions"], allowed);
}

#[test]
fn csp_задана_и_не_пускает_чужой_код_и_утечку() {
    // Без CSP внедрённый скрипт отправил бы данные куда угодно (new Image().src, fetch).
    let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let csp = conf["app"]["security"]["csp"].as_str().expect("CSP задана");
    let directive = |name: &str| {
        csp.split(';')
            .map(str::trim)
            .find_map(|d| d.strip_prefix(name).filter(|rest| rest.starts_with(' ')).map(str::trim))
            .unwrap_or_else(|| panic!("нет {name} в {csp}"))
            .to_owned()
    };
    assert_eq!(directive("default-src"), "'self'");
    assert_eq!(directive("script-src"), "'self'", "только свой бандл: ни inline, ни eval");
    // IPC Tauri: ipc://localhost на macOS, http://ipc.localhost на Windows — и всё
    assert_eq!(directive("connect-src"), "ipc: http://ipc.localhost");
    // Значок сайта приходит от бэкенда как data:; Mantine пишет стили в <style>
    assert_eq!(directive("img-src"), "'self' data:");
    assert_eq!(directive("style-src"), "'self' 'unsafe-inline'");
    for (d, v) in [("object-src", "'none'"), ("base-uri", "'none'"), ("frame-src", "'none'"), ("form-action", "'none'")]
    {
        assert_eq!(directive(d), v);
    }
}
