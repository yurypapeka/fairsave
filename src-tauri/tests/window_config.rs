//! Окно по умолчанию. Высота — типичной форме YouTube без прокрутки; на Windows окно шире:
//! рядом с полем ссылки шестерёнка и «Угостить кофе», и русскому плейсхолдеру нужно 446 px.
//!
//! tauri.windows.conf.json накладывается на tauri.conf.json как JSON Merge Patch и массив
//! окон заменяет целиком: всё, кроме ширины, обязано совпадать.

fn window(raw: &str) -> serde_json::Map<String, serde_json::Value> {
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    let windows = v["app"]["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1, "одно окно");
    windows[0].as_object().unwrap().clone()
}

#[test]
fn окно_windows_то_же_кроме_ширины() {
    let mut base = window(include_str!("../tauri.conf.json"));
    let mut win = window(include_str!("../tauri.windows.conf.json"));
    assert_eq!(base.remove("width"), Some(400.into()));
    assert_eq!(win.remove("width"), Some(448.into()));
    assert_eq!(win, base, "tauri.windows.conf.json разошёлся с tauri.conf.json");
}

#[test]
fn размер_по_умолчанию_не_меньше_минимума() {
    let base = window(include_str!("../tauri.conf.json"));
    assert_eq!(base["height"], 624);
    let (min_w, min_h) = (base["minWidth"].as_f64().unwrap(), base["minHeight"].as_f64().unwrap());
    assert!(base["height"].as_f64().unwrap() >= min_h && base["width"].as_f64().unwrap() >= min_w);
    // winsize::MIN держит тот же минимум для сохранённого размера
    assert_eq!((fairsave_lib::winsize::MIN.width, fairsave_lib::winsize::MIN.height), (min_w, min_h));
}
