//! Offline question/answer linkage; all evidence remains unverified.
use super::evidence::{normalize_with_limit, Evidence, MAX_RESPONSE};
use super::research::Provider;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_INPUT: usize = 2 * MAX_RESPONSE;
const MAX_QUESTIONS: usize = 5;
const MAX_ANSWERS: usize = 100;

#[derive(Deserialize)]
struct Input {
    questions: serde_json::Value,
    answers: serde_json::Value,
}

#[derive(Serialize)]
struct Solution<'a> {
    question_title: &'a str,
    question_url: &'a str,
    #[serde(flatten)]
    answer: &'a Evidence,
    diagnostic_checks: Vec<DiagnosticCheck>,
}

#[derive(Serialize)]
pub(super) struct DiagnosticCheck {
    pub(super) command: String,
    pub(super) purpose: &'static str,
    requires_manual_review: bool,
}

#[derive(Serialize)]
struct CorroboratedCheck<'a> {
    command: &'a str,
    sources: [&'a str; 2],
}

fn cites_answer(text: &str, url: &str) -> bool {
    text.match_indices(url).any(|(start, _)| {
        text[start + url.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric())
    })
}

fn distinct_evidence(first: &Evidence, second: &Evidence) -> bool {
    first.question_id != second.question_id
        && first.author_id != second.author_id
        && !first
            .evidence
            .split_whitespace()
            .eq(second.evidence.split_whitespace())
        && !cites_answer(&first.evidence, &second.url)
        && !cites_answer(&second.evidence, &first.url)
}

fn corroborate<'a>(solutions: &'a [Solution<'_>]) -> Vec<CorroboratedCheck<'a>> {
    let mut by_command: BTreeMap<&str, Vec<&Evidence>> = BTreeMap::new();
    for solution in solutions {
        if solution.answer.question_id.is_none() || solution.answer.author_id.is_none() {
            continue;
        }
        for check in &solution.diagnostic_checks {
            by_command
                .entry(&check.command)
                .or_default()
                .push(solution.answer);
        }
    }
    by_command
        .into_iter()
        .filter_map(|(command, sources)| {
            sources.iter().enumerate().find_map(|(index, first)| {
                sources[index + 1..]
                    .iter()
                    .find(|second| distinct_evidence(first, second))
                    .map(|second| CorroboratedCheck {
                        command,
                        sources: [&first.url, &second.url],
                    })
            })
        })
        .collect()
}

pub(super) fn diagnostic_purpose(args: &[&str]) -> Option<&'static str> {
    let package_name = |name: &str| {
        !name.is_empty()
            && name.len() <= 255
            && name.as_bytes()[0].is_ascii_lowercase()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".+-".contains(&b))
    };
    match args {
        ["apt-cache", "policy"] => Some("Inspect configured APT sources and priorities."),
        ["apt-cache", "policy", name] if package_name(name) => {
            Some("Inspect the named APT package's installed version and candidate.")
        }
        ["df", "-h"] | ["df", "-h", "."] => Some("Inspect available space on the filesystem."),
        ["df", "-i"] | ["df", "-i", "."] => Some("Inspect available filesystem inodes."),
        ["uname", "-a"] => Some("Identify the running kernel and system architecture."),
        ["git", "rev-parse", "--show-toplevel"] => Some("Inspect the Git working tree root."),
        ["git", "branch", "-vv"] => Some("Inspect branches and upstream tracking."),
        ["git", "status", "--short"] => Some("Inspect uncommitted changes."),
        ["docker", "context", "show"] => Some("Inspect the active Docker context."),
        ["resolvectl", "status"] => Some("Inspect systemd-resolved DNS configuration."),
        ["lsblk", "-f"] => Some("Inspect block devices and filesystem metadata."),
        ["pwd"] => Some("Inspect the current working directory."),
        ["id"] => Some("Inspect the current user's identity and groups."),
        ["ls", "-ld", "."] => Some("Inspect permissions of the current directory."),
        ["findmnt", "-T", "."] => Some("Inspect the filesystem containing the current directory."),
        _ => None,
    }
}

pub(super) fn evidence_clauses(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|mut remaining| {
        std::iter::from_fn(move || {
            if remaining.is_empty() {
                return None;
            }
            // A dot preceded by whitespace can be a path operand. Keep
            // everything after that dot in the same command candidate.
            let next_sentence = remaining.match_indices(". ").find(|&(start, _)| {
                start > 0 && !remaining.as_bytes()[start - 1].is_ascii_whitespace()
            });
            let (clause, next) =
                next_sentence.map_or((remaining, ""), |(start, _)| remaining.split_at(start + 2));
            remaining = next;
            Some(clause.trim())
        })
    })
}

fn directive<'a>(clause: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes.iter().find_map(|prefix| {
        clause
            .get(..prefix.len())
            .filter(|head| head.eq_ignore_ascii_case(prefix))
            .map(|_| &clause[prefix.len()..])
    })
}

const CHECK_DIRECTIVES: &[&str] = &[
    "check ", "inspect ", "compare ", "verify ", "look at ", "review ",
];

pub(super) fn recommends_check(clause: &str, signals: &[&str]) -> bool {
    if clause.contains(['?', ';', '|', '&', '>', '<', '$', '\\']) {
        return false;
    }
    directive(clause, CHECK_DIRECTIVES).is_some_and(|rest| {
        let rest = rest.to_lowercase();
        ![" not ", " before running ", " output from "]
            .iter()
            .any(|qualifier| rest.contains(qualifier))
            && signals
                .iter()
                .any(|signal| super::research_assessment::contains_phrase(&rest, signal))
    })
}

