mod diagnosis;

use clap::{Args, FromArgMatches, Parser, Subcommand};
use std::ffi::{OsStr, OsString};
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
        /// Keep terminal descriptors intact and execute the application directly.
        #[arg(long)]
        passthrough: bool,
        /// Internal entry point for shell adapters' bounded syntax candidates.
        #[arg(long, hide = true, conflicts_with = "passthrough")]
        automatic_syntax: bool,
        /// Authorize bounded read-only checks within this absolute directory.
        #[arg(long, conflicts_with_all = ["passthrough", "automatic_syntax"])]
        observe_root: Option<std::path::PathBuf>,
        #[arg(required = true, num_args = 1.., trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<std::ffi::OsString>,
    },
    /// Review a public search phrase. No network access without --approve.
    Search {
        /// Send only these public words to Mwmbl, GitHub Issues and Stack Exchange.
        #[arg(long)]
        approve: bool,
        /// Print structured provider results and manual checks.
        #[arg(long)]
        json: bool,
        /// Compare these explicitly reviewed public HTTPS pages instead of searching providers.
        #[arg(long = "source", value_name = "HTTPS_URL")]
        sources: Vec<String>,
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// Check a command name without executing it. Local by default.
    Fix {
        /// Print the offline command-name lookup as JSON.
        #[arg(long, conflicts_with = "search")]
        json: bool,
        /// Look up a catalog tool or review an exact public name query in the foreground.
        #[arg(long)]
        search: bool,
        #[arg(required = true, last = true)]
        command: Vec<OsString>,
    },
    /// Internal shell hook for a native command lookup failure.
    #[command(hide = true)]
    ShellMissing {
        #[arg(last = true)]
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
    /// Discover trusted installed command metadata without launching the executable.
    #[command(name = "command-knowledge")]
    Knowledge {
        executable: String,
        /// Inspect package-verified documentation using an active webpage-session grant.
        #[arg(long)]
        official: bool,
    },
    /// Analyze supplied stderr against dynamically discovered local command knowledge.
    DynamicDiagnose {
        #[arg(long)]
        status: u8,
        /// Authorize bounded read-only checks within this absolute directory.
        #[arg(long)]
        observe_root: Option<std::path::PathBuf>,
        /// Inspect package-verified documentation using an active webpage-session grant.
        #[arg(long)]
        official: bool,
        /// Supply one non-secret recovery choice per field. Never runs a repair.
        #[arg(long, value_name = "KEY=VALUE", conflicts_with = "official")]
        repair_input: Vec<String>,
        #[arg(required = true, last = true)]
        command: Vec<OsString>,
    },
    /// Produce a structured reasoning report from bounded stderr supplied on stdin.
    Analyze(AnalyzeArgs),
    /// Explain experimental catalog evidence and manual checks without a model.
    EvidenceAnalyze {
        /// Executable name or path; diagnostic text is read from stdin.
        program: String,
        #[arg(long)]
        status: i32,
        /// Mark output as incomplete; suppress diagnostic hypotheses.
        #[arg(long)]
        incomplete: bool,
    },
    /// Interpret structured experimental evidence and suggest manual verification.
    Interpret(InterpretArgs),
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
        /// Use a pinned expanded model for optional local solution recall.
        #[arg(long, requires_all = ["memory", "memory_model_sha256"])]
        memory_model: Option<std::path::PathBuf>,
        #[arg(long, requires = "memory_model")]
        memory_model_sha256: Option<String>,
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
    NeuralExpanded(NeuralExpandedArgs),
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
        /// Record an unsuccessful attempt based on this source for this issue.
        #[arg(long, conflicts_with = "reject")]
        failed: bool,
        /// Record a user-observed successful attempt based on this source.
        #[arg(long, conflicts_with_all = ["reject", "failed"])]
        succeeded: bool,
        /// Read a reviewed solution summary, steps, verification, and optional environment from JSON.
        #[arg(long, conflicts_with_all = ["reject", "failed", "succeeded"])]
        solution_stdin: bool,
        /// Compare the saved solution digest before replacing its notes.
        #[arg(long, requires = "solution_stdin")]
        expect_solution_sha256: Option<String>,
    },
    /// Retrieve reviewed references from a local store.
    MemoryLookup {
        issue: String,
        #[arg(long)]
        store: std::path::PathBuf,
        /// Compare saved solution context with a caller-supplied environment JSON on stdin.
        #[arg(long)]
        environment_stdin: bool,
    },
    /// Rank reviewed solutions by similarity to a supplied symptom using an explicit expanded model.
    MemorySearch {
        program: String,
        #[arg(long)]
        status: i32,
        #[arg(long)]
        store: std::path::PathBuf,
        #[arg(long)]
        model: std::path::PathBuf,
        #[arg(long)]
        sha256: String,
        #[arg(long)]
        incomplete: bool,
    },
    /// Copy a validated memory snapshot to a new private backup file.
    MemoryBackup {
        #[arg(long)]
        store: std::path::PathBuf,
        #[arg(long)]
        output: std::path::PathBuf,
    },
    /// Recover a validated backup into a new private store.
    MemoryRestore {
        #[arg(long)]
        backup: std::path::PathBuf,
        #[arg(long)]
        store: std::path::PathBuf,
    },
    /// Repack reviewed memory and remove unreferenced solution payloads.
    MemoryCompact {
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
    /// View, grant or revoke authorization for automatic terminal research.
    ResearchPolicy {
        #[command(subcommand)]
        command: diagnosis::research_policy::PolicyCommand,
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
    SoftwareContext { program: String },
    /// Assess saved solution candidates against explicit or detected local system context.
    ResearchAssess {
        #[arg(
            long,
            required_unless_present = "auto_context",
            conflicts_with = "auto_context"
        )]
        os: Option<String>,
        #[arg(
            long,
            required_unless_present = "auto_context",
            conflicts_with = "auto_context"
        )]
        os_version: Option<String>,
        #[arg(long)]
        auto_context: bool,
        #[arg(long)]
        query: String,
        /// Name of the executable whose installed release was verified.
        #[arg(long, requires = "software_version")]
        software: Option<String>,
        #[arg(long, requires = "software")]
        software_version: Option<String>,
        /// Consult manually recorded source outcomes for the given issue.
        #[arg(long, requires = "issue")]
        memory: Option<std::path::PathBuf>,
        #[arg(long, requires = "memory")]
        issue: Option<String>,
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
    /// Report compiled model identity without loading or evaluating it.
    EmbeddedModelIdentity,
    /// Report the diagnostic engine's current capabilities.
    Status,
    /// Check whether the diagnostic engine can run.
    Doctor,
}

