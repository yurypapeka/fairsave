//! Название и версия системы — для сообщения о проблеме.

/// «macOS 27.2.0 aarch64», «Windows 10.0.26100 x86_64»: у Windows 11 версия тоже 10.0, отличает её номер сборки.
pub fn version() -> String {
    format!("{} {}", platform(), std::env::consts::ARCH)
}

#[cfg(target_os = "macos")]
fn platform() -> String {
    let v = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    format!("macOS {}.{}.{}", v.majorVersion, v.minorVersion, v.patchVersion)
}

#[cfg(windows)]
fn platform() -> String {
    let v = windows_version::OsVersion::current();
    format!("Windows {}.{}.{}", v.major, v.minor, v.build)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform() -> String {
    std::env::consts::OS.into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn версия_системы_названа_целиком() {
        let version = super::version();
        let words: Vec<&str> = version.split(' ').collect();
        assert_eq!(words[0], if cfg!(windows) { "Windows" } else { "macOS" }, "{version}");
        assert!(
            words[1].split('.').count() == 3 && words[1].starts_with(|c: char| ('1'..='9').contains(&c)),
            "{version}"
        );
        assert_eq!(words[2], std::env::consts::ARCH);
    }
}
