//! Откуда брать управляемые компоненты (ffmpeg + ffprobe, deno) и чему верить.
//!
//! Всё вкомпилировано, а не читается из настроек или окружения: ключ, пришедший
//! снаружи, замыкает цепочку доверия саму на себя. Ключ и адрес из окружения
//! принимает только отладочная сборка (`cfg(debug_assertions)`).

use crate::manifest::{ManifestError, Trust};

struct ToolsConfig {
    /// Где лежит подписанный манифест — по порядку, первый ответивший.
    /// Рядом обязан лежать `<url>.minisig`.
    manifest_urls: &'static [&'static str],
    /// Публичные ключи minisign, base64 (вторая строка файла .pub, «RWQ…»).
    /// Два: ключ CI и офлайн-запасной — потеря одного не останавливает обновления.
    pinned_keys: &'static [&'static str],
    /// Откуда разрешено качать архивы: начала URL до «/» включительно. Хоста мало:
    /// «github.com» пустил бы любой репозиторий.
    allowed_urls: &'static [&'static str],
    /// Пол serial: манифест старше того, что был опубликован к выходу этой
    /// версии приложения, не принимается даже при первом запуске.
    min_serial: u64,
}

// Поле в поле совпадает с ci/trust.json издателя (fairsave-tools/README.md).
// pinned_keys: первый — ключ CI (ID 69A4EB1E71E50635), второй — офлайн-резервный
// (ID EAC79B02E14AAF7E). Новый ключ сначала выходит с приложением и только потом
// подписывает: ключа, которого в них нет, выпущенные версии не примут. Так же и с новым
// адресом в allowed_urls.
const PRODUCTION: ToolsConfig = ToolsConfig {
    manifest_urls: &["https://github.com/FairSave/fairsave-tools/releases/latest/download/tools-manifest.json"],
    pinned_keys: &[
        "RWQ1BuVxHuukaUXAY6lQV5hloSI1+BKnudZ9s45JymrUBbOcWQifzjN2",
        "RWR+r0rhApvH6vPDArEnDx304CeIz1geqUMPBXJzkjcobIpCq8D4C9bx",
    ],
    allowed_urls: &[
        "https://github.com/FairSave/fairsave-tools/releases/download/",
        "https://github.com/denoland/deno/releases/download/",
        // Сборки BtbN: переехали в свою организацию, старый адрес перенаправляет туда
        "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/",
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/",
    ],
    min_serial: 1,
};

/// Конфигурация, действующая в этом процессе.
#[derive(Debug, Clone)]
pub struct Active {
    pub manifest_urls: Vec<String>,
    pub trust: Trust,
    /// Отладочная конфигурация (ключ dev): только для журналов и depctl.
    pub dev: bool,
}

impl ToolsConfig {
    fn activate(&self) -> Result<Active, ManifestError> {
        Ok(Active {
            manifest_urls: self.manifest_urls.iter().map(|s| s.to_string()).collect(),
            trust: Trust::new(self.pinned_keys, self.min_serial, self.allowed_urls)?,
            dev: false,
        })
    }
}

/// Действующая конфигурация: релизная, а в отладочной сборке — ещё и dev из окружения.
pub fn active() -> Active {
    #[cfg(debug_assertions)]
    if let Some(dev) = dev::from_env() {
        return dev;
    }
    // Битый ключ — ошибка сборки: её ловит тест `релизная_конфигурация_собирается`
    PRODUCTION.activate().expect("вкомпилированные ключи читаются")
}

/// Отладка: локальный издатель (fairsave-tools/local) с ключом dev.
/// В релизную сборку не попадает ни ключ, ни имя переменной окружения.
#[cfg(debug_assertions)]
pub mod dev {
    use super::Active;
    use crate::manifest::Trust;

    /// Публичный ключ dev: его секретная половина не секрет, поэтому только debug.
    pub const DEV_PUBLIC_KEY: &str = "RWQwHo4Zr4yDDsNmyDV5eZaBEiLyUcugcD3E7OjdD4ou30tvvab+CvnR";

    /// deno и в dev-манифесте качается с upstream.
    const DENO_UPSTREAM: &str = "https://github.com/denoland/deno/releases/download/";

