# ResumeHydra

**Your resume. Your device. Free.**

ResumeHydra is a free, local-first resume builder for Windows (x64), Linux (x64)
and macOS (Apple Silicon, arm64). It is one desktop app with the editor built
in: no separate server to start, no browser to open, no account and no
telemetry. Your resumes stay in a folder on your own computer.

![ResumeHydra editor with a live resume preview](screenshots/editor.png)

## Quick start

1. Install the app (see [Install](#install)).
2. Click **New resume**, or import a JSON Resume, DOCX or PDF file.
3. Write your resume. Changes save automatically. Use **Export** to save a copy.

AI help is optional. You can fill everything in by hand.

## Features

- **Free**: every feature is included. No paid plan, no account.
- **Local first**: your resumes stay in a folder on your own computer. Nothing
  is uploaded, and there is no Hydra server.
- **Private**: the app loads no third-party scripts or fonts and makes no
  outbound requests except the AI request you start yourself.
- **Optional AI help (bring your own key)**: connect Anthropic (Claude), OpenAI
  (Codex / GPT) or Google Gemini with your own API key. The agent suggests
  resume edits; you review the changes and click **Apply changes** or
  **Discard**. It can also rewrite your cover letter from the chosen template,
  your answers and your resume. You can skip it and fill everything in by hand.
- **Cover letter builder**: pick a template (Classic professional, Warm and
  personal, or Short and direct), fill in the blanks, and edit the letter text
  with a live preview. Use your current resume to fill contact details and
  experience. Export the letter as PDF, DOCX, Markdown, plain text or a web
  page.
- **Honest checks**: plain findings with the text they are about. No invented
  "ATS score".
- **Beginner guide**: the **Resume guide** button shows how to write a bullet
  (with several example lines), how to add more bullets and more entries, and
  how to tell when a resume is long enough. A **Resume length** card shows the
  current PDF page count. It advises stopping at 1 to 2 pages but never limits
  your length, entries or lines.
- **Your data out**: export PDF, DOCX, Markdown, plain text, a self-contained
  HTML page, a lossless backup, or JSON Resume. Where your system has a
  save-file dialog, each export opens it and confirms when the file is written,
  or shows an error if the write fails. Where the save dialog is not available,
  the app starts a download; check your browser's download folder to find the
  file. Resume and cover letter
  PDFs embed the fonts they use, so names and text with accent marks,
  Cyrillic, Chinese, Japanese or Korean letters stay readable and copyable.
  Characters the bundled fonts do not have (for example Arabic, Hebrew, Thai,
  Hindi (Devanagari) or emoji) appear as `?`; the app shows a warning when an
  export contains them. Import JSON Resume, a backup, DOCX, or a text-based
  PDF. PDF import is a best-effort draft; review it.

## Install

Download the file for your system from the
[Releases](https://github.com/MadeBySaints/resumehydra/releases) page:

- **Windows (x64)**: run `ResumeHydra_<version>_x64-setup.exe`. It installs for
  the current user (no administrator rights needed) and adds a Start menu
  shortcut.
- **Linux (x64)**: install the `.deb`, or run the `.AppImage`.
- **macOS (Apple Silicon, arm64)**: open the `.dmg` (its name includes `arm64`)
  and drag ResumeHydra to Applications. macOS builds are for Apple Silicon
  (arm64) only; Intel Macs are not supported.

The app is self-contained. The Windows installer also includes the Microsoft
WebView2 bootstrapper, which installs the web view if the computer does not
have it yet. The bootstrapper may need internet access to download WebView2 on
first install.

### Unsigned builds

The installers are not code-signed yet, so the system may show a warning:

- **Windows**: SmartScreen may show "Windows protected your PC". Click **More
  info**, then **Run anyway**.
- **macOS**: Gatekeeper may block the app. Right-click ResumeHydra in
  Applications and click **Open**. Or open **System Settings > Privacy &
  Security** and click **Open Anyway**.

If you do not want to bypass these warnings, build the app from source (see
[Build from source](#build-from-source)).

## How it works

ResumeHydra is a native window around the embedded editor. The window talks to
a small local-only service inside the same program, bound to `127.0.0.1` with a
port picked at start. You do not start a server and you do not open a browser.

Changes save automatically to the data folder. Where it lives:

| System | Default data folder |
|---|---|
| Windows | `%APPDATA%\ResumeHydra` |
| macOS | `~/Library/Application Support/ResumeHydra` |
| Linux | `$XDG_DATA_HOME/resumehydra` or `~/.local/share/resumehydra` |

Set the environment variable `RESUMESHYDRA_DATA_DIR` or pass
`--data-dir <folder>` to use another folder. The desktop app and
`resumehydra serve` both accept `--data-dir`. When no OS data folder is
available, the app uses `.resumehydra` in the current folder.

```
<data folder>/
  resumes/<id>.json                 one file per resume
  history/<id>/<time>.json          up to 30 copies, made before each overwrite
  cover_letter.json                 the saved cover letter draft
  ai.json                           optional AI provider, model and key
```

To back up, copy the whole folder. To move to another computer, copy the folder
there. Every resume file has `"format_version": 1`. Older files are migrated
automatically on load, and a file from a newer version is refused with a clear
message, never overwritten.

## AI assistant (bring your own key)

The AI assistant is optional. Without a saved key, everything in the app works
by hand and no request leaves your computer. The app is free, but your AI
provider may charge for API use.

1. Open **AI settings** in the top bar.
2. Pick a provider: Anthropic (Claude), OpenAI (Codex / GPT) or Google Gemini.
3. Check the model name (each provider has an editable default) and paste your
   own API key. Get a key from the provider if you do not have one:
   [Anthropic Console](https://console.anthropic.com/settings/keys),
   [OpenAI platform](https://platform.openai.com/api-keys) or
   [Google AI Studio](https://aistudio.google.com/app/apikey).
4. Save. The status in the AI assistant card changes to "Ready".

In the **AI assistant** card, type what you want (or click an example prompt)
and click **Ask AI**. The app sends your resume text, your instruction and,
when "hide my contact details" is ticked, `[hidden]` in place of your email,
phone, location and website (profiles are left out). It sends that request
only to the provider you chose, with the key you saved.

In the **Cover letter** builder, fill in the blanks and click **Rewrite with
AI**. The app sends the chosen template, your answers, your current draft and
your resume (with hidden contact details when the box is ticked). The rewritten
letter replaces the draft text; click **Undo rewrite** to go back.

The reply appears with the list of changes and **Apply changes** and
**Discard** buttons. Nothing changes in your resume until you click **Apply
changes**. If the proposal adds or changes numbers, employers, job titles,
dates, schools, degrees, certifications, projects, contact details or your
name, those facts are listed as flags and **Apply changes** stays disabled
until you confirm they are true.

![The AI assistant card below the live preview](screenshots/ai-assistant.png)

The key is kept only in `ai.json` in your data folder (file mode 0600 on Unix
and macOS). It is never shown in the app again and is not logged. Remove it any
time with **Remove saved key** in AI settings.

If a provider returns an error, the app shows a short message from the
provider (for example a rejected key or an unknown model). Check the key and
model name in AI settings and try again.

## Privacy and security

- The local service binds to `127.0.0.1` only and rejects other `Host` headers.
- The app makes no outbound request except an AI assistant call to the provider
  you configured, made when you click **Ask AI** or **Rewrite with AI**.
- The saved AI key is written only to `<data folder>/ai.json`, is never sent
  back to the window and is not logged. The key file is plain text, so keep your
  computer account secure.
- The editor is served with a strict Content Security Policy: same-origin
  scripts, styles and API calls only. No inline scripts, no CDN, no analytics.
- Request bodies have size limits; resume ids are validated before they become
  file names.
- Imported text is shown as text. The UI does not inject imported markup.
- Exported PDF and DOCX metadata use the name on the resume (or stay empty),
  never another author.

## Command line

The workspace also builds `resumehydra`, a command-line tool and local web
server for working with resume files without the window:

```text
resumehydra serve [--data-dir DIR] [--port PORT]   run the local web app for a browser
resumehydra version                                 app version and format version
resumehydra new <file> [--title T]                  create an empty resume file
resumehydra info <file>                             summary of a resume file
resumehydra check <file> [--json]                   run the checks, print findings
resumehydra migrate <file> [--write]                update an older file (--write keeps .bak)
resumehydra export <file> --format <FORMAT> [--out PATH]
resumehydra import <file.json|file.docx|file.pdf> [--out PATH]
```

`--format` is one of `pdf`, `docx`, `md`, `txt`, `html`, `json` (ResumeHydra
backup) or `jsonresume`. Exports go next to the input file unless `--out` is
given.

## Build from source

You need Rust 1.92 or newer. The desktop app uses Tauri 2.

Install the platform prerequisites first:

- **Linux (Debian or Ubuntu)**: install the desktop build libraries:

  ```bash
  sudo apt-get install -y build-essential libssl-dev curl wget file \
    libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
    librsvg2-dev libxdo-dev patchelf
  ```

- **Windows**: install Microsoft C++ Build Tools (MSVC) with the Windows SDK.
  To run the desktop binary built with Cargo, install the Microsoft Edge
  WebView2 Runtime.
- **macOS**: install the Xcode Command Line Tools (`xcode-select --install`).
  Desktop builds are for Apple Silicon (arm64).

The first build needs network access to download crates and build tools.

```bash
cargo build --release --locked
# command line: target/release/resumehydra (resumehydra.exe on Windows)
# desktop binary: target/release/resumehydra-desktop (resumehydra-desktop.exe on Windows)
```

Run the app or the command line from the build output:

```bash
./target/release/resumehydra-desktop
./target/release/resumehydra --help
```

Or run the desktop app with Cargo:

```bash
cargo run --release --locked -p resumehydra-desktop
```

To make the Windows installer:

```bash
cargo install tauri-cli --version "^2" --locked
cargo tauri build --bundles nsis
# installer: target/release/bundle/nsis/ResumeHydra_<version>_x64-setup.exe
```

On Linux use `--bundles deb,appimage`; on macOS use `--bundles app,dmg`.

The app icons are in `src-tauri/icons/`. The OFL font license texts are in
`crates/resumehydra-core/assets/fonts/` and are included in the app bundle.

## Tests

```bash
cargo test --workspace --locked
node --check crates/resumehydra-cli/web/app.js
node --check crates/resumehydra-cli/web/cover.js
```

The two `node --check` commands need Node.js. The PDF text-extraction tests
need `pdftotext` with `-enc UTF-8` support (from Xpdf, or `poppler-utils` on
Debian/Ubuntu). If `pdftotext` is not installed, those tests skip with a short
message. CI installs it on Linux.

All people in the tests and sample data are invented.

## Project layout

```
crates/resumehydra-core/   resume model, checks, imports and exports (PDF, DOCX, HTML, ...)
crates/resumehydra-cli/    command line, local service, store, AI providers, web editor
src-tauri/                 desktop window and installer settings
screenshots/               pictures used in this README
.github/workflows/         CI and release builds
```

## License

MIT. See [LICENSE](LICENSE).

Third-party crates used directly: `serde`, `serde_json`, `chrono`, `clap`,
`tiny_http`, `ureq`, `ttf-parser`, `subsetter` (MIT OR Apache-2.0), `uuid`
(Apache-2.0 OR MIT), `zip` (MIT), `roxmltree` (MIT OR Apache-2.0),
`pdf-extract` (MIT), `tauri-build` (MIT OR Apache-2.0), and the Tauri 2 crates
(MIT OR Apache-2.0). `Cargo.lock` pins every transitive dependency.

PDF export bundles subsets of the Noto Sans, Noto Sans SC and Noto Sans KR
fonts from Google Fonts. They are licensed under the SIL Open Font License 1.1;
the license texts are in `crates/resumehydra-core/assets/fonts/` and are
included with the app. The editor uses fonts already on the computer.
