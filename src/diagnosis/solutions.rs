//! Offline question/answer linkage; all evidence remains unverified.
use super::evidence::{normalize_with_limit, Evidence, MAX_RESPONSE};
use super::research::Provider;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
}

#[derive(Serialize)]
struct Discovery<'a> {
    network_used: bool,
    confirmed_cause: bool,
    abstained: bool,
    followup_allowed: bool,
    backoff_seconds: Option<u64>,
    question_ids: Vec<u64>,
    solutions: Vec<Solution<'a>>,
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
    let input: Input = serde_json::from_slice(bytes)
        .map_err(|_| "Invalid solution input schema".to_string())?;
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
        let accepted = candidates.clone().find(|answer| answer.is_accepted == Some(true));
        let alternative = candidates
            .filter(|answer| answer.is_accepted != Some(true))
            .max_by_key(|answer| (answer.score.unwrap_or(i64::MIN), std::cmp::Reverse(answer.answer_id)));
        // Store indexes by ID rather than references while normalizing subsequent questions.
        for answer in accepted.into_iter().chain(alternative) {
            linked.push((id, answer.answer_id));
        }
    }
    let mut solutions = Vec::new();
    for (id, answer_id) in linked {
        if let (Some(question), Some(answer)) = (
            questions.results.iter().find(|q| q.question_id == Some(id) && q.source_type == "question"),
            answers.results.iter().find(|a| a.question_id == Some(id) && a.answer_id == answer_id && a.source_type == "answer"),
        ) {
            solutions.push(Solution {
                question_title: &question.title,
                question_url: &question.url,
                answer,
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
        solutions,
    })
    .map_err(|e| e.to_string())
}