#[derive(Args, Debug, PartialEq, Eq)]
struct AnalyzeArgs {
    program: String,
    #[arg(long)]
    status: i32,
    #[arg(long)]
    incomplete: bool,
    /// Inspect current local metadata; disabled by default for historical input.
    #[arg(long)]
    local_context: bool,
}

#[derive(Args, Debug)]
struct InterpretArgs {
    program: String,
    #[arg(long)]
    status: i32,
    #[arg(long)]
    incomplete: bool,
    /// One recorded command argument. No arguments are executed.
    #[arg(long = "arg", allow_hyphen_values = true)]
    arguments: Vec<String>,
    /// Read reviewed source references from an explicitly supplied local store.
    #[arg(long)]
    memory: Option<std::path::PathBuf>,
    /// Authorize operand-specific metadata checks within this absolute directory.
    #[arg(long)]
    context_root: Option<std::path::PathBuf>,
    #[arg(long, conflicts_with = "embedded", requires_all = ["sha256", "calibration", "calibration_sha256"])]
    model: Option<std::path::PathBuf>,
    #[arg(long, requires_all = ["sha256", "calibration", "calibration_sha256"])]
    embedded: bool,
    #[arg(long, requires = "calibration")]
    sha256: Option<String>,
    #[arg(long, requires_all = ["sha256", "calibration_sha256"])]
    calibration: Option<std::path::PathBuf>,
    #[arg(long, requires = "calibration")]
    calibration_sha256: Option<String>,
}

