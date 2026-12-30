//! Experimental symptom interpretation. Ground truth and repair remain external.
use super::local_snapshot::scoped::{self, State};
use super::{
    diagnostic_formats, draft_knowledge, evidence_analysis, expanded_gate, memory, neural,
    neural_ood,
};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
struct NeuralEvidence {
    candidate: Option<String>,
    relationship: &'static str,
    reason: &'static str,
    calibration: neural_ood::Assessment,
}

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    experimental: bool,
    pub diagnostic: Option<String>,
    pub reason: &'static str,
    observations: Vec<diagnostic_formats::Observation>,
    pub(super) symptom: Option<&'static str>,
    hypothesis_source: Option<&'static str>,
    supporting_lines: Vec<usize>,
    contradicting_lines: Vec<usize>,
    pub(super) possible_causes: Vec<&'static str>,
    missing_evidence: Vec<&'static str>,
    pub(super) verification_requirement: Option<&'static str>,
    reviewed_references: Vec<String>,
    capture_complete: bool,
    pub(super) local_observation: Option<scoped::Observation>,
    argument_context: Option<&'static str>,
    cause_confirmed: bool,
    production_approved: bool,
    production_override: bool,
    repair_executed: bool,
    network_used: bool,
    subprocesses_executed: bool,
    neural_inference_used: bool,
    neural: Option<NeuralEvidence>,
}

impl Report {
    fn new(complete: bool) -> Self {
        Self {
            schema_version: 1,
            experimental: true,
            diagnostic: None,
            reason: "no_interpretable_evidence",
            observations: Vec::new(),
            symptom: None,
            hypothesis_source: None,
            supporting_lines: Vec::new(),
            contradicting_lines: Vec::new(),
            possible_causes: Vec::new(),
            missing_evidence: Vec::new(),
            verification_requirement: None,
            reviewed_references: Vec::new(),
            capture_complete: complete,
            local_observation: None,
            argument_context: None,
            cause_confirmed: false,
            production_approved: false,
            production_override: false,
            repair_executed: false,
            network_used: false,
            subprocesses_executed: false,
            neural_inference_used: false,
            neural: None,
        }
    }

    fn select(&mut self, label: &str, source: &'static str) {
        self.diagnostic = Some(label.to_owned());
        self.hypothesis_source = Some(source);
        self.reason = "observed_symptom_requires_verification";
        if let Some(entry) = draft_knowledge::entry_for(label) {
            self.symptom = Some(entry.symptom);
            self.possible_causes = entry.hypotheses.to_vec();
            self.verification_requirement = Some(entry.verification);
        }
        self.missing_evidence.push(
            "An independent check tying the reported condition to this invocation and its environment.",
        );
        if label == "python.module_missing" {
            self.possible_causes = vec![
                "The requested module is unavailable to this interpreter.",
                "The command used a different interpreter or virtual environment.",
                "The effective import path does not include the module.",
            ];
            self.missing_evidence
                .push("Interpreter identity and effective import path.");
            self.verification_requirement =
                Some("Inspect the interpreter, virtual environment, and module lookup in the same execution context.");
        }
        if self.verification_requirement.is_none() {
            self.verification_requirement =
                Some("Inspect the reported condition in the original execution context.");
        }
    }

    pub fn inspect_authorized(
        &mut self,
        program: &str,
        stderr: &str,
        arguments: &[String],
        root: &Path,
    ) {
        // Refine only one specific, unresolved assertion tied to an operand.
        if self.reason != "unsupported_or_inconsistent_diagnostic" {
            return;
        }
        let [observation] = self.observations.as_slice() else {
            return;
        };
        let Some(line) = stderr.lines().nth(observation.line - 1) else {
            return;
        };
        let evidence_line = observation.line;
        let result = match (basename(program), observation.identifier.as_str()) {
            ("lsblk", "not_block_device") => {
                let Some(operand) = diagnostic_formats::non_block_operand(line) else {
                    return;
                };
                if !storage_operand(arguments, operand) {
                    return;
                }
                scoped::storage(root, operand)
            }
            ("systemctl", "severed_unit_link") => {
                let Some(unit) = systemd_operand(arguments, root) else {
                    return;
                };
                if diagnostic_formats::severed_unit_name(line) != Some(unit) {
                    return;
                }
                scoped::unit(root, unit)
            }
            _ => None,
        };
        let Some(result) = result else { return };
        let asserted_symptom = self.symptom;
        match (result.scope, result.state) {
            ("block_device_operand", State::Absent | State::DanglingDeviceLink) => {
                self.missing_evidence.clear();
                self.select("storage.device_missing", "authorized_current_metadata");
                self.symptom = asserted_symptom;
                self.reason = "current_metadata_supports_device_absence";
                self.supporting_lines.push(evidence_line);
            }
            ("offline_systemd_unit", State::DanglingUnitLink) => {
                self.missing_evidence.clear();
                self.select("systemd.unit_missing", "authorized_current_metadata");
                self.symptom = asserted_symptom;
                self.reason = "current_metadata_supports_dangling_unit";
                self.supporting_lines.push(evidence_line);
            }
            (
                _,
                State::RegularFile
                | State::OtherFileType
                | State::BlockDevice
                | State::ResolvedUnitLink,
            ) => {
                self.reason = "current_metadata_contradicts_missing_operand";
                self.missing_evidence.clear();
                self.missing_evidence
                    .push("The operand and environment at the time of failure.");
                self.contradicting_lines.push(evidence_line);
            }
            _ => self.reason = "current_metadata_inconclusive",
        }
        self.local_observation = Some(result);
    }

