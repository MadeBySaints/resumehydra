//! The local web server: serves the embedded web UI and a small JSON API
//! on 127.0.0.1 only. No CORS, no telemetry. The only outbound request is an
//! AI assistant call to the provider the user configured with their own key.

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

use serde::Serialize;
use tiny_http::{Header, Request, Response, Server};

use resumehydra_core::checks;
use resumehydra_core::cover;
use resumehydra_core::export::cover_letter::{self as cover_export, CoverFormat};
use resumehydra_core::export::{self, Format};
use resumehydra_core::import;
use resumehydra_core::model::{ResumeDocument, FORMAT_VERSION};
use resumehydra_core::version;

use crate::ai;
use crate::cover_store;
use crate::store::{validate_id, Store};

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const COVER_JS: &str = include_str!("../web/cover.js");
const STYLE_CSS: &str = include_str!("../web/style.css");

const MAX_JSON_BODY: usize = 2 * 1024 * 1024;
const MAX_IMPORT_BODY: usize = 10 * 1024 * 1024;
/// Most requests handled at the same time. AI calls can take up to two minutes;
/// other requests keep working while a few of them run.
const MAX_INFLIGHT: usize = 8;

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

type Body = Response<Cursor<Vec<u8>>>;

struct Log {
    method: String,
    path: String,
    status: u16,
}

/// A small counting semaphore with a fixed number of in-flight slots.
struct Inflight {
    available: Mutex<usize>,
    condvar: Condvar,
}

impl Inflight {
    fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            available: Mutex::new(limit.max(1)),
            condvar: Condvar::new(),
        })
    }

    /// Wait for a free slot. The returned guard gives the slot back on drop,
    /// also when the request thread panics.
    fn acquire(self: &Arc<Self>) -> InflightGuard {
        let mut available = self
            .available
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        while *available == 0 {
            available = self
                .condvar
                .wait(available)
                .unwrap_or_else(|poison| poison.into_inner());
        }
        *available -= 1;
        InflightGuard {
            inflight: Arc::clone(self),
        }
    }
}

struct InflightGuard {
    inflight: Arc<Inflight>,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        let mut available = self
            .inflight
            .available
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *available += 1;
        self.inflight.condvar.notify_one();
    }
}

/// Run one task on its own thread within the in-flight limit. The caller waits
/// for a free slot first, so the queue stays bounded. If the thread cannot be
/// started, the slot is released and the error is returned.
fn spawn_bounded<F>(limiter: &Arc<Inflight>, run: F) -> std::io::Result<()>
where
    F: FnOnce() + Send + 'static,
{
    let permit = limiter.acquire();
    std::thread::Builder::new()
        .name("resumehydra-request".into())
        .spawn(move || {
            let _permit = permit;
            run();
        })
        .map(|_| ())
}

/// Run the local server until the process is stopped.
/// Binds 127.0.0.1 only. Port 0 lets the OS pick a free port.
pub fn serve(data_dir: PathBuf, port: u16) -> Result<(), String> {
    let (store, server, actual_port) = bind(data_dir, port)?;
    println!(
        "ResumeHydra {} is running at http://127.0.0.1:{actual_port}/",
        env!("CARGO_PKG_VERSION")
    );
    println!("Data folder: {}", store.root().display());
    println!("Open the address in a browser. Press Ctrl+C to stop.");
    let _ = std::io::stdout().flush();

    let store = Arc::new(store);
    let limiter = Inflight::new(MAX_INFLIGHT);
    for request in server.incoming_requests() {
        let store = Arc::clone(&store);
        let limiter = Arc::clone(&limiter);
        let result = spawn_bounded(&limiter, move || {
            let log = handle(&store, actual_port, request);
            println!("{} {} -> {}", log.method, log.path, log.status);
            let _ = std::io::stdout().flush();
        });
        if let Err(e) = result {
            eprintln!("cannot handle the request: {e}");
            let _ = std::io::stderr().flush();
        }
    }
    Ok(())
}

/// Start the local server on a background thread inside this process and
/// return the port it listens on. The desktop app uses this so the whole app
/// is one self-contained program with no separate server to start.
pub fn start_in_process(data_dir: PathBuf, port: u16) -> Result<u16, String> {
    let (store, server, actual_port) = bind(data_dir, port)?;
    std::thread::Builder::new()
        .name("resumehydra-local-server".into())
        .spawn(move || {
            let store = Arc::new(store);
            let limiter = Inflight::new(MAX_INFLIGHT);
            for request in server.incoming_requests() {
                let store = Arc::clone(&store);
                let limiter = Arc::clone(&limiter);
                if let Err(e) = spawn_bounded(&limiter, move || {
                    let _log = handle(&store, actual_port, request);
                }) {
                    eprintln!("cannot handle the request: {e}");
                    let _ = std::io::stderr().flush();
                }
            }
        })
        .map_err(|e| format!("cannot start the local server thread: {e}"))?;
    Ok(actual_port)
}

