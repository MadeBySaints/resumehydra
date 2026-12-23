//! ResumeHydra desktop window. Starts the local server inside this process
//! (loopback only) and shows the embedded editor in a native window, so the
//! app is one self-contained program: no separate server to start and no
//! browser to open.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use tauri::{Url, WebviewUrl, WebviewWindowBuilder};

fn main() {
    let (data_dir, port) = parse_args();
    let data_dir = data_dir.unwrap_or_else(resumehydra::store::default_data_dir);

    tauri::Builder::default()
        .setup(move |app| {
            let port = resumehydra::server::start_in_process(data_dir.clone(), port)
                .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
            let url: Url = format!("http://127.0.0.1:{port}/")
                .parse()
                .map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("bad local address: {e}"),
                    )
                })?;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("ResumeHydra")
                .inner_size(1280.0, 900.0)
                .min_inner_size(960.0, 600.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ResumeHydra");
}

/// Optional options: `--data-dir DIR` (or `--data-dir=DIR`) and `--port N`.
/// Without them the data folder is the per-user default and the port is
/// picked by the operating system.
fn parse_args() -> (Option<PathBuf>, u16) {
    let mut data_dir = None;
    let mut port = 0u16;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            data_dir = args.next().map(PathBuf::from);
        } else if let Some(value) = arg.strip_prefix("--data-dir=") {
            data_dir = Some(PathBuf::from(value));
        } else if arg == "--port" {
            port = args.next().and_then(|value| value.parse().ok()).unwrap_or(0);
        } else if let Some(value) = arg.strip_prefix("--port=") {
            port = value.parse().unwrap_or(0);
        }
    }
    (data_dir, port)
}