    pub fn attach_reviewed_memory(&mut self, path: &Path) -> Result<(), String> {
        if let Some(id) = self.diagnostic.as_deref() {
            self.reviewed_references = memory::lookup(path, id)?.source_links;
        }
        Ok(())
    }

    pub fn apply_neural(
        &mut self,
        program: &str,
        status: i32,
        text: &str,
        model: &neural::Model,
        calibration: &neural_ood::Calibration,
    ) -> Result<(), String> {
        if !(1..=128).contains(&status)
            || !self.capture_complete
            || !safe_text(text)
            || self.reason == "invalid_executable_identity"
        {
            return Ok(());
        }
        let program = basename(program);
        // Calibration binds the existing expanded-model preprocessing and
        // consensus contract. The structured filter is separate from it.
        let (prediction, embedding) = model.predict_with_embedding(program, status, text, true);
        let mut decision = expanded_gate::assess(program, status, text, true, &prediction)?;
        let assessment = calibration.restrict(&mut decision, &prediction, &embedding);
        let candidate = decision.experimental_candidate;
        let relationship = match (self.diagnostic.as_deref(), candidate.as_deref()) {
            (Some(a), Some(b)) if a == b => "corroborates_same_symptom",
            (Some(_), Some(_)) => {
                self.diagnostic = None;
                self.reason = "calibrated_neural_conflict";
                "contradicts_structured_evidence"
            }
            (None, Some(_)) => "candidate_without_structured_support",
            (_, None) => "withheld",
        };
        self.neural_inference_used = true;
        self.neural = Some(NeuralEvidence {
            candidate,
            relationship,
            reason: decision.reason,
            calibration: assessment,
        });
        Ok(())
    }
}

fn safe_text(text: &str) -> bool {
    text.len() <= 65536
        && text.is_ascii()
        && text
            .bytes()
            .all(|b| !b.is_ascii_control() || matches!(b, b'\n' | b'\r' | b'\t'))
}

fn basename(program: &str) -> &str {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if name
        .strip_prefix("python3.")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
    {
        "python3"
    } else {
        name
    }
}

#[derive(Clone, Copy)]
enum OutputOption {
    Flag,
    Columns,
    Column,
    Width,
    OptionalColumn,
}

impl OutputOption {
    fn value(self, input: &str) -> bool {
        let column = |name: &str| {
            !name.is_empty()
                && name.bytes().all(|b| {
                    b.is_ascii_alphabetic()
                        || b.is_ascii_digit()
                        || matches!(b, b'_' | b'-' | b':' | b'%')
                })
        };
        if input.len() > 512 {
            return false;
        }
        match self {
            Self::Flag => false,
            Self::Columns => {
                input.trim_start_matches('+').split(',').all(column) && !input.starts_with("++")
            }
            Self::Column | Self::OptionalColumn => column(input),
            Self::Width => input.parse::<u32>().is_ok_and(|width| width > 0),
        }
    }
}