fn bind(data_dir: PathBuf, port: u16) -> Result<(Store, Server, u16), String> {
    let store = Store::open(data_dir)?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("cannot listen on 127.0.0.1:{port}: {e}"))?;
    let actual_port = listener
        .local_addr()
        .map_err(|e| format!("cannot read the local address: {e}"))?
        .port();
    let server = Server::from_listener(listener, None)
        .map_err(|e| format!("cannot start the local server: {e}"))?;
    Ok((store, server, actual_port))
}

fn handle(store: &Store, port: u16, request: Request) -> Log {
    let method = request.method().as_str().to_ascii_uppercase();
    let raw_url = request.url().to_string();
    let log_path = raw_url.split('?').next().unwrap_or("").to_string();
    let status = route(store, port, &raw_url, request);
    Log {
        method,
        path: log_path,
        status,
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid response header")
}

fn base_headers(response: Body) -> Body {
    response
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("Referrer-Policy", "no-referrer"))
        .with_header(header("Content-Security-Policy", CSP))
        .with_header(header("Cache-Control", "no-store"))
}

fn respond(
    request: Request,
    status: u16,
    content_type: &str,
    body: Vec<u8>,
    extra: Option<(&str, &str)>,
) -> u16 {
    let mut response = base_headers(
        Response::from_data(body)
            .with_status_code(status)
            .with_header(header("Content-Type", content_type)),
    );
    if let Some((name, value)) = extra {
        response = response.with_header(header(name, value));
    }
    let _ = request.respond(response);
    status
}

const EXPORT_WARNING_HEADER: &str = "X-ResumeHydra-Warning";

fn respond_file(
    request: Request,
    status: u16,
    content_type: &str,
    body: Vec<u8>,
    disposition: &str,
    warning: Option<&str>,
) -> u16 {
    let mut response = base_headers(
        Response::from_data(body)
            .with_status_code(status)
            .with_header(header("Content-Type", content_type))
            .with_header(header("Content-Disposition", disposition)),
    );
    if let Some(message) = warning {
        response = response.with_header(header(EXPORT_WARNING_HEADER, message));
    }
    let _ = request.respond(response);
    status
}

fn respond_json<T: Serialize>(request: Request, status: u16, value: &T) -> u16 {
    match serde_json::to_vec(value) {
        Ok(body) => respond(request, status, "application/json; charset=utf-8", body, None),
        Err(e) => respond(
            request,
            500,
            "application/json; charset=utf-8",
            serde_json::to_vec(&serde_json::json!({
                "error": format!("could not serialize the response: {e}")
            }))
            .unwrap_or_else(|_| b"{\"error\":\"serialize failed\"}".to_vec()),
            None,
        ),
    }
}

fn respond_error(request: Request, status: u16, message: impl Into<String>) -> u16 {
    let message = message.into();
    respond_json(request, status, &serde_json::json!({ "error": message }))
}

fn respond_empty(request: Request, status: u16) -> u16 {
    let _ = request.respond(base_headers(
        Response::from_data(Vec::new()).with_status_code(status),
    ));
    status
}

fn method_not_allowed(request: Request, allow: &str) -> u16 {
    let response = base_headers(
        Response::from_data(b"{\"error\":\"method not allowed\"}".to_vec())
            .with_status_code(405)
            .with_header(header("Content-Type", "application/json; charset=utf-8"))
            .with_header(header("Allow", allow)),
    );
    let _ = request.respond(response);
    405
}

fn read_body(request: &mut Request, limit: usize) -> Result<Vec<u8>, (u16, String)> {
    if let Some(len) = request.body_length() {
        if len > limit {
            return Err((
                413,
                format!("request body is too large (limit {limit} bytes)"),
            ));
        }
    }
    let mut body = Vec::new();
    {
        let mut reader = request.as_reader().take((limit as u64) + 1);
        if let Err(e) = reader.read_to_end(&mut body) {
            return Err((400, format!("could not read the request body: {e}")));
        }
    }
    if body.len() > limit {
        return Err((
            413,
            format!("request body is too large (limit {limit} bytes)"),
        ));
    }
    Ok(body)
}

