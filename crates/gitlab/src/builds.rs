use crate::{CiStatus, Job};

pub struct Builds<'a> {
    pub status: &'static str,
    pub matched: Vec<&'a Job>,
    pub missing: Vec<&'a String>,
}

pub fn assess<'a>(jobs: &'a [Job], names: &'a [String]) -> Builds<'a> {
    if names.is_empty() {
        return Builds { status: "unknown", matched: jobs.iter().collect(), missing: Vec::new() };
    }
    let mut matched = Vec::new();
    let mut missing = Vec::new();
    for name in names {
        let mut found = jobs.iter().filter(|j| j.name == *name);
        match (found.next(), found.next()) {
            (Some(job), None) => matched.push(job),
            _ => missing.push(name),
        }
    }
    let status = if matched.iter().any(|j| j.status == CiStatus::Failed) {
        "failed"
    } else if !missing.is_empty() {
        "unknown"
    } else if matched.iter().all(|j| j.status == CiStatus::Success) {
        "success"
    } else if matched.iter().any(|j| j.status.is_active()) {
        "in_progress"
    } else {
        "incomplete"
    };
    Builds { status, matched, missing }
}