    /// FAIRSAVE_TOOLS_MANIFEST=<url манифеста>: архивы разрешены с того же адреса
    /// (схема + хост + порт), но только с 127.0.0.1 — и с upstream deno.
    pub fn from_env() -> Option<Active> {
        let url = std::env::var("FAIRSAVE_TOOLS_MANIFEST").ok().filter(|u| !u.trim().is_empty())?;
        config_for(url.trim())
    }

    pub fn config_for(url: &str) -> Option<Active> {
        let origin = origin_of(url)?;
        if !origin.starts_with("http://127.0.0.1:") && !origin.starts_with("http://localhost:") {
            eprintln!("[fairsave] dev tools manifest must be served from 127.0.0.1: {url}");
            return None;
        }
        let trust = Trust::new(&[DEV_PUBLIC_KEY], 1, &[origin.as_str(), DENO_UPSTREAM]).ok()?;
        Some(Active { manifest_urls: vec![url.to_owned()], trust, dev: true })
    }

    /// «http://127.0.0.1:8765/tools-manifest.json» → «http://127.0.0.1:8765/».
    fn origin_of(url: &str) -> Option<String> {
        let (scheme, rest) = url.split_once("://")?;
        let host = rest.split('/').next().filter(|h| !h.is_empty() && !h.contains('@'))?;
        Some(format!("{scheme}://{host}/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn релизная_конфигурация_собирается() {
        let c = PRODUCTION;
        let a = c.activate().expect("вкомпилированные ключи обязаны читаться");
        assert!(c.pinned_keys.len() >= 2, "ключ CI и запасной");
        assert!(c.allowed_urls.iter().all(|p| p.starts_with("https://") && p.ends_with('/')));
        assert!(c.manifest_urls.iter().all(|u| u.starts_with("https://")));
        assert!(!a.dev);
    }

    #[test]
    fn релизная_конфигурация_пускает_только_свои_выпуски() {
        let a = PRODUCTION.activate().unwrap();
        let ok = [
            "https://github.com/FairSave/fairsave-tools/releases/download/tools-1/ffmpeg-9.1-fs1-macos-aarch64.zip",
            "https://github.com/denoland/deno/releases/download/v2.9.8/deno-aarch64-apple-darwin.zip",
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n9.1-7-gb19b76de55-win64-lgpl-shared-9.1.zip",
            "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n9.1-7-gb19b76de55-win64-lgpl-shared-9.1.zip",
        ];
        for url in ok {
            assert!(a.trust.url_allowed(url), "{url}");
        }
        let refused = [
            "https://github.com/FairSave/other/releases/download/tools-1/ffmpeg.zip",
            "https://github.com/someone/fairsave-tools/releases/download/tools-1/ffmpeg.zip",
            "http://github.com/FairSave/fairsave-tools/releases/download/tools-1/ffmpeg.zip",
            "https://github.com/FairSave/fairsave-tools/archive/refs/heads/main.zip",
            "https://objects.githubusercontent.com/github-production-release-asset/1/ffmpeg.zip",
        ];
        for url in refused {
            assert!(!a.trust.url_allowed(url), "{url}");
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_разрешает_только_свой_адрес_и_upstream_deno() {
        let a = dev::config_for("http://127.0.0.1:8765/tools-manifest.json").unwrap();
        assert!(a.dev);
        assert!(a.trust.url_allowed("http://127.0.0.1:8765/ffmpeg-9.0.2-fs11-static-macos-aarch64.zip"));
        assert!(a
            .trust
            .url_allowed("https://github.com/denoland/deno/releases/download/v2.9.7/deno-aarch64-apple-darwin.zip"));
        assert!(!a.trust.url_allowed("http://127.0.0.1:9999/x.zip"), "другой порт — другой сервер");
        assert!(!a.trust.url_allowed("https://github.com/someone/else/releases/download/x.zip"));
        assert!(dev::config_for("https://example.com/tools-manifest.json").is_none());
        assert!(dev::config_for("http://127.0.0.1:8765@evil.example.com/m.json").is_none());
    }
}
