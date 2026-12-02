mod diagnosis;

use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "termsense",
    version,
    about = "Offline terminal error diagnosis for Linux"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run one external command with opt-in local stderr diagnosis.
    Run {
        #[arg(required = true, num_args = 1.., trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<std::ffi::OsString>,
    },
    /// Classify a supplied command outcome; reads bounded UTF-8 output from stdin.
    Diagnose {
        /// Executable name, not a shell command line.
        program: String,
        #[arg(long)]
        status: i32,
        /// Mark output as incomplete; suppress diagnostic hypotheses.
        #[arg(long)]
        incomplete: bool,
    },
    /// Produce a structured reasoning report from bounded stderr supplied on stdin.
    Analyze {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        incomplete: bool,
        /// Inspect current local metadata; disabled by default for historical input.
        #[arg(long)]
        local_context: bool,
    },
    /// Combine diagnostic, experimental and explicitly approved research stages.
    Troubleshoot {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        incomplete: bool,
        #[arg(long)]
        local: bool,
        /// Authorize a fixed system binary version probe, never arbitrary commands.
        #[arg(long, requires = "local")]
        approve_probes: bool,
        /// Explicit local reviewed-reference store to read.
        #[arg(long, requires = "local")]
        memory: Option<std::path::PathBuf>,
        #[arg(long)]
        model: Option<std::path::PathBuf>,
        #[arg(long, value_enum, default_value = "ask-ubuntu")]
        provider: diagnosis::research::Provider,
        /// Authorize only this exact fixed public query.
        #[arg(long)]
        approve_query: Option<String>,
        #[arg(last = true)]
        arguments: Vec<std::ffi::OsString>,
    },
    /// Run experimental native V1 inference using an explicitly supplied model.
    NeuralPredict {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        model: std::path::PathBuf,
        #[arg(long)]
        incomplete: bool,
    },
    /// Evaluate expanded V2 scores with an explicitly supplied artifact digest.
    NeuralExpanded {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        model: std::path::PathBuf,
        #[arg(long)]
        sha256: String,
        #[arg(long)]
        incomplete: bool,
    },
    /// Collect a local diagnostic snapshot without running probes or repairs.
    Investigate {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        incomplete: bool,
        /// Optional command arguments, used only for issue-specific inspection.
        #[arg(last = true)]
        arguments: Vec<std::ffi::OsString>,
    },
    /// Compare production, draft and optional neural evidence without promotion.
    HybridAnalyze {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        model: Option<std::path::PathBuf>,
        #[arg(long)]
        incomplete: bool,
    },
    /// Store a manually reviewed or rejected public reference (no automatic approval).
    MemoryRecord {
        issue: String,
        source: String,
        #[arg(long)]
        store: std::path::PathBuf,
        #[arg(long, required = true)]
        reviewed: bool,
        #[arg(long)]
        reject: bool,
    },
    /// Retrieve reviewed references from a local store.
    MemoryLookup {
        issue: String,
        #[arg(long)]
        store: std::path::PathBuf,
    },
    /// Compare explicitly supplied before and after observations as JSON on stdin.
    VerifyOutcome,
    /// Validate the bundled experimental knowledge catalog without network access.
    KnowledgeAudit,
    /// Retrieve unreviewed draft candidates; never used for production diagnosis.
    DraftRetrieve {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        incomplete: bool,
    },
    /// Retrieve relevant diagnostic knowledge without confirming a root cause.
    Retrieve {
        /// Executable name or path; diagnostic text is read from stdin.
        program: String,
    },
    /// Preview a privacy-safe search query without making network requests.
    ResearchPreview {
        /// Executable name or path; diagnostic text is read from stdin.
        program: String,
    },
    /// Search an approved public provider or preview the request.
    Research {
        #[arg(long, value_enum)]
        provider: diagnosis::research::Provider,
        #[arg(long)]
        query: String,
        /// Explicitly approve sending this exact query to the selected provider.
        #[arg(long)]
        approve: bool,
        /// Preview the request without accessing the network.
        #[arg(long)]
        dry_run: bool,
        /// Also fetch linked Stack Exchange answer candidates.
        #[arg(long)]
        solutions: bool,
    },
    /// Normalize a saved provider JSON response without network access.
    ResearchNormalize {
        #[arg(long, value_enum)]
        provider: diagnosis::research::Provider,
        /// Optional local query used to rank evidence; no network access.
        #[arg(long)]
        query: Option<String>,
    },
    /// Link saved Stack Exchange questions and answers without network access.
    ResearchSolutions {
        #[arg(long, value_enum)]
        provider: diagnosis::research::Provider,
        #[arg(long)]
        query: String,
    },
    /// Inspect Debian package metadata without running package managers.
    PackageContext {
        package: String,
        /// Parse a saved dpkg status database from stdin.
        #[arg(long)]
        dpkg_status_stdin: bool,
    },
    /// Inspect a named executable candidate without running it.
    SoftwareContext {
        program: String,
    },
    /// Assess saved solution candidates against explicit or detected local system context.
    ResearchAssess {
        #[arg(long, required_unless_present = "auto_context", conflicts_with = "auto_context")]
        os: Option<String>,
        #[arg(long, required_unless_present = "auto_context", conflicts_with = "auto_context")]
        os_version: Option<String>,
        #[arg(long)]
        auto_context: bool,
        #[arg(long)]
        query: String,
    },
    /// Inspect bounded local Linux metadata without executing commands.
    SystemContext {
        /// Parse os-release data from stdin instead of inspecting the host.
        #[arg(long)]
        os_release_stdin: bool,
    },
    /// Inspect local runtime environment hints without launching programs.
    RuntimeContext {
        /// Read isolated runtime metadata JSON from stdin.
        #[arg(long)]
        fixture_stdin: bool,
    },
    /// List registered model identities and experimental eligibility.
    ModelRegistry,
    /// Report the diagnostic engine's current capabilities.
    Status,
    /// Check whether the diagnostic engine can run.
    Doctor,
}