/// Parse a cover letter JSON body. Returns a status and message on failure.
fn read_cover_letter(
    request: &mut Request,
    content_type: Option<&str>,
) -> Result<cover::CoverLetter, (u16, String)> {
    if !is_json_type(content_type) {
        return Err((415, "expected Content-Type: application/json".into()));
    }
    let body = read_body(request, MAX_JSON_BODY)?;
    if body.is_empty() {
        return Err((400, "expected a cover letter document".into()));
    }
    let value: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|e| (400, format!("invalid JSON body: {e}")))?;
    if !value.is_object() {
        return Err((400, "expected a JSON cover letter object".into()));
    }
    serde_json::from_value::<cover::CoverLetter>(value)
        .map_err(|e| (400, format!("invalid cover letter: {e}")))
}

/// "application/json" or "application/json; charset=utf-8".
fn is_json_type(value: Option<&str>) -> bool {
    value
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
        .unwrap_or(false)
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn route(store: &Store, port: u16, raw_url: &str, mut request: Request) -> u16 {
    let method = request.method().as_str().to_ascii_uppercase();
    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|h| {
            (
                h.field.as_str().as_str().to_ascii_lowercase(),
                h.value.as_str().to_string(),
            )
        })
        .collect();

    // DNS rebinding guard: only accept our own loopback host.
    let host = header_value(&headers, "host").unwrap_or("");
    let host_ok = [format!("127.0.0.1:{port}"), format!("localhost:{port}")]
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(host));
    if !host_ok {
        return respond_error(request, 400, "invalid Host header");
    }

    // Cross-site guards for anything that changes data or reads a file
    // through a browser navigation.
    let is_read = method == "GET" || method == "HEAD";
    if !is_read {
        if let Some(origin) = header_value(&headers, "origin") {
            let origin_ok = [
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
            ]
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin));
            if !origin_ok {
                return respond_error(request, 403, "cross-origin requests are not allowed");
            }
        }
        if let Some(site) = header_value(&headers, "sec-fetch-site") {
            if !site.eq_ignore_ascii_case("same-origin") && !site.eq_ignore_ascii_case("none") {
                return respond_error(request, 403, "cross-site requests are not allowed");
            }
        }
    }

    let (raw_path, query) = match raw_url.split_once('?') {
        Some((path, query)) => (path, query),
        None => (raw_url, ""),
    };
    let trimmed = raw_path.trim_end_matches('/');
    let path = if trimmed.is_empty() { "/" } else { trimmed };

    // Static files.
    if path == "/" || path == "/index.html" {
        if method != "GET" && method != "HEAD" {
            return method_not_allowed(request, "GET");
        }
        return respond(
            request,
            200,
            "text/html; charset=utf-8",
            INDEX_HTML.as_bytes().to_vec(),
            None,
        );
    }
    if path == "/app.js" {
        if method != "GET" && method != "HEAD" {
            return method_not_allowed(request, "GET");
        }
        return respond(
            request,
            200,
            "text/javascript; charset=utf-8",
            APP_JS.as_bytes().to_vec(),
            None,
        );
    }
    if path == "/style.css" {
        if method != "GET" && method != "HEAD" {
            return method_not_allowed(request, "GET");
        }
        return respond(
            request,
            200,
            "text/css; charset=utf-8",
            STYLE_CSS.as_bytes().to_vec(),
            None,
        );
    }
    if path == "/cover.js" {
        if method != "GET" && method != "HEAD" {
            return method_not_allowed(request, "GET");
        }
        return respond(
            request,
            200,
            "text/javascript; charset=utf-8",
            COVER_JS.as_bytes().to_vec(),
            None,
        );
    }
    if path == "/favicon.ico" {
        return respond_empty(request, 204);
    }
    if !path.starts_with("/api/") && path != "/api" {
        return respond(
            request,
            404,
            "text/plain; charset=utf-8",
            b"Not found".to_vec(),
            None,
        );
    }

    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let content_type = header_value(&headers, "content-type");

    match segments.as_slice() {
        ["api", "info"] => {
            if method != "GET" {
                return method_not_allowed(request, "GET");
            }
            respond_json(
                request,
                200,
                &serde_json::json!({
                    "name": "ResumeHydra",
                    "version": env!("CARGO_PKG_VERSION"),
                    "format_version": FORMAT_VERSION,
                }),
            )
        }

        ["api", "resumes"] => match method.as_str() {
            "GET" => match store.list() {
                Ok(items) => respond_json(request, 200, &items),
                Err(e) => respond_error(request, 500, e),
            },
            "POST" => {
                let body = match read_body(&mut request, MAX_JSON_BODY) {
                    Ok(body) => body,
                    Err((status, message)) => return respond_error(request, status, message),
                };
                let title = if body.is_empty() {
                    None
                } else {
                    if !is_json_type(content_type) {
                        return respond_error(request, 415, "expected Content-Type: application/json");
                    }
                    match serde_json::from_slice::<serde_json::Value>(&body) {
                        Ok(value) => value
                            .get("title")
                            .and_then(|t| t.as_str())
                            .map(|t| t.trim().to_string())
                            .filter(|t| !t.is_empty()),
                        Err(e) => {
                            return respond_error(request, 400, format!("invalid JSON body: {e}"))
                        }
                    }
                };
                let doc = ResumeDocument::new(title.unwrap_or_else(|| "Untitled resume".into()));
                match store.save(doc) {
                    Ok(saved) => respond_json(request, 201, &saved),
                    Err(e) => respond_error(request, 500, e),
                }
            }
            _ => method_not_allowed(request, "GET, POST"),
        },

        ["api", "resumes", id] => {
            let id = *id;
            let method_ok = matches!(method.as_str(), "GET" | "PUT" | "DELETE");
            if !method_ok {
                return method_not_allowed(request, "GET, PUT, DELETE");
            }
            if let Err(e) = validate_id(id) {
                return respond_error(request, 400, e);
            }
            match method.as_str() {
                "GET" => {
                    if !store.exists(id) {
                        return respond_error(request, 404, format!("resume not found: {id}"));
                    }
                    match store.load(id) {
                        Ok(doc) => respond_json(request, 200, &doc),
                        Err(e) => respond_error(request, 500, e),
                    }
                }
                "PUT" => {
                    if !store.exists(id) {
                        return respond_error(request, 404, format!("resume not found: {id}"));
                    }
                    if !is_json_type(content_type) {
                        return respond_error(request, 415, "expected Content-Type: application/json");
                    }
                    let body = match read_body(&mut request, MAX_JSON_BODY) {
                        Ok(body) => body,
                        Err((status, message)) => return respond_error(request, status, message),
                    };
                    if body.is_empty() {
                        return respond_error(request, 400, "expected a JSON resume document");
                    }
                    let value: serde_json::Value = match serde_json::from_slice(&body) {
                        Ok(value) => value,
                        Err(e) => {
                            return respond_error(request, 400, format!("invalid JSON body: {e}"))
                        }
                    };
                    let mut doc = match version::parse_document_value(value) {
                        Ok(doc) => doc,
                        Err(e) => {
                            return respond_error(
                                request,
                                400,
                                format!("invalid resume document: {e}"),
                            )
                        }
                    };
                    doc.id = id.to_string();
                    match store.save(doc) {
                        Ok(saved) => respond_json(request, 200, &saved),
                        Err(e) => respond_error(request, 500, e),
                    }
                }
                _ => {
                    if let Some(ct) = content_type {
                        if !is_json_type(Some(ct)) {
                            return respond_error(
                                request,
                                415,
                                "expected Content-Type: application/json",
                            );
                        }
                    }
                    if !store.exists(id) {
                        return respond_error(request, 404, format!("resume not found: {id}"));
                    }
                    match store.delete(id) {
                        Ok(()) => respond_empty(request, 204),
                        Err(e) => respond_error(request, 500, e),
                    }
                }
            }
        }

        ["api", "resumes", id, "checks"] => {
            let id = *id;
            if method != "GET" {
                return method_not_allowed(request, "GET");
            }
            if let Err(e) = validate_id(id) {
                return respond_error(request, 400, e);
            }
            if !store.exists(id) {
                return respond_error(request, 404, format!("resume not found: {id}"));
            }
            match store.load(id) {
                Ok(doc) => respond_json(request, 200, &checks::check_document(&doc)),
                Err(e) => respond_error(request, 500, e),
            }
        }

        ["api", "resumes", id, "export"] => {
            let id = *id;
            if method != "GET" {
                return method_not_allowed(request, "GET");
            }
            if let Err(e) = validate_id(id) {
                return respond_error(request, 400, e);
            }
            if !store.exists(id) {
                return respond_error(request, 404, format!("resume not found: {id}"));
            }
            let name = query_param(query, "format").unwrap_or_default();
            let Some(format) = Format::parse(&name) else {
                return respond_error(
                    request,
                    400,
                    format!("unknown format {name:?}; use pdf, docx, md, txt, html, json or jsonresume"),
                );
            };
            let doc = match store.load(id) {
                Ok(doc) => doc,
                Err(e) => return respond_error(request, 500, e),
            };
            match export::export_with_warnings(&doc, format) {
                Ok((bytes, warning)) => {
                    let filename = format!("{}.{}", file_stem(&doc), format.extension());
                    let disposition = format!("attachment; filename=\"{filename}\"");
                    let message = warning.message();
                    respond_file(
                        request,
                        200,
                        format.mime(),
                        bytes,
                        &disposition,
                        message.as_deref(),
                    )
                }
                Err(e) => respond_error(request, 500, format!("export failed: {e}")),
            }
        }

        ["api", "check"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            if !is_json_type(content_type) {
                return respond_error(request, 415, "expected Content-Type: application/json");
            }
            let body = match read_body(&mut request, MAX_JSON_BODY) {
                Ok(body) => body,
                Err((status, message)) => return respond_error(request, status, message),
            };
            let value: serde_json::Value = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(e) => return respond_error(request, 400, format!("invalid JSON body: {e}")),
            };
            match version::parse_document_value(value) {
                Ok(doc) => respond_json(request, 200, &checks::check_document(&doc)),
                Err(e) => respond_error(request, 400, format!("invalid resume document: {e}")),
            }
        }

        ["api", "length"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            if !is_json_type(content_type) {
                return respond_error(request, 415, "expected Content-Type: application/json");
            }
            let body = match read_body(&mut request, MAX_JSON_BODY) {
                Ok(body) => body,
                Err((status, message)) => return respond_error(request, status, message),
            };
            let value: serde_json::Value = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(e) => return respond_error(request, 400, format!("invalid JSON body: {e}")),
            };
            match version::parse_document_value(value) {
                Ok(doc) => {
                    let pages = export::pdf::page_count(&doc);
                    respond_json(request, 200, &serde_json::json!({ "pages": pages }))
                }
                Err(e) => respond_error(request, 400, format!("invalid resume document: {e}")),
            }
        }

        ["api", "keywords"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            if !is_json_type(content_type) {
                return respond_error(request, 415, "expected Content-Type: application/json");
            }
            let body = match read_body(&mut request, MAX_JSON_BODY) {
                Ok(body) => body,
                Err((status, message)) => return respond_error(request, status, message),
            };
            let value: serde_json::Value = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(e) => return respond_error(request, 400, format!("invalid JSON body: {e}")),
            };
            let Some(object) = value.as_object() else {
                return respond_error(
                    request,
                    400,
                    "expected {\"document\": {...}, \"posting\": \"...\"}",
                );
            };
            let posting = match object.get("posting") {
                Some(serde_json::Value::String(text)) => text.clone(),
                None => String::new(),
                Some(_) => {
                    return respond_error(request, 400, "\"posting\" must be a string");
                }
            };
            let Some(document) = object.get("document") else {
                return respond_error(request, 400, "missing \"document\"");
            };
            match version::parse_document_value(document.clone()) {
                Ok(doc) => respond_json(request, 200, &checks::keyword_match(&doc, &posting)),
                Err(e) => respond_error(request, 400, format!("invalid resume document: {e}")),
            }
        }

        ["api", "ai", "config"] => match method.as_str() {
            "GET" => match ai::public_config(store.root()) {
                Ok(config) => respond_json(request, 200, &config),
                Err(e) => respond_error(request, 500, e),
            },
            "PUT" => {
                if !is_json_type(content_type) {
                    return respond_error(request, 415, "expected Content-Type: application/json");
                }
                let body = match read_body(&mut request, MAX_JSON_BODY) {
                    Ok(body) => body,
                    Err((status, message)) => return respond_error(request, status, message),
                };
                let value: serde_json::Value = match serde_json::from_slice(&body) {
                    Ok(value) => value,
                    Err(e) => return respond_error(request, 400, format!("invalid JSON body: {e}")),
                };
                let Some(object) = value.as_object() else {
                    return respond_error(request, 400, "expected a JSON object");
                };
                let provider = match object.get("provider") {
                    Some(serde_json::Value::String(text)) => text.as_str(),
                    _ => return respond_error(request, 400, "\"provider\" must be a string"),
                };
                let model = match object.get("model") {
                    None | Some(serde_json::Value::Null) => "",
                    Some(serde_json::Value::String(text)) => text.as_str(),
                    Some(_) => return respond_error(request, 400, "\"model\" must be a string"),
                };
                let api_key = match object.get("api_key") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::String(text)) => Some(text.as_str()),
                    Some(_) => return respond_error(request, 400, "\"api_key\" must be a string"),
                };
                match ai::save_config(store.root(), provider, model, api_key) {
                    Ok(config) => respond_json(request, 200, &config),
                    Err(e) => respond_error(request, 400, e),
                }
            }
            "DELETE" => match ai::clear_config(store.root()) {
                Ok(config) => respond_json(request, 200, &config),
                Err(e) => respond_error(request, 500, e),
            },
            _ => method_not_allowed(request, "GET, PUT, DELETE"),
        },

        ["api", "ai", "assist"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            if !is_json_type(content_type) {
                return respond_error(request, 415, "expected Content-Type: application/json");
            }
            let body = match read_body(&mut request, MAX_JSON_BODY) {
                Ok(body) => body,
                Err((status, message)) => return respond_error(request, status, message),
            };
            let value: serde_json::Value = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(e) => return respond_error(request, 400, format!("invalid JSON body: {e}")),
            };
            let Some(object) = value.as_object() else {
                return respond_error(request, 400, "expected a JSON object");
            };
            let instruction = match object.get("instruction") {
                Some(serde_json::Value::String(text)) => text.clone(),
                None => String::new(),
                Some(_) => return respond_error(request, 400, "\"instruction\" must be a string"),
            };
            let hide_contact = match object.get("hide_contact") {
                None | Some(serde_json::Value::Null) => true,
                Some(serde_json::Value::Bool(flag)) => *flag,
                Some(_) => return respond_error(request, 400, "\"hide_contact\" must be true or false"),
            };
            let Some(document) = object.get("resume") else {
                return respond_error(request, 400, "missing \"resume\"");
            };
            let original = match version::parse_document_value(document.clone()) {
                Ok(doc) => doc,
                Err(e) => return respond_error(request, 400, format!("invalid resume document: {e}")),
            };
            match ai::assist(store.root(), &original, &instruction, hide_contact) {
                Ok(result) => respond_json(request, 200, &result),
                Err(ai::AssistError::NotConfigured) => respond_error(
                    request,
                    400,
                    ai::AssistError::NotConfigured.to_string(),
                ),
                Err(ai::AssistError::Invalid(message)) => respond_error(request, 400, message),
                Err(ai::AssistError::Provider(message)) => respond_error(request, 502, message),
            }
        }

        ["api", "cover-letter", "templates"] => {
            if method != "GET" {
                return method_not_allowed(request, "GET");
            }
            respond_json(request, 200, &cover::templates())
        }

        ["api", "cover-letter"] => match method.as_str() {
            "GET" => match cover_store::load(store.root()) {
                Ok(Some(doc)) => respond_json(request, 200, &doc),
                Ok(None) => {
                    let mut doc = cover::new_cover_letter();
                    cover::normalize(&mut doc);
                    respond_json(request, 200, &doc)
                }
                Err(e) => respond_error(request, 500, e),
            },
            "PUT" => {
                let doc = match read_cover_letter(&mut request, content_type) {
                    Ok(doc) => doc,
                    Err((status, message)) => return respond_error(request, status, message),
                };
                match cover_store::save(store.root(), doc) {
                    Ok(saved) => respond_json(request, 200, &saved),
                    Err(e) => respond_error(request, 500, e),
                }
            }
            _ => method_not_allowed(request, "GET, PUT"),
        },

        ["api", "cover-letter", "build"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            let doc = match read_cover_letter(&mut request, content_type) {
                Ok(doc) => doc,
                Err((status, message)) => return respond_error(request, status, message),
            };
            respond_json(
                request,
                200,
                &serde_json::json!({ "body": cover::build_letter(&doc) }),
            )
        }

        ["api", "cover-letter", "prefill"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            if !is_json_type(content_type) {
                return respond_error(request, 415, "expected Content-Type: application/json");
            }
            let body = match read_body(&mut request, MAX_JSON_BODY) {
                Ok(body) => body,
                Err((status, message)) => return respond_error(request, status, message),
            };
            let value: serde_json::Value = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(e) => return respond_error(request, 400, format!("invalid JSON body: {e}")),
            };
            let Some(object) = value.as_object() else {
                return respond_error(request, 400, "expected a JSON object");
            };
            let Some(letter_value) = object.get("cover_letter") else {
                return respond_error(request, 400, "missing \"cover_letter\"");
            };
            let mut letter: cover::CoverLetter = match serde_json::from_value(letter_value.clone()) {
                Ok(letter) => letter,
                Err(e) => {
                    return respond_error(request, 400, format!("invalid cover letter: {e}"))
                }
            };
            let resume_id = match object.get("resume_id") {
                Some(serde_json::Value::String(text)) if !text.trim().is_empty() => text.trim().to_string(),
                _ => return respond_error(request, 400, "missing \"resume_id\""),
            };
            if let Err(e) = validate_id(&resume_id) {
                return respond_error(request, 400, e);
            }
            if !store.exists(&resume_id) {
                return respond_error(request, 404, format!("resume not found: {resume_id}"));
            }
            let resume = match store.load(&resume_id) {
                Ok(doc) => doc,
                Err(e) => return respond_error(request, 500, e),
            };
            cover::apply_resume(&mut letter, &resume);
            respond_json(request, 200, &letter)
        }

        ["api", "cover-letter", "assist"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            if !is_json_type(content_type) {
                return respond_error(request, 415, "expected Content-Type: application/json");
            }
            let body = match read_body(&mut request, MAX_JSON_BODY) {
                Ok(body) => body,
                Err((status, message)) => return respond_error(request, status, message),
            };
            let value: serde_json::Value = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(e) => return respond_error(request, 400, format!("invalid JSON body: {e}")),
            };
            let Some(object) = value.as_object() else {
                return respond_error(request, 400, "expected a JSON object");
            };
            let Some(letter_value) = object.get("cover_letter") else {
                return respond_error(request, 400, "missing \"cover_letter\"");
            };
            let letter: cover::CoverLetter = match serde_json::from_value(letter_value.clone()) {
                Ok(letter) => letter,
                Err(e) => {
                    return respond_error(request, 400, format!("invalid cover letter: {e}"))
                }
            };
            let resume_id = match object.get("resume_id") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(text)) if text.trim().is_empty() => None,
                Some(serde_json::Value::String(text)) => Some(text.trim().to_string()),
                Some(_) => return respond_error(request, 400, "\"resume_id\" must be a string"),
            };
            let hide_contact = match object.get("hide_contact") {
                None | Some(serde_json::Value::Null) => true,
                Some(serde_json::Value::Bool(flag)) => *flag,
                Some(_) => return respond_error(request, 400, "\"hide_contact\" must be true or false"),
            };
            let resume = match resume_id {
                Some(id) => {
                    if let Err(e) = validate_id(&id) {
                        return respond_error(request, 400, e);
                    }
                    if !store.exists(&id) {
                        return respond_error(request, 404, format!("resume not found: {id}"));
                    }
                    match store.load(&id) {
                        Ok(doc) => Some(doc),
                        Err(e) => return respond_error(request, 500, e),
                    }
                }
                None => None,
            };
            match ai::rewrite_cover_letter(store.root(), &letter, resume.as_ref(), hide_contact) {
                Ok(result) => respond_json(request, 200, &result),
                Err(ai::AssistError::NotConfigured) => respond_error(
                    request,
                    400,
                    ai::AssistError::NotConfigured.to_string(),
                ),
                Err(ai::AssistError::Invalid(message)) => respond_error(request, 400, message),
                Err(ai::AssistError::Provider(message)) => respond_error(request, 502, message),
            }
        }

        ["api", "cover-letter", "export"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            let name = query_param(query, "format").unwrap_or_default();
            let Some(format) = CoverFormat::parse(&name) else {
                return respond_error(
                    request,
                    400,
                    format!("unknown format {name:?}; use pdf, docx, md, txt or html"),
                );
            };
            let doc = match read_cover_letter(&mut request, content_type) {
                Ok(doc) => doc,
                Err((status, message)) => return respond_error(request, status, message),
            };
            match cover_export::export_with_warnings(&doc, format) {
                Ok((bytes, warning)) => {
                    let stem = cover::export_file_stem(&doc).replace('"', "");
                    let filename = format!("{}.{}", stem, format.extension());
                    let disposition = format!("attachment; filename=\"{filename}\"");
                    let message = warning.message();
                    respond_file(
                        request,
                        200,
                        format.mime(),
                        bytes,
                        &disposition,
                        message.as_deref(),
                    )
                }
                Err(e) => respond_error(request, 500, format!("export failed: {e}")),
            }
        }

        ["api", "import"] => {
            if method != "POST" {
                return method_not_allowed(request, "POST");
            }
            if let Some(ct) = content_type {
                let base = ct.split(';').next().unwrap_or("").trim();
                let ok = base.eq_ignore_ascii_case("application/json")
                    || base.eq_ignore_ascii_case("application/octet-stream");
                if !ok {
                    return respond_error(
                        request,
                        415,
                        "expected Content-Type: application/json or application/octet-stream",
                    );
                }
            }
            let filename = query_param(query, "filename").filter(|name| !name.trim().is_empty());
            let body = match read_body(&mut request, MAX_IMPORT_BODY) {
                Ok(body) => body,
                Err((status, message)) => return respond_error(request, status, message),
            };
            if body.is_empty() {
                return respond_error(request, 400, "the uploaded file is empty");
            }
            let mut doc = match import::import_auto(&body, filename.as_deref()) {
                Ok(doc) => doc,
                Err(e) => return respond_error(request, 400, format!("import failed: {e}")),
            };
            // Always give an import a fresh id so it cannot overwrite an
            // existing resume.
            doc.id = resumehydra_core::new_id();
            match store.save(doc) {
                Ok(saved) => respond_json(request, 201, &saved),
                Err(e) => respond_error(request, 500, e),
            }
        }

        _ => respond_error(request, 404, "not found"),
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                match (hex_value(bytes[i + 1]), hex_value(bytes[i + 2])) {
                    (Some(high), Some(low)) => {
                        out.push(high * 16 + low);
                        i += 3;
                    }
                    _ => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(key, true) == name {
            return Some(percent_decode(value, true));
        }
    }
    None
}

