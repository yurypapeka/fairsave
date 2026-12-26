//! Настройки окна — settings.json рядом с данными. Какие они бывают, знает окно (src/lib/settings.ts); здесь только
//! файл и те две, что нужны и без окна: язык меню и автообновление.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{fs, io};

use serde_json::{Map, Value};

use crate::files::write_atomic;
use crate::proc::lock;

pub type Values = Map<String, Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
}

pub struct Settings {
    path: PathBuf,
    values: Mutex<Values>,
}

impl Settings {
    /// Испорченный файл — как будто его нет.
    pub fn open(root: &Path) -> Self {
        let path = root.join("settings.json");
        let values = fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { path, values: Mutex::new(values) }
    }

    pub fn all(&self) -> Values {
        lock(&self.values).clone()
    }

    /// Новые значения в силе, даже если на диск не легли.
    pub fn save(&self, values: Values) -> io::Result<()> {
        let raw = serde_json::to_vec_pretty(&values)?;
        let mut now = lock(&self.values);
        *now = values;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        write_atomic(&self.path, &raw)
    }

    /// До первого запуска окна — английский: язык выбирает оно.
    pub fn language(&self) -> Lang {
        match lock(&self.values).get("language").and_then(Value::as_str) {
            Some("ru") => Lang::Ru,
            _ => Lang::En,
        }
    }

    pub fn auto_update(&self) -> bool {
        lock(&self.values).get("autoUpdate").and_then(Value::as_bool).unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;
    use serde_json::json;

    fn values(v: Value) -> Values {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn настройки_переживают_перезапуск() {
        let dir = scratch("settings");
        // Каталога данных до первой записи ещё нет
        let root = dir.join("data");
        let s = Settings::open(&root);
        assert_eq!((s.all(), s.language(), s.auto_update()), (Values::new(), Lang::En, true));
        let saved = values(json!({"language": "ru", "autoUpdate": false, "lastChoice": {"side": 1080}}));
        s.save(saved.clone()).unwrap();
        assert_eq!((s.language(), s.auto_update()), (Lang::Ru, false));
        let again = Settings::open(&root);
        assert_eq!((again.all(), again.language(), again.auto_update()), (saved, Lang::Ru, false));
    }

    #[test]
    fn испорченный_файл_как_будто_его_нет() {
        let dir = scratch("settings-junk");
        for junk in [&b"{"[..], b"[1]", b"null", br#"{"language": 5, "autoUpdate": "no"}"#] {
            fs::write(dir.join("settings.json"), junk).unwrap();
            let s = Settings::open(&dir);
            assert_eq!((s.language(), s.auto_update()), (Lang::En, true), "{}", String::from_utf8_lossy(junk));
        }
    }
}
