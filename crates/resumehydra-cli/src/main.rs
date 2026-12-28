//! ResumeHydra command line: the local server, plus file-based commands for
//! creating, checking, migrating, importing and exporting resumes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use resumehydra::server;
use resumehydra::store;
use resumehydra_core::checks::{self, Severity};
use resumehydra_core::export::{self, Format};
use resumehydra_core::import;
use resumehydra_core::model::{ResumeDocument, FORMAT_VERSION};
use resumehydra_core::version;

const FORMAT_NAMES: &str = "pdf, docx, md, txt, html, json (ResumeHydra backup), jsonresume";

#[derive(Parser)]
#[command(
    name = "resumehydra",
    version,
    about = "ResumeHydra: a free, local-first resume builder",
    long_about = "ResumeHydra is a free, local-first resume builder. Your resumes stay in a folder on your computer. No account, no telemetry. The app makes no outbound requests unless you connect your own AI provider key and ask the AI assistant for help."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the local web app on 127.0.0.1 (prints the address to open in your browser)
    Serve {
        /// Folder that holds the resumes (default: the per-user app data folder)
        #[arg(long, value_name = "DIR")]
        data_dir: Option<PathBuf>,
        /// Port on 127.0.0.1. Use 0 to let the system pick a free port
        #[arg(long, default_value_t = 4317)]
        port: u16,
    },
    /// Print the app version and the resume format version
    Version,
    /// Create a new, empty resume file
    New {
        /// Where to write the resume (for example resume.resumehydra.json)
        file: PathBuf,
        /// Internal title for the resume
        #[arg(long)]
        title: Option<String>,
    },
    /// Show a summary of a resume file
    Info {
        /// Resume file (.resumehydra.json)
        file: PathBuf,
    },
    /// Update an older resume file to the current format
    Migrate {
        /// Resume file to update
        file: PathBuf,
        /// Overwrite the file (the original is kept as <file>.bak)
        #[arg(long)]
        write: bool,
    },
    /// Run the checks on a resume file and print the findings
    Check {
        /// Resume file
        file: PathBuf,
        /// Print the findings as JSON
        #[arg(long)]
        json: bool,
    },
    /// Export a resume to PDF, DOCX, Markdown, text, HTML, backup JSON or JSON Resume
    Export {
        /// Resume file (.resumehydra.json)
        file: PathBuf,
        /// Output format: pdf, docx, md, txt, html, json or jsonresume
        #[arg(long, value_name = "FORMAT")]
        format: String,
        /// Where to write the export (default: next to the input file)
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
    },
    /// Import a resume from JSON Resume, a ResumeHydra backup, DOCX, or PDF
    Import {
        /// File to import (.json, .docx or .pdf)
        source: PathBuf,
        /// Where to write the new resume file (default: next to the source)
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Serve { data_dir, port } => {
            let data_dir = data_dir.unwrap_or_else(store::default_data_dir);
            server::serve(data_dir, port)
        }
        Command::Version => {
            println!(
                "resumehydra {} (format {})",
                env!("CARGO_PKG_VERSION"),
                FORMAT_VERSION
            );
            Ok(())
        }
        Command::New { file, title } => {
            let doc = ResumeDocument::new(title.unwrap_or_else(|| "Untitled resume".into()));
            write_creating_parents(&file, version::to_json_pretty(&doc).as_bytes())?;
            println!("Created {}", file.display());
            Ok(())
        }
        Command::Info { file } => {
            let doc = load_doc(&file)?;
            let bullets: usize = doc.experience.iter().map(|e| e.bullets.len()).sum();
            println!("File: {}", file.display());
            println!("Title: {}", or_dash(&doc.title));
            println!("Name: {}", or_dash(&doc.basics.name));
            println!("Format version: {}", doc.format_version);
            println!("Updated: {}", or_dash(&doc.updated_at));
            println!("Skills: {} groups", doc.skills.len());
            println!(
                "Experience: {} entries ({} bullets)",
                doc.experience.len(),
                bullets
            );
            println!("Earlier work: {} lines", doc.earlier_work.len());
            println!("Projects: {}", doc.projects.len());
            println!("Education: {}", doc.education.len());
            Ok(())
        }
        Command::Migrate { file, write } => {
            let text = read_text(&file)?;
            let value: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| format!("{} is not valid JSON: {e}", file.display()))?;
            let doc = version::parse_document_value(value)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            let pretty = version::to_json_pretty(&doc);
            if write {
                let backup = backup_path(&file);
                fs::copy(&file, &backup)
                    .map_err(|e| format!("cannot write backup {}: {e}", backup.display()))?;
                fs::write(&file, pretty.as_bytes())
                    .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
                println!(
                    "Updated {} to format {FORMAT_VERSION} (original kept at {})",
                    file.display(),
                    backup.display()
                );
            } else {
                print!("{pretty}");
            }
            Ok(())
        }
        Command::Check { file, json } => {
            let doc = load_doc(&file)?;
            let findings = checks::check_document(&doc);
            if json {
                let text = serde_json::to_string_pretty(&findings)
                    .map_err(|e| format!("could not serialize findings: {e}"))?;
                println!("{text}");
                return Ok(());
            }
            if findings.is_empty() {
                println!("No findings.");
                return Ok(());
            }
            for finding in &findings {
                let word = match finding.severity {
                    Severity::Info => "info",
                    Severity::Warning => "warning",
                    Severity::Error => "error",
                };
                if finding.excerpt.trim().is_empty() {
                    println!("{word}  {}  {}", finding.path, finding.message);
                } else {
                    println!(
                        "{word}  {}  {} (\"{}\")",
                        finding.path, finding.message, finding.excerpt
                    );
                }
            }
            Ok(())
        }
        Command::Export { file, format, out } => {
            let doc = load_doc(&file)?;
            let format = Format::parse(&format).ok_or_else(|| {
                format!("unknown format {format:?}; use one of: {FORMAT_NAMES}")
            })?;
            let (bytes, warning) = export::export_with_warnings(&doc, format)
                .map_err(|e| format!("export failed: {e}"))?;
            let out = out.unwrap_or_else(|| default_export_path(&file, format));
            write_creating_parents(&out, &bytes)?;
            println!("Wrote {}", out.display());
            if let Some(message) = warning.message() {
                eprintln!("Warning: {message}");
            }
            Ok(())
        }
        Command::Import { source, out } => {
            let bytes =
                fs::read(&source).map_err(|e| format!("cannot read {}: {e}", source.display()))?;
            let name = source.file_name().and_then(|n| n.to_str()).map(String::from);
            let mut doc = import::import_auto(&bytes, name.as_deref())
                .map_err(|e| format!("import failed: {e}"))?;
            if doc.id.trim().is_empty() {
                doc.id = resumehydra_core::new_id();
            }
            if doc.title.trim().is_empty() && !doc.basics.name.trim().is_empty() {
                doc.title = doc.basics.name.trim().to_string();
            }
            let out = out.unwrap_or_else(|| {
                let stem = source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("imported");
                source.with_file_name(format!("{stem}.resumehydra.json"))
            });
            write_creating_parents(&out, version::to_json_pretty(&doc).as_bytes())?;
            println!("Saved {} (\"{}\")", out.display(), doc.title);
            Ok(())
        }
    }
}

fn or_dash(value: &str) -> &str {
    if value.trim().is_empty() {
        "-"
    } else {
        value
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn load_doc(path: &Path) -> Result<ResumeDocument, String> {
    let text = read_text(path)?;
    version::parse_document_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_creating_parents(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create folder {}: {e}", parent.display()))?;
        }
    }
    fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".bak");
    PathBuf::from(name)
}

/// Default export path: the input file's folder and stem, with the format's
/// extension, for example `alex.resumehydra.json` -> `alex.resumehydra.pdf`.
fn default_export_path(input: &Path, format: Format) -> PathBuf {
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("resume");
    input.with_file_name(format!("{stem}.{}", format.extension()))
}