/// A safe ASCII file name for downloads, from the person's name.
fn file_stem(doc: &ResumeDocument) -> String {
    let source = if !doc.basics.name.trim().is_empty() {
        doc.basics.name.trim()
    } else if !doc.title.trim().is_empty() {
        doc.title.trim()
    } else {
        "resume"
    };
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in source.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch);
        } else if ch.is_whitespace() || matches!(ch, '-' | '_' | '.' | ',') {
            pending_dash = true;
        }
    }
    if out.is_empty() {
        "resume".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn slow_request_does_not_block_another_request() {
        let limiter = Inflight::new(2);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        spawn_bounded(&limiter, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        })
        .expect("start the slow request");
        started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the slow request did not start");

        let (done_tx, done_rx) = mpsc::channel();
        spawn_bounded(&limiter, move || {
            let _ = done_tx.send(());
        })
        .expect("start the second request");
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the second request was blocked by the slow one");

        let _ = release_tx.send(());
    }

    #[test]
    fn decodes_query_values() {
        assert_eq!(percent_decode("My%20Resume.docx", true), "My Resume.docx");
        assert_eq!(percent_decode("My+Resume.docx", true), "My Resume.docx");
        assert_eq!(percent_decode("pdf", true), "pdf");
        assert_eq!(percent_decode("bad%ZZ", true), "bad%ZZ");
    }

    #[test]
    fn reads_query_parameters() {
        assert_eq!(query_param("format=pdf", "format").as_deref(), Some("pdf"));
        assert_eq!(
            query_param("a=1&filename=Alex%20Sample.docx", "filename").as_deref(),
            Some("Alex Sample.docx")
        );
        assert_eq!(query_param("format=", "format").as_deref(), Some(""));
        assert_eq!(query_param("a=1", "format"), None);
    }

    #[test]
    fn file_stem_is_safe_ascii() {
        let mut doc = ResumeDocument::new("Some title");
        doc.basics.name = "Alex Q. Sample".into();
        assert_eq!(file_stem(&doc), "Alex-Q-Sample");
        doc.basics.name = "  ".into();
        doc.title = "My resume / master".into();
        assert_eq!(file_stem(&doc), "My-resume-master");
        doc.title = "José".into();
        assert_eq!(file_stem(&doc), "Jos");
        doc.title = "***".into();
        assert_eq!(file_stem(&doc), "resume");
    }

    #[test]
    fn json_content_type_matching() {
        assert!(is_json_type(Some("application/json")));
        assert!(is_json_type(Some("Application/JSON; charset=utf-8")));
        assert!(!is_json_type(Some("application/octet-stream")));
        assert!(!is_json_type(Some("text/plain")));
        assert!(!is_json_type(None));
    }
}