fn documented_command(clause: &str) -> &str {
    // Only complete allowlisted commands survive extraction. Prose can
    // introduce a command, but shell chaining and substitutions cannot.
    let Some(rest) = directive(
        clause,
        &["run ", "use ", "try ", "check with ", "verify with "],
    ) else {
        return clause
            .strip_prefix('`')
            .and_then(|text| text.strip_suffix('`'))
            .unwrap_or(clause);
    };
    if rest.contains(['?', ';', '|', '&', '>', '<', '$', '\\']) {
        return "";
    }
    let suffixes = [" to ", " in ", " from ", " before "];
    if let Some((command, suffix)) = rest.strip_prefix('`').and_then(|text| text.split_once('`')) {
        if matches!(suffix, "" | ".") || suffixes.iter().any(|prefix| suffix.starts_with(prefix)) {
            return command;
        }
        return "";
    }
    let end = suffixes.iter().filter_map(|marker| rest.find(marker)).min();
    let command = end.map_or(rest, |end| &rest[..end]);
    command
        .strip_suffix('.')
        .filter(|_| !command.ends_with(" ."))
        .unwrap_or(command)
}

pub(super) fn extract_checks(text: &str) -> Vec<DiagnosticCheck> {
    let mut checks = Vec::new();
    let mut seen = BTreeSet::new();
    for clause in evidence_clauses(text) {
        let clause = clause.strip_prefix("$ ").unwrap_or(clause);
        let args: Vec<_> = documented_command(clause)
            .split_ascii_whitespace()
            .collect();
        if let Some(purpose) = diagnostic_purpose(&args) {
            let command = args.join(" ");
            if seen.insert(command.clone()) {
                checks.push(DiagnosticCheck {
                    command,
                    purpose,
                    requires_manual_review: true,
                });
                if checks.len() == 4 {
                    break;
                }
            }
        }
    }
    checks
}

#[derive(Serialize)]
struct Discovery<'a> {
    network_used: bool,
    confirmed_cause: bool,
    abstained: bool,
    followup_allowed: bool,
    backoff_seconds: Option<u64>,
    question_ids: Vec<u64>,
    solutions: &'a [Solution<'a>],
    corroborated_checks: Vec<CorroboratedCheck<'a>>,
}

pub fn discover(provider: Provider, query: &str, bytes: &[u8]) -> Result<String, String> {
    if matches!(provider, Provider::Github) {
        return Err("Solution discovery requires a Stack Exchange provider".into());
    }
    if bytes.len() > MAX_INPUT {
        return Err("Solution input exceeds 2 MiB".into());
    }
    if query.trim().is_empty() || query.len() > 512 || query.chars().any(char::is_control) {
        return Err("Invalid solution query".into());
    }
    let input: Input =
        serde_json::from_slice(bytes).map_err(|_| "Invalid solution input schema".to_string())?;
    let qbytes = serde_json::to_vec(&input.questions).map_err(|e| e.to_string())?;
    let abytes = serde_json::to_vec(&input.answers).map_err(|e| e.to_string())?;
    let questions = normalize_with_limit(provider, &qbytes, Some(query), MAX_QUESTIONS)?;
    let mut answers = normalize_with_limit(provider, &abytes, None, MAX_ANSWERS)?;
    let mut seen = BTreeSet::new();
    let mut question_ids = Vec::new();
    let mut linked = Vec::new();
    for question in &questions.results {
        let Some(id) = question.question_id.filter(|id| *id > 0) else {
            continue;
        };
        if question.source_type != "question" || !seen.insert(id) {
            continue;
        }
        question_ids.push(id);
        for answer in &mut answers.results {
            if answer.source_type == "answer" && answer.question_id == Some(id) {
                answer.is_accepted = Some(
                    question.accepted_answer_id.is_some()
                        && question.accepted_answer_id == answer.answer_id,
                );
            }
        }
        let candidates = answers.results.iter().filter(|answer| {
            answer.source_type == "answer"
                && answer.question_id == Some(id)
                && answer.answer_id.is_some_and(|id| id > 0)
                && !answer.evidence.trim().is_empty()
        });
        let accepted = candidates
            .clone()
            .find(|answer| answer.is_accepted == Some(true));
        let alternative = candidates
            .filter(|answer| answer.is_accepted != Some(true))
            .max_by_key(|answer| {
                (
                    answer.score.unwrap_or(i64::MIN),
                    std::cmp::Reverse(answer.answer_id),
                )
            });
        // Store indexes by ID rather than references while normalizing subsequent questions.
        for answer in accepted.into_iter().chain(alternative) {
            linked.push((id, answer.answer_id));
        }
    }
    let mut solutions = Vec::new();
    for (id, answer_id) in linked {
        if let (Some(question), Some(answer)) = (
            questions
                .results
                .iter()
                .find(|q| q.question_id == Some(id) && q.source_type == "question"),
            answers.results.iter().find(|a| {
                a.question_id == Some(id) && a.answer_id == answer_id && a.source_type == "answer"
            }),
        ) {
            solutions.push(Solution {
                question_title: &question.title,
                question_url: &question.url,
                answer,
                diagnostic_checks: extract_checks(&answer.evidence),
            });
        }
    }
    let backoff_seconds = questions.backoff_seconds.max(answers.backoff_seconds);
    let followup_allowed = !question_ids.is_empty()
        && backoff_seconds.unwrap_or(0) == 0
        && questions.quota_remaining != Some(0)
        && answers.quota_remaining != Some(0);
    serde_json::to_string(&Discovery {
        network_used: false,
        confirmed_cause: false,
        abstained: solutions.is_empty(),
        followup_allowed,
        backoff_seconds,
        question_ids,
        solutions: &solutions,
        corroborated_checks: corroborate(&solutions),
    })
    .map_err(|e| e.to_string())
}
