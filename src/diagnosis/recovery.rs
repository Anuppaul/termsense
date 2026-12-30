//! Evidence-bound recovery for argument, archive and environment failures.
//! Keep a human decision explicit when stderr cannot determine an operand.
mod archives;
mod choice;
mod commands;
mod inputs;
mod paths;
mod review;
mod tar;
mod tools;

pub(super) use choice::supply;

use super::dynamic_knowledge::CommandKnowledge;
use super::dynamic_reason::{
    Abstention, Compatibility, ErrorCategory, ErrorContext, EvidenceKind, EvidenceRef,
    ManualRepair, SolutionDecision,
};
use super::repair_local::{
    self, filesystem::ScopedPath, CheckKind, RepairAbstention, RepairReport, RepairSourceKind,
    ReportCategory,
};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub(super) struct Recovery {
    pub(super) issue: &'static str,
    pub(super) required_input: &'static str,
    pub(super) repair_input_keys: &'static [&'static str],
    pub(super) repair_input_requires_scope: bool,
    operator_supplied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) occupied_output: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    required_mib: Option<u32>,
    instruction: &'static str,
    verification: &'static str,
    #[serde(skip)]
    category: ErrorCategory,
    #[serde(skip)]
    detail: Option<&'static str>,
    #[serde(skip)]
    edit: Option<Edit>,
}

struct Edit {
    argv: Vec<String>,
    replacement: String,
    effect: &'static str,
    observation: Option<RepairSourceKind>,
}

impl Recovery {
    fn new(
        issue: &'static str,
        category: ErrorCategory,
        required_input: &'static str,
        instruction: &'static str,
        verification: &'static str,
    ) -> Self {
        Self {
            issue,
            category,
            required_input,
            repair_input_keys: &[],
            repair_input_requires_scope: false,
            operator_supplied: false,
            occupied_output: None,
            required_mib: None,
            instruction,
            verification,
            detail: None,
            edit: None,
        }
    }

    fn detail(mut self, category: &'static str) -> Self {
        self.detail = Some(category);
        self
    }

    fn replace(
        mut self,
        args: &[String],
        index: usize,
        replacement: &str,
        effect: &'static str,
    ) -> Self {
        let mut argv = args.to_vec();
        argv[index] = replacement.into();
        self.edit = Some(Edit {
            argv,
            replacement: replacement.into(),
            effect,
            observation: None,
        });
        self
    }

    fn observed(mut self, source: RepairSourceKind) -> Self {
        if let Some(edit) = &mut self.edit {
            edit.observation = Some(source);
        }
        self
    }
}

fn simple(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn operand(value: &str) -> bool {
    !value.starts_with('-')
        && value.split('/').all(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
        })
}

fn system_command(context: &ErrorContext, known: &CommandKnowledge) -> bool {
    let program = context.executable.as_str();
    if program != known.requested || program.contains('/') {
        return false;
    }
    let path = &known.executable;
    if !matches!(
        path.parent().and_then(Path::to_str),
        Some("/usr/bin" | "/bin")
    ) {
        return false;
    }
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name == program
        || (program == "python3"
            && name
                .strip_prefix("python3.")
                .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())))
        || (program == "awk" && matches!(name, "mawk" | "gawk"))
        || (program == "cc"
            && (matches!(name, "gcc" | "clang")
                || name.rsplit_once("gcc-").is_some_and(|(_, version)| {
                    !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())
                })))
}

pub(super) fn supported(program: &str) -> bool {
    matches!(
        program,
        "cat"
            | "python3"
            | "perl"
            | "diff"
            | "find"
            | "stat"
            | "tr"
            | "awk"
            | "gzip"
            | "bzip2"
            | "xz"
            | "unzip"
            | "tar"
            | "jq"
            | "openssl"
            | "make"
            | "cc"
            | "date"
            | "dd"
            | "sha256sum"
            | "ln"
            | "patch"
            | "curl"
    )
}

pub(super) fn recognize(
    context: &mut ErrorContext,
    stderr: &str,
    known: Option<&CommandKnowledge>,
    root: Option<&Path>,
) -> Option<Recovery> {
    if !system_command(context, known?)
        || !((1..=125).contains(&context.status)
            || (context.status == 255 && context.executable == "perl"))
        || context.argv.len() > 12
        || context.argv.iter().any(|arg| {
            arg.len() > 256 || !arg.is_ascii() || arg.bytes().any(|b| b.is_ascii_control())
        })
        || stderr.len() > 8192
        || !stderr.is_ascii()
        || stderr.bytes().any(|b| {
            b.is_ascii_control()
                && !matches!(b, b'\n' | b'\t')
                && !(context.executable == "curl" && b == b'\r')
        })
        || context.rejected_argument.is_some()
        || context.category == ErrorCategory::ExpectedNonMatch
    {
        return None;
    }
    let text = stderr.strip_suffix('\n').unwrap_or(stderr);
    let mut finding = commands::recognize(context, text)
        .or_else(|| archives::recognize(context, text, root))
        .or_else(|| inputs::recognize(context, text, root))
        .or_else(|| paths::recognize(context, text, root))
        .or_else(|| tools::recognize(context, text))?;
    finding.repair_input_keys = choice::keys(&finding, &context.argv);
    finding.repair_input_requires_scope = finding.repair_input_keys.iter().any(|key| {
        matches!(
            *key,
            "new-output"
                | "new-link"
                | "new-directory"
                | "approved-ca"
                | "trusted-manifest"
                | "reviewed-patch"
        )
    });
    finding.occupied_output = root.and_then(|dir| review::occupied(context, finding.issue, dir));
    context.category = finding.category;
    context.hypothesis = Some(finding.instruction.into());
    context
        .missing_evidence
        .retain(|item| item != super::dynamic_reason::MISSING_SIGNATURE);
    Some(finding)
}

