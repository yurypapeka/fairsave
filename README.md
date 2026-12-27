# FairSave

A desktop app for downloading video and audio from YouTube and
[the other sites](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md)
[yt-dlp](https://github.com/yt-dlp/yt-dlp) supports. macOS 12.3+ and Windows. There is no sign-in yet, so sites that
need one, such as Vimeo and Reddit, don't work.

> Early development. It is tested on macOS; on Windows it has only run on GitHub's test machines so far (Windows Server
> 2025 and Windows 11 on ARM).

## What it does differently

- **Honest quality.** Each resolution lists its codecs with bitrate and size, and the presets take the best one for
  each: yt-dlp's default, AV1, gives 4K60 about half the data of VP9. AI-upscaled formats are marked, the original
  audio wins over auto-dubs, and no preset picks either.
- **Files that open.** Final Cut opens neither VP9 nor AV1, and Resolve doesn't open `.webm`. Where the site has no
  H.264 (1440p and 4K on YouTube), the Mac app can convert to HEVC on the hardware encoder.
- **Failures explained.** Each of 35 kinds of failure gets one sentence and at most one action. When the extractor
  is out of date, FairSave updates yt-dlp and tries once more.
- **Trimming** with chapters and subtitles cut to the section, SponsorBlock segments as chapters, a free-space check
  before the download starts.

## Installing

Take the latest version from [Releases](https://github.com/yurypapeka/fairsave/releases/latest): the `.dmg` for macOS,
the `-setup.exe` for Windows (`x64` for most PCs, `arm64` for ARM ones). FairSave has no paid Apple or Microsoft
certificate, so the system stops it the first time:

- **macOS:** drag FairSave to Applications and open it, then go to System Settings → Privacy & Security and click
  "Open Anyway".
- **Windows:** in the SmartScreen window click "More info", then "Run anyway". If Smart App Control is on, Windows
  blocks FairSave and the tools it downloads.

After that it updates itself; you can turn that off in Settings.

## How it works

A Tauri 2 app: React and Mantine for the window, Rust for everything else. The tools aren't bundled:

- **yt-dlp** is downloaded from its own releases on first launch and kept up to date, checked against the yt-dlp
  GPG key built into the app.
- **FFmpeg** (an LGPL build) and **Deno** come from [fairsave-tools](https://github.com/FairSave/fairsave-tools)
  through a manifest signed with FairSave's minisign keys. The FFmpeg sources and build scripts are published there.

## Building

You need Rust 1.94+, Node.js 22.12+ or 24+, and pnpm; on macOS, Xcode Command Line Tools (with the full Xcode 26 or
later the bundle also gets its Liquid Glass icon); on Windows, the
[Tauri prerequisites](https://tauri.app/start/prerequisites/).

```sh
pnpm install
pnpm tauri dev      # the app with hot reload
pnpm tauri build    # app bundle and installer
pnpm check          # types, lint, formatting, front-end tests
cd src-tauri && cargo test
```

`depctl` runs the same engine from a terminal, e.g. `cargo run --bin depctl -- probe <url>`. Developer notes, in
Russian: [CLAUDE.md](CLAUDE.md).

Checks run on macOS and Windows for every push. A release is built by the `release` workflow: the version comes from
`src-tauri/Cargo.toml`, the notes from [CHANGELOG.md](CHANGELOG.md).

## Something doesn't work?

Settings → "Report a problem" opens an issue with the versions filled in; the link under an error log adds the log too.

## Security

Found a vulnerability? Report it privately: the Security tab of this repository, "Report a vulnerability".

## Support

FairSave is free. If it saved you time, you can [buy me a coffee](https://buymeacoffee.com/yurypapeka).

## License

Copyright © 2026 Yury Papeka. FairSave is free software under the [GNU General Public License v3.0 or later](LICENSE).
The FairSave name and icon aren't covered by it: a fork needs its own.

The libraries inside the app and their licenses are listed in Settings → "About and licenses".

yt-dlp, FFmpeg and Deno aren't part of the app: it downloads them on first launch and runs them as separate programs.
Their licenses: yt-dlp, the Unlicense (its official builds include GPL components); FFmpeg, LGPL (2.1 or later on
macOS, 3 on Windows); Deno, MIT.

FairSave isn't affiliated with YouTube, Google or any other site it downloads from. Download only what you have the
right to.