fn storage_operand(arguments: &[String], asserted: &str) -> bool {
    use OutputOption::*;
    const FLAGS: &str = "abdiJlnOpPrs";
    if arguments.len() > 64 {
        return false;
    }
    let mut args = arguments.iter().map(String::as_str);
    let mut options = true;
    let mut seen_operand = false;
    let mut matches = 0;
    while let Some(argument) = args.next() {
        if argument.is_empty()
            || argument.len() > 1024
            || argument.bytes().any(|b| b.is_ascii_control())
        {
            return false;
        }
        if options && argument == "--" {
            options = false;
        } else if options && argument.starts_with('-') {
            if seen_operand {
                return false; // getopt permutation depends on the original environment.
            }
            if let Some(long) = argument.strip_prefix("--") {
                let (name, value) = long
                    .split_once('=')
                    .map_or((long, None), |(n, v)| (n, Some(v)));
                let option = match name {
                    "all" | "bytes" | "nodeps" | "ascii" | "json" | "list" | "noheadings"
                    | "output-all" | "paths" | "pairs" | "raw" | "inverse" => Flag,
                    "output" => Columns,
                    "sort" | "dedup" => Column,
                    "width" => Width,
                    "tree" => OptionalColumn,
                    _ => return false,
                };
                let valid = match option {
                    Flag => value.is_none(),
                    OptionalColumn => value.is_none_or(|value| option.value(value)),
                    _ => value
                        .or_else(|| args.next())
                        .is_some_and(|value| option.value(value)),
                };
                if !valid {
                    return false;
                }
            } else {
                let short = &argument[1..];
                if short.is_empty() || !short.is_ascii() {
                    return false;
                }
                for (index, flag) in short.char_indices() {
                    if FLAGS.contains(flag) {
                        continue;
                    }
                    let option = match flag {
                        'o' => Columns,
                        'x' | 'E' => Column,
                        'w' => Width,
                        'T' => OptionalColumn,
                        _ => return false,
                    };
                    let tail = &short[index + 1..];
                    let valid = if !tail.is_empty() {
                        option.value(tail)
                    } else {
                        matches!(option, OptionalColumn)
                            || args.next().is_some_and(|value| option.value(value))
                    };
                    if !valid {
                        return false;
                    }
                    break;
                }
            }
        } else {
            seen_operand = true;
            matches += usize::from(argument == asserted);
        }
    }
    matches == 1
}

fn systemd_operand<'a>(arguments: &'a [String], root: &Path) -> Option<&'a str> {
    let (scope, verb, unit) = match arguments {
        [scope, verb, unit] => (scope.strip_prefix("--root=")?, verb, unit),
        [flag, scope, verb, unit] if flag == "--root" => (scope.as_str(), verb, unit),
        _ => return None,
    };
    (Path::new(scope) == root
        && matches!(verb.as_str(), "enable" | "disable" | "reenable" | "preset"))
    .then_some(unit.as_str())
}

fn argument_context(program: &str, arguments: &[String]) -> Option<&'static str> {
    match program {
        "systemctl" if arguments.iter().any(|arg| arg == "--user") => {
            Some("user_service_manager_requested")
        }
        "systemctl" if arguments.iter().any(|arg| arg.starts_with("--root=")) => {
            Some("offline_unit_root_requested")
        }
        "python" | "python3" if arguments.first().is_some_and(|arg| arg == "-I") => {
            Some("isolated_interpreter_requested")
        }
        _ => None,
    }
}