impl InterpretArgs {
    fn run(self) -> Result<(), String> {
        if !(0..=255).contains(&self.status) {
            return Err("shell exit status must be between 0 and 255".into());
        }
        if self.calibration.is_some() && !(self.embedded || self.model.is_some()) {
            return Err("Select an embedded or external model with the calibration".into());
        }
        let text = read_diagnostic_input()?;
        let mut report = diagnosis::interpretation::analyze(
            &self.program,
            self.status,
            &text,
            !self.incomplete,
            &self.arguments,
        );
        if let Some(root) = self.context_root.as_deref() {
            report.inspect_authorized(&self.program, &text, &self.arguments, root);
        }
        if let (Some(path), Some(model_pin), Some(calibration_pin)) =
            (self.calibration, self.sha256, self.calibration_sha256)
        {
            let model = if self.embedded {
                #[cfg(feature = "embedded-model")]
                {
                    diagnosis::neural::Model::load_embedded(&model_pin)?
                }
                #[cfg(not(feature = "embedded-model"))]
                {
                    return Err("Embedded model is not enabled in this build".into());
                }
            } else {
                let external = self.model.as_deref().ok_or("Missing model path")?;
                diagnosis::neural::Model::load_expanded(external, &model_pin)?
            };
            let calibration = diagnosis::neural_ood::Calibration::load(
                &path,
                &calibration_pin,
                &model_pin,
                &model,
            )?;
            report.apply_neural(&self.program, self.status, &text, &model, &calibration)?;
        }
        if let Some(path) = self.memory.as_deref() {
            report.attach_reviewed_memory(path)?;
        }
        println!(
            "{}",
            serde_json::to_string(&report).map_err(|error| error.to_string())?
        );
        Ok(())
    }
}

#[derive(Args, Debug, PartialEq, Eq)]
struct NeuralExpandedArgs {
    program: String,
    #[arg(long)]
    status: i32,
    #[arg(
        long,
        required_unless_present = "embedded",
        conflicts_with = "embedded"
    )]
    model: Option<std::path::PathBuf>,
    /// Use the explicitly compiled experimental model, not an external file.
    #[arg(long, conflicts_with = "model")]
    embedded: bool,
    #[arg(long)]
    sha256: String,
    /// Apply an experimental OOD calibration report bound to this model.
    #[arg(long, requires = "calibration_sha256")]
    calibration: Option<std::path::PathBuf>,
    #[arg(long, requires = "calibration")]
    calibration_sha256: Option<String>,
    #[arg(long)]
    incomplete: bool,
}

// Build just the arguments for the frequent cold inference command. Clap
// still owns the argument definitions. The complete CLI renders help and
// errors, including any root-level context.
fn try_parse_expanded(args: impl IntoIterator<Item = OsString>) -> Option<Cli> {
    let mut args = args.into_iter();
    if args.nth(1).as_deref() != Some(OsStr::new("neural-expanded")) {
        return None;
    }
    let command = NeuralExpandedArgs::augment_args(
        clap::Command::new("neural-expanded").no_binary_name(true),
    );
    let mut matches = command.try_get_matches_from(args).ok()?;
    let args = NeuralExpandedArgs::from_arg_matches_mut(&mut matches).ok()?;
    Some(Cli {
        command: Command::NeuralExpanded(args),
    })
}

// Only the explicit separator form is unambiguous. Everything else retains
// the complete Clap parser, including help, missing arguments and flags.
fn try_parse_run(args: impl IntoIterator<Item = OsString>) -> Option<Cli> {
    let mut args = args.into_iter();
    if args.nth(1).as_deref() != Some(OsStr::new("run"))
        || args.next().as_deref() != Some(OsStr::new("--"))
    {
        return None;
    }
    let command: Vec<_> = args.collect();
    if command.is_empty() {
        return None;
    }
    Some(Cli {
        command: Command::Run {
            command,
            passthrough: false,
            automatic_syntax: false,
            observe_root: None,
        },
    })
}

fn try_parse_analyze(args: impl IntoIterator<Item = OsString>) -> Option<Cli> {
    let mut args = args.into_iter();
    if args.nth(1).as_deref() != Some(OsStr::new("analyze")) {
        return None;
    }
    let command = AnalyzeArgs::augment_args(clap::Command::new("analyze").no_binary_name(true));
    let mut matches = command.try_get_matches_from(args).ok()?;
    let args = AnalyzeArgs::from_arg_matches_mut(&mut matches).ok()?;
    Some(Cli {
        command: Command::Analyze(args),
    })
}

fn main() -> ExitCode {
    if !cfg!(target_os = "linux") {
        eprintln!("TermSense is Linux-only.");
        return ExitCode::FAILURE;
    }

    let cli = try_parse_run(std::env::args_os())
        .or_else(|| try_parse_expanded(std::env::args_os()))
        .or_else(|| try_parse_analyze(std::env::args_os()))
        .unwrap_or_else(Cli::parse);
    match run(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("termsense: {err}");
            ExitCode::FAILURE
        }
    }
}