pub(super) fn apply(
    finding: Option<Recovery>,
    decision: &mut SolutionDecision,
    report: Option<&mut RepairReport>,
) {
    let (Some(mut finding), Some(report)) = (finding, report) else {
        return;
    };
    if !matches!(
        decision,
        SolutionDecision::Abstain(Abstention::UnconfirmedParserRejection)
    ) || report.manual_repair.is_some()
        || matches!(
            report.abstention,
            Some(RepairAbstention::ConflictingEvidence | RepairAbstention::Ambiguous)
        )
    {
        return;
    }
    if let Some(detail) = finding.detail {
        report.category = ReportCategory::Detail(detail);
    }
    // Keep the original resource conflict in observed_failure. Identify the
    // incompatible destination in the repair plan only with current evidence.
    if let Some(path) = &finding.occupied_output {
        if !report.safety.observation_authorized {
            return;
        }
        report.category = ReportCategory::General(ErrorCategory::InvalidInput);
        repair_local::local_evidence(report, RepairSourceKind::ScopedFilesystemMetadata, path);
        if let Some(check) = report.required_diagnostic_checks.first_mut() {
            check.resource = Some(path.clone());
        }
    }
    if let Some(check) = report.required_diagnostic_checks.first_mut() {
        check.kind = CheckKind::NativeDiagnostic;
        check.instruction = finding.instruction;
    }
    report.post_repair_verification = Some(finding.verification);
    if let Some(edit) = finding.edit.take() {
        let mut source = if finding.operator_supplied && finding.repair_input_requires_scope {
            repair_local::local_evidence(
                report,
                RepairSourceKind::ScopedFilesystemMetadata,
                "operator-selected paths",
            );
            "original arguments, diagnostic, operator input and scoped path metadata"
        } else if finding.operator_supplied {
            "original arguments, native diagnostic and operator-supplied repair input"
        } else {
            "original arguments and native diagnostic"
        };
        if let Some(kind) = edit.observation {
            if !report.safety.observation_authorized {
                return;
            }
            let observed = if finding.issue == "archive.member" {
                "selected archive header and directory"
            } else {
                &edit.replacement
            };
            repair_local::local_evidence(report, kind, observed);
            source = "original arguments and authorized file observation";
        }
        report.abstention = None;
        report.safety.original_command_effects_require_review = true;
        report.expected_outcome = Some(edit.effect);
        *decision = SolutionDecision::Recommend(ManualRepair {
            argv: edit.argv,
            replacement: edit.replacement,
            root_cause: finding.instruction.into(),
            verification: finding.verification.into(),
            expected_outcome: edit.effect.into(),
            sources: vec![EvidenceRef {
                location: source.into(),
                section: Some(finding.issue.into()),
                kind: EvidenceKind::NativeDiagnostic,
                compatibility: Compatibility::Installed,
            }],
        });
    }
    report.recovery = Some(finding);
}

// curl redraws its numeric progress line with carriage returns. Accept only
// the complete meter followed by one error line, never arbitrary CR output.
pub(super) fn curl_diagnostic(text: &str) -> Option<&str> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    if text.len() > 8192 || !text.is_ascii() {
        return None;
    }
    let mut lines = text.split('\n');
    let first = lines.next()?;
    if first.starts_with("curl: ") {
        return (lines.next().is_none() && !first.contains('\r')).then_some(first);
    }
    let columns = "% Total % Received % Xferd Average Speed Time Time Time Current";
    let labels = "Dload Upload Total Spent Left Speed";
    let second = lines.next()?;
    if !first.split_ascii_whitespace().eq(columns.split(' '))
        || !second.split_ascii_whitespace().eq(labels.split(' '))
        || second.contains('\r')
        || first.contains('\r')
        || text
            .bytes()
            .any(|b| b.is_ascii_control() && !matches!(b, b'\r' | b'\n'))
    {
        return None;
    }
    let meter = lines.next()?.strip_prefix('\r')?;
    for row in meter.split('\r') {
        if row.split_ascii_whitespace().count() != 12
            || !row
                .bytes()
                .all(|b| b.is_ascii_digit() || b" :.-".contains(&b))
        {
            return None;
        }
    }
    let message = lines.next()?;
    (lines.next().is_none() && message.starts_with("curl: ") && !message.contains('\r'))
        .then_some(message)
}

#[cfg(test)]
mod tests {
    use super::curl_diagnostic;

    #[test]
    fn only_strip_the_native_progress_meter() {
        let header = "% Total % Received % Xferd Average Speed Time Time Time Current";
        let labels = "Dload Upload Total Spent Left Speed";
        let row = " 0 0 0 0 0 0 0 0 --:--:-- --:--:-- --:--:-- 0";
        let error = "curl: (22) The requested URL returned error: 404";
        let full = format!("{header}\n{labels}\n\r{row}\r{row}\n{error}\n");
        assert_eq!(curl_diagnostic(&full), Some(error));
        assert_eq!(curl_diagnostic(error), Some(error));
        for bad in [
            full.replace(row, "ignored"),
            full.replace(row, "1 2"),
            full.replace(row, "\x1b[2J"),
            full.replace(labels, "other warning"),
            full.replace(error, "curl: (7) problem\rhidden"),
            format!("{full}second error"),
        ] {
            assert!(curl_diagnostic(&bad).is_none());
        }
    }
}