pub fn analyze(
    program: &str,
    status: i32,
    stderr: &str,
    complete: bool,
    arguments: &[String],
) -> Report {
    let mut report = Report::new(complete && stderr.len() <= 65536);
    if !report.capture_complete {
        report.reason = "incomplete_input";
        return report;
    }
    if !safe_text(stderr) {
        report.reason = "unsupported_text";
        return report;
    }
    if !(1..=128).contains(&status) {
        report.reason = if status == 0 {
            "successful_exit_status"
        } else {
            "ambiguous_exit_status"
        };
        return report;
    }
    let program = basename(program);
    if program.is_empty()
        || program.len() > 255
        || !program
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
    {
        report.reason = "invalid_executable_identity";
        return report;
    }
    report.argument_context = argument_context(program, arguments);
    let extracted = diagnostic_formats::extract(program, status, stderr);
    report.observations = extracted.observations;
    if extracted.overflow {
        report.reason = "too_many_structured_assertions";
        return report;
    }
    if extracted.exception_chain && report.observations.len() > 1 {
        report.reason = "exception_chain_requires_context";
        report.contradicting_lines = report.observations.iter().map(|o| o.line).collect();
        return report;
    }
    if report.observations.is_empty() {
        if super::native_diagnostic::detect(program, status, stderr).is_some() {
            let core = super::reasoning::evidence_report(program, status, stderr, true, false);
            if let Some(guide) = core.native_guidance {
                report.select(guide.id, "terminal_signature");
                report.symptom = Some(guide.symptom);
                report.verification_requirement = Some(guide.check);
                report.supporting_lines.push(1);
                return report;
            }
        }
        if diagnostic_formats::filesystem_reader(program) {
            // These readers have explicit, program-owned formats. A loose
            // message alone cannot establish which operation failed.
            return report;
        }
        let fallback = evidence_analysis::analyze(program, status, &extracted.text, true);
        report.reason = fallback.reason;
        let core = fallback.production.as_ref();
        if let Some((id, source)) = fallback
            .selected_hypothesis
            .map(|id| (id, "catalog_assertion"))
            .or_else(|| {
                (fallback.reason == "no_asserted_draft_signature")
                    .then(|| {
                        core.and_then(|p| p.selected_issue.as_deref())
                            .map(|id| (id, "core_evidence"))
                    })
                    .flatten()
            })
        {
            if draft_knowledge::entry_for(id).is_some_and(|entry| entry.programs.contains(&program))
            {
                report.select(id, source);
                if let Some(candidate) = fallback
                    .evidence
                    .iter()
                    .find(|candidate| candidate.id == id)
                {
                    report.supporting_lines = candidate
                        .assertions
                        .iter()
                        .map(|assertion| assertion.line)
                        .collect();
                }

                if let Some(hypothesis) =
                    core.and_then(|p| p.hypotheses.iter().find(|candidate| candidate.id == id))
                {
                    if report.supporting_lines.is_empty() {
                        report
                            .supporting_lines
                            .clone_from(&hypothesis.evidence_lines);
                    }
                }
            }
        }
        return report;
    }
    let label = report.observations.iter().find_map(|o| o.diagnostic);
    let Some(label) = label else {
        report.reason = "unsupported_or_inconsistent_diagnostic";
        if let [observation] = report.observations.as_slice() {
            match observation.identifier.as_str() {
                "not_block_device" => {
                    report.symptom =
                        Some("The storage inventory rejected the operand as a block device.");
                    report
                        .missing_evidence
                        .push("Whether the operand exists and its current file type.");
                    report.verification_requirement = Some("Inspect only the named operand's current filesystem type in its authorized directory.");
                }
                "severed_unit_link" => {
                    report.symptom = Some("The service manager reported a severed unit-file link.");
                    report
                        .missing_evidence
                        .push("The unit link and target in the same configured unit root.");
                    report.verification_requirement = Some(
                        "Inspect the named unit link and its target in the authorized unit root.",
                    );
                }
                "invalid_unit_metadata_or_request" => {
                    report.symptom =
                        Some("The service manager rejected unit metadata or the request.");
                    report.verification_requirement =
                        Some("Review the named unit definition and the requested operation.");
                }
                "invalid_filesystem_argument" | "EINVAL" => {
                    report.symptom = Some("The command reported an invalid argument.");
                    report.verification_requirement = Some(
                        "Check the option syntax and operand type in the installed command's help.",
                    );
                }
                "EOPNOTSUPP" => {
                    report.symptom =
                        Some("The command reported that this operation is unsupported.");
                    report.verification_requirement = Some(
                        "Check whether the file type and filesystem support the requested operation.",
                    );
                }
                _ => {}
            }
        }
        return report;
    };
    let owned_filesystem_failure = diagnostic_formats::filesystem_reader(program)
        && report
            .observations
            .iter()
            .all(|observation| matches!(observation.format, diagnostic_formats::Format::OsFailure));
    if !draft_knowledge::entry_for(label)
        .is_some_and(|entry| owned_filesystem_failure || entry.programs.contains(&program))
    {
        report.reason = "outside_executable_scope";
        return report;
    }
    for observation in &report.observations {
        if observation.diagnostic == Some(label) {
            report.supporting_lines.push(observation.line);
        } else if !(program == "node"
            && observation.identifier == "Error"
            && observation.diagnostic.is_none())
        {
            report.contradicting_lines.push(observation.line);
        }
    }
    if !report.contradicting_lines.is_empty() {
        report.reason = "conflicting_structured_evidence";
        report
            .missing_evidence
            .push("Which asserted failure belongs to the command outcome under investigation.");
        return report;
    }
    report.select(label, "program_diagnostic_format");
    report
}