fn absolute_observation_root(
    root: Option<&std::path::Path>,
) -> Result<Option<&std::path::Path>, String> {
    if root.is_some_and(|path| !path.is_absolute()) {
        return Err("--observe-root requires an absolute directory".into());
    }
    Ok(root)
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    match cli.command {
        Command::Run {
            command,
            passthrough,
            automatic_syntax,
            observe_root,
        } => {
            let observe_root = absolute_observation_root(observe_root.as_deref())?;
            let status =
                if passthrough || std::env::var("TERMSENSE_OUTPUT").as_deref() == Ok("quiet") {
                    diagnosis::terminal_capture::run_passthrough(&command)
                } else if automatic_syntax {
                    diagnosis::terminal_capture::run_automatic_syntax(&command)
                } else {
                    diagnosis::terminal_capture::run(&command, observe_root)
                };
            return Ok(ExitCode::from(status));
        }
        Command::Search {
            approve,
            json,
            sources,
            words,
        } => {
            diagnosis::web_search::search(&words.join(" "), approve, json, &sources)?;
        }
        Command::Fix {
            json,
            search,
            command,
        } => {
            diagnosis::command_lookup::inspect(&command, json, search);
        }
        Command::ShellMissing { command } => {
            diagnosis::terminal_capture::shell_missing(&command);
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
        Command::Knowledge {
            executable,
            official,
        } => {
            let report = diagnosis::dynamic_engine::inspect(&executable, official)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|err| err.to_string())?
            );
        }
        Command::DynamicDiagnose {
            status,
            official,
            observe_root,
            repair_input,
            command,
        } => {
            let observe_root = absolute_observation_root(observe_root.as_deref())?;
            let report = diagnosis::dynamic_engine::inspect_failure(
                status,
                &command,
                official,
                observe_root,
                &repair_input,
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|err| err.to_string())?
            );
        }
        Command::Analyze(AnalyzeArgs {
            program,
            status,
            incomplete,
            local_context,
        }) => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::reasoning::analyze(
                &program,
                status,
                &output,
                !incomplete,
                &[],
                local_context,
            );
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::EvidenceAnalyze {
            program,
            status,
            incomplete,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report =
                diagnosis::evidence_analysis::analyze(&program, status, &output, !incomplete);
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::Interpret(args) => args.run()?,
        Command::Troubleshoot {
            program,
            status,
            incomplete,
            local,
            approve_probes,
            memory,
            memory_model,
            memory_model_sha256,
            model,
            provider,
            approve_query,
            arguments,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::troubleshoot::run(
                &program,
                status,
                &output,
                !incomplete,
                &arguments,
                diagnosis::troubleshoot::Options {
                    model: model.as_deref(),
                    local,
                    approve_probes,
                    memory: memory.as_deref(),
                    memory_model: memory_model.as_deref().zip(memory_model_sha256.as_deref()),
                    provider,
                    approved_query: approve_query.as_deref(),
                },
            );
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::NeuralExpanded(NeuralExpandedArgs {
            program,
            status,
            model,
            embedded,
            sha256,
            calibration,
            calibration_sha256,
            incomplete,
        }) => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let model = if embedded {
                #[cfg(feature = "embedded-model")]
                {
                    diagnosis::neural::Model::load_embedded(&sha256)?
                }
                #[cfg(not(feature = "embedded-model"))]
                {
                    return Err("Embedded model is not enabled in this build".into());
                }
            } else {
                let path = model.as_deref().ok_or("Missing external model path")?;
                diagnosis::neural::Model::load_expanded(path, &sha256)?
            };
            let (report, embedding) =
                model.predict_with_embedding(&program, status, &output, !incomplete);
            let mut decision =
                diagnosis::expanded_gate::assess(&program, status, &output, !incomplete, &report)?;
            let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            if let Some((path, pin)) = calibration.zip(calibration_sha256) {
                let calibration =
                    diagnosis::neural_ood::Calibration::load(&path, &pin, &sha256, &model)?;
                let assessment = calibration.restrict(&mut decision, &report, &embedding);
                value["ood"] = serde_json::to_value(assessment).map_err(|e| e.to_string())?;
            }
            value["consensus"] = serde_json::to_value(decision).map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string(&value).map_err(|e| e.to_string())?
            );
        }
        Command::NeuralPredict {
            program,
            status,
            model,
            incomplete,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let model = diagnosis::neural::Model::load(&model)?;
            let report = model.predict(&program, status, &output, !incomplete);
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::Investigate {
            program,
            status,
            incomplete,
            arguments,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::local_snapshot::inspect(
                &program,
                status,
                &output,
                !incomplete,
                &arguments,
            );
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::HybridAnalyze {
            program,
            status,
            model,
            incomplete,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report = diagnosis::hybrid::analyze(
                &program,
                status,
                &output,
                !incomplete,
                model.as_deref(),
            )?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::MemoryRecord {
            issue,
            source,
            store,
            reviewed,
            reject,
            failed,
            succeeded,
            solution_stdin,
            expect_solution_sha256,
        } => {
            if !reviewed {
                return Err("Explicit review required".into());
            }
            let disposition = match (failed, succeeded, reject) {
                (true, _, _) => diagnosis::memory::Disposition::FailedSolution,
                (_, true, _) => diagnosis::memory::Disposition::SuccessfulSolution,
                (_, _, true) => diagnosis::memory::Disposition::RejectedReference,
                _ => diagnosis::memory::Disposition::ReviewedReference,
            };
            let solution = if solution_stdin {
                Some(diagnosis::memory::Solution::from_json(
                    &read_memory_input()?
                )?)
            } else {
                None
            };
            let report = diagnosis::memory::record(
                &store,
                &issue,
                &source,
                disposition,
                solution,
                expect_solution_sha256.as_deref(),
            )?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::MemoryLookup {
            issue,
            store,
            environment_stdin,
        } => {
            let mut report = diagnosis::memory::lookup(&store, &issue)?;
            if environment_stdin {
                report.assess_environment(&diagnosis::memory::Environment::from_json(
                    &read_memory_input()?,
                )?);
            }
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::MemorySearch {
            program,
            status,
            store,
            model,
            sha256,
            incomplete,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let model = diagnosis::neural::Model::load_expanded(&model, &sha256)?;
            let report =
                diagnosis::memory::search(&store, &model, &program, status, &output, !incomplete)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::MemoryBackup { store, output } => {
            let stored_entries = diagnosis::memory::copy_store(&store, &output)?;
            println!(
                "{}",
                serde_json::json!({ "stored_entries": stored_entries })
            );
        }
        Command::MemoryRestore { backup, store } => {
            let stored_entries = diagnosis::memory::copy_store(&backup, &store)?;
            println!(
                "{}",
                serde_json::json!({ "stored_entries": stored_entries })
            );
        }
        Command::MemoryCompact { store } => {
            let stored_entries = diagnosis::memory::compact_store(&store)?;
            println!(
                "{}",
                serde_json::json!({ "stored_entries": stored_entries })
            );
        }
        Command::VerifyOutcome => {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take(512 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "Unable to read verification input")?;
            let report = diagnosis::verification::compare(&bytes)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::KnowledgeAudit => {
            let report = diagnosis::draft_knowledge::audit()?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::DraftRetrieve {
            program,
            status,
            incomplete,
        } => {
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let output = read_diagnostic_input()?;
            let report =
                diagnosis::draft_knowledge::retrieve(&program, status, &output, !incomplete)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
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
        Command::ResearchPolicy { command } => command.run()?,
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
                println!(
                    "{}",
                    serde_json::to_string(&report).map_err(|e| e.to_string())?
                );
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
            println!(
                "{}",
                diagnosis::solutions::discover(provider, &query, &bytes)?
            );
        }
        Command::PackageContext {
            package,
            dpkg_status_stdin,
        } => {
            let report = diagnosis::package_context::inspect(&package, dpkg_status_stdin)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::SoftwareContext { program } => {
            let report = diagnosis::software_context::inspect(&program)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
        }
        Command::ResearchAssess {
            os,
            os_version,
            auto_context,
            query,
            software,
            software_version,
            memory,
            issue,
        } => {
            let (os, os_version, source) = if auto_context {
                let local = diagnosis::system_context::local()?;
                (
                    local
                        .os
                        .ok_or("Local OS is unknown; supply explicit context")?,
                    local.os_version,
                    "local",
                )
            } else {
                (os.ok_or("Missing --os")?, os_version, "explicit")
            };
            use std::io::Read;
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take((diagnosis::context::MAX_INPUT + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|_| "Unable to read assessment input".to_string())?;
            let installed = software.as_deref().zip(software_version.as_deref());
            let mut report = diagnosis::context::assess_with_version(
                &os,
                os_version.as_deref(),
                &query,
                &bytes,
                installed,
            )?;
            if let Some((path, issue)) = memory.as_deref().zip(issue.as_deref()) {
                let history = diagnosis::memory::lookup(path, issue)?;
                report.apply_failed_sources(&history.failed_source_links);
            }
            let mut value = serde_json::to_value(report).map_err(|e| e.to_string())?;
            value["context_source"] = serde_json::json!(source);
            println!(
                "{}",
                serde_json::to_string(&value).map_err(|e| e.to_string())?
            );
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
        Command::EmbeddedModelIdentity => {
            println!(
                "{}",
                serde_json::to_string(&diagnosis::model_registry::embedded_identity())
                    .map_err(|e| e.to_string())?
            );
        }
        Command::ModelRegistry => {
            println!(
                "{}",
                serde_json::to_string(&diagnosis::model_registry::inventory())
                    .map_err(|e| e.to_string())?
            );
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
            println!("shell integration: automatic selective capture in configured interactive Bash, Zsh, and Fish sessions");
            println!("universal automatic stderr capture: unavailable");
            println!("AI inference: experimental native CPU V1 and V2; explicit models and optional V2 calibration");
            println!(
                "hybrid comparison: experimental (hybrid-analyze); production override disabled"
            );
        }
        Command::Doctor => {
            println!("TermSense doctor");
            println!("  Linux: ok");
            println!("  Manual diagnostic CLI: available");
            diagnosis::doctor::report_installations();
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn read_memory_input() -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(diagnosis::memory::MAX_SOLUTION_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read memory input")?;
    Ok(bytes)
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

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn analyze_parser_matches_complete_cli() {
        for args in [
            vec!["termsense", "analyze", "git", "--status", "128"],
            vec![
                "termsense",
                "analyze",
                "--status=1",
                "--incomplete",
                "--local-context",
                "--",
                "git",
            ],
        ] {
            let full = Cli::try_parse_from(args.clone()).unwrap();
            let fast = try_parse_analyze(args.into_iter().map(OsString::from)).unwrap();
            let (Command::Analyze(full), Command::Analyze(fast)) = (full.command, fast.command)
            else {
                panic!("expected analyze");
            };
            assert_eq!(full, fast);
        }
        for args in [
            vec!["termsense", "analyze", "--help"],
            vec!["termsense", "analyze", "git"],
            vec!["termsense", "analyze", "git", "--status", "bad"],
        ] {
            assert!(try_parse_analyze(args.into_iter().map(OsString::from)).is_none());
        }
    }

    #[test]
    fn explicit_run_parser_matches_complete_cli() {
        for command in [
            vec!["/bin/true"],
            vec!["printf", "--help", "%s", "a b"],
            vec!["--", "--passthrough"],
            vec!["", "argument"],
        ] {
            let args: Vec<_> = ["termsense", "run", "--"]
                .into_iter()
                .chain(command)
                .map(OsString::from)
                .collect();
            let full = Cli::try_parse_from(args.clone()).unwrap();
            let fast = try_parse_run(args).unwrap();
            assert_eq!(format!("{:?}", full.command), format!("{:?}", fast.command));
        }
        for args in [
            vec!["termsense", "run", "--"],
            vec!["termsense", "run", "--help"],
            vec!["termsense", "run", "--passthrough", "--", "true"],
        ] {
            assert!(try_parse_run(args.into_iter().map(OsString::from)).is_none());
        }
    }

    #[test]
    fn embedded_and_external_model_sources_are_exclusive() {
        let args = [
            "termsense",
            "neural-expanded",
            "git",
            "--status",
            "128",
            "--sha256",
            "pin",
        ];
        assert!(Cli::try_parse_from(args).is_err());
        assert!(Cli::try_parse_from(args.into_iter().chain(["--embedded"])).is_ok());
        assert!(Cli::try_parse_from(args.into_iter().chain(["--model", "fixture"])).is_ok());
        assert!(
            Cli::try_parse_from(args.into_iter().chain(["--embedded", "--model", "fixture"]))
                .is_err()
        );
    }

    #[test]
    fn cold_inference_parser_matches_complete_cli() {
        let args = [
            "termsense",
            "neural-expanded",
            "--sha256=pin",
            "--model",
            "/fixture/model",
            "--status=128",
            "--calibration-sha256",
            "cal-pin",
            "--calibration",
            "/fixture/calibration",
            "--incomplete",
            "--",
            "git",
        ];
        let full = Cli::try_parse_from(args).unwrap();
        let fast = try_parse_expanded(args.map(OsString::from)).unwrap();
        let (Command::NeuralExpanded(full), Command::NeuralExpanded(fast)) =
            (full.command, fast.command)
        else {
            panic!("expected expanded inference");
        };
        assert_eq!(full, fast);

        for argument in ["--help", "--version", "--unexpected"] {
            assert!(try_parse_expanded(
                ["termsense", "neural-expanded", argument].map(OsString::from)
            )
            .is_none());
        }
    }
}