fn main() -> ExitCode {
    if !cfg!(target_os = "linux") {
        eprintln!("TermSense is Linux-only.");
        return ExitCode::FAILURE;
    }

    match run(Cli::parse()) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("termsense: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    match cli.command {
        Command::Run { command } => {
            return Ok(ExitCode::from(diagnosis::terminal_capture::run(&command)));
        }
        Command::Diagnose {
            program,
            status,
            incomplete,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let result = if incomplete {
                diagnosis::incomplete()
            } else {
                diagnosis::classify(&program, status, &output)
            };
            println!(
                "{}",
                serde_json::to_string(&result).map_err(|e| e.to_string())?
            );
        }
        Command::Analyze { program, status, incomplete, local_context } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::reasoning::analyze(
                &program, status, &output, !incomplete, &[], local_context,
            );
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::Troubleshoot { program, status, incomplete, local, approve_probes, memory, model, provider, approve_query, arguments } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::troubleshoot::run(&program, status, &output, !incomplete, &arguments,
                diagnosis::troubleshoot::Options { model: model.as_deref(), local, approve_probes, memory: memory.as_deref(), provider, approved_query: approve_query.as_deref() });
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::NeuralExpanded { program, status, model, sha256, incomplete } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let model = diagnosis::neural::Model::load_expanded(&model, &sha256)?;
            let report = model.predict(&program, status, &output, !incomplete);
            let decision = diagnosis::expanded_gate::assess(&program, status, &output, !incomplete, &report)?;
            let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            value["consensus"] = serde_json::to_value(decision).map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string(&value).map_err(|e| e.to_string())?);
        }
        Command::NeuralPredict { program, status, model, incomplete } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let model = diagnosis::neural::Model::load(&model)?;
            let report = model.predict(&program, status, &output, !incomplete);
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::Investigate { program, status, incomplete, arguments } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::local_snapshot::inspect(&program, status, &output, !incomplete, &arguments);
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::HybridAnalyze { program, status, model, incomplete } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::hybrid::analyze(&program, status, &output, !incomplete, model.as_deref())?;
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::MemoryRecord { issue, source, store, reviewed, reject } => {
            if !reviewed { return Err("Explicit review required".into()); }
            let report = diagnosis::memory::record(&store, &issue, &source, reject)?;
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::MemoryLookup { issue, store } => {
            let report = diagnosis::memory::lookup(&store, &issue)?;
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::VerifyOutcome => {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::io::stdin().lock().take(512 * 1024 + 1).read_to_end(&mut bytes)
                .map_err(|_| "Unable to read verification input")?;
            let report = diagnosis::verification::compare(&bytes)?;
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::KnowledgeAudit => {
            let report = diagnosis::draft_knowledge::audit()?;
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::DraftRetrieve { program, status, incomplete } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::draft_knowledge::retrieve(&program, status, &output, !incomplete)?;
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::Retrieve { program } => {
            let output = read_diagnostic_input()?;
            let result = diagnosis::retrieval::retrieve(&program, &output)?;
            println!(
                "{}",
                serde_json::to_string(&result).map_err(|e| e.to_string())?
            );
        }
        Command::ResearchPreview { program } => {
            let output = read_diagnostic_input()?;
            let result = diagnosis::web_query::preview(&program, &output)?;
            println!(
                "{}",
                serde_json::to_string(&result).map_err(|e| e.to_string())?
            );
        }
        Command::Research {
            provider,
            query,
            approve,
            dry_run,
            solutions,
        } => {
            let request = diagnosis::research::prepare(provider, &query, approve)?;
            if solutions {
                let report = if dry_run {
                    diagnosis::research::solution_preview(provider, &request)?
                } else {
                    diagnosis::research::execute_solutions(provider, &request)?
                };
                println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
            } else if dry_run {
                println!(
                    "{}",
                    serde_json::to_string(&request).map_err(|e| e.to_string())?
                );
            } else {
                let report = diagnosis::research::execute(provider, &request)?;
                println!(
                    "{}",
                    serde_json::to_string(&report).map_err(|e| e.to_string())?
                );
            }
        }
        Command::ResearchNormalize { provider, query } => {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take((diagnosis::evidence::MAX_RESPONSE + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|_| "Unable to read provider response".to_string())?;
            let report = diagnosis::evidence::normalize(provider, &bytes, query.as_deref())?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::ResearchSolutions { provider, query } => {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take((diagnosis::solutions::MAX_INPUT + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|_| "Unable to read solution input".to_string())?;
            println!("{}", diagnosis::solutions::discover(provider, &query, &bytes)?);
        }
        Command::PackageContext { package, dpkg_status_stdin } => {
            let report = diagnosis::package_context::inspect(&package, dpkg_status_stdin)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::SoftwareContext { program } => {
            let report = diagnosis::software_context::inspect(&program)?;
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
        }
        Command::ResearchAssess { os, os_version, auto_context, query } => {
            let (os, os_version, source) = if auto_context {
                let local = diagnosis::system_context::local()?;
                (
                    local.os.ok_or("Local OS is unknown; supply explicit context")?,
                    local.os_version.ok_or("Local OS version is unknown; supply explicit context")?,
                    "local",
                )
            } else {
                (
                    os.ok_or("Missing --os")?,
                    os_version.ok_or("Missing --os-version")?,
                    "explicit",
                )
            };
            use std::io::Read;
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take((diagnosis::context::MAX_INPUT + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|_| "Unable to read assessment input".to_string())?;
            let report = diagnosis::context::assess(&os, &os_version, &query, &bytes)?;
            let mut value = serde_json::to_value(report).map_err(|e| e.to_string())?;
            value["context_source"] = serde_json::json!(source);
            println!("{}", serde_json::to_string(&value).map_err(|e| e.to_string())?);
        }
        Command::SystemContext { os_release_stdin } => {
            let context = if os_release_stdin {
                diagnosis::system_context::fixture()?
            } else {
                diagnosis::system_context::local()?
            };
            println!(
                "{}",
                serde_json::to_string(&context).map_err(|e| e.to_string())?
            );
        }
        Command::RuntimeContext { fixture_stdin } => {
            let report = diagnosis::runtime_context::inspect(fixture_stdin)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::ModelRegistry => {
            println!("{}", serde_json::to_string(&diagnosis::model_registry::inventory()).map_err(|e| e.to_string())?);
        }
        Command::Status => {
            println!("TermSense {}", env!("CARGO_PKG_VERSION"));
            println!("platform: linux");
            println!("engine: deterministic diagnostics");
            println!("structured reasoning: available (analyze)");
            println!("unified troubleshooting: available (troubleshoot); research requires exact query approval");
            println!("knowledge retrieval: lexical (offline)");
            println!("draft knowledge: experimental isolated retrieval (draft-retrieve, knowledge-audit)");
            println!("web research: live HTTPS (opt-in)");
            println!("network required: no");
            println!("explicit command capture: available (termsense run -- COMMAND)");
            println!("automatic capture: selective opt-in Bash integration (source checkout)");
            println!("universal automatic stderr capture: unavailable");
            println!("AI inference: experimental native CPU V1 (neural-predict, explicit model)");
            println!("hybrid comparison: experimental (hybrid-analyze); production override disabled");
        }
        Command::Doctor => {
            println!("TermSense doctor");
            println!("  Linux: ok");
            println!("  Manual diagnostic CLI: available");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn read_diagnostic_input() -> Result<String, String> {
    use std::io::Read;
    const MAX_OUTPUT: usize = 64 * 1024;
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take((MAX_OUTPUT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_OUTPUT {
        return Err("diagnostic input exceeds 64 KiB".into());
    }
    String::from_utf8(bytes).map_err(|_| "diagnostic input is not valid UTF-8".into())
}
