use gitlab::{CiStatus, Job, Pipeline};
use rmcp::model::CallToolResult;
use serde_json::{json, Value};

use super::{api_error, Instance, Release, Reply};

fn summary(job: &Job) -> Value {
    json!({"id":job.id,"name":job.name,"status":job.status,"stage":job.stage})
}

fn builds(jobs: &[Job], names: &[String]) -> Value {
    if names.is_empty() {
        return json!({"status":"unknown","candidates":jobs.iter().map(summary).collect::<Vec<_>>()});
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
    json!({"status":status,"jobs":matched.into_iter().map(summary).collect::<Vec<_>>(),
           "missing_or_ambiguous":missing})
}

impl Instance {
    pub(super) async fn run_at(
        &self, project: u64, name: &str, sha: &str, tag: bool,
    ) -> Result<(Option<Pipeline>, Vec<Job>), String> {
        let run = self.client.pipeline_at_sha(project, name, sha, tag).await.map_err(api_error)?;
        let jobs = match &run {
            Some(p) => self.client.get_pipeline_jobs(project, p.id).await.map_err(api_error)?,
            None => Vec::new(),
        };
        Ok((run, jobs))
    }

    pub(super) async fn release_status(&self, p: Release) -> Reply {
        if matches!(p.tag.as_str(), "" | "." | "..") {
            return Err("Invalid tag".into());
        }
        let id = p.project_id;
        let sha = self.client.tag_sha(id, &p.tag).await.map_err(api_error)?;
        if sha.is_empty() {
            return Err("Tag has no commit SHA".into());
        }
        let branch = match p.build_branch {
            Some(name) if name.trim().is_empty() => return Err("Empty build_branch".into()),
            Some(name) => Some(name),
            None => self.client.get_project(id).await.map_err(api_error)?.default_branch,
        };
        let ((tag_pipeline, jobs), (build_pipeline, build_jobs)) = tokio::try_join!(
            self.run_at(id, &p.tag, &sha, true),
            async {
                match &branch {
                    Some(name) => self.run_at(id, name, &sha, false).await,
                    None => Ok((None, Vec::new())),
                }
            }
        )?;
        let rule = self.config.releases.iter().find(|r| r.project_id == id);
        let names = rule.map_or(&[][..], |r| r.build_jobs.as_slice());
        let manual: Vec<_> = jobs.iter().filter(|j| j.status == CiStatus::Manual).map(summary).collect();
        let mut deployment = None;
        let mut deployment_error = None;
        let deploy = if let Some(name) = rule.and_then(|r| r.deploy_job.as_deref()) {
            let mut found = jobs.iter().filter(|j| j.name == name);
            if let (Some(job), None) = (found.next(), found.next()) {
                if let Some(env) = rule.and_then(|r| r.environment.as_deref()) {
                    match self.client.matching_deployment(id, env, &sha, job.id).await {
                        Ok(row) => deployment = row,
                        Err(err) => deployment_error = Some(api_error(err)),
                    }
                }
                summary(job)
            } else {
                json!({"status":"unknown","name":name,"reason":"missing or ambiguous job"})
            }
        } else {
            json!({"status":"unknown","candidates":jobs.iter().map(summary).collect::<Vec<_>>()})
        };
        Ok(CallToolResult::structured(json!({
            "project_id":id, "tag":p.tag, "sha":sha, "tag_pipeline":tag_pipeline,
            "build_branch":branch, "build_pipeline":build_pipeline, "build":builds(&build_jobs, names),
            "manual_jobs":manual, "deploy":deploy, "deployment":deployment,
            "deployment_error":deployment_error
        })))
    }
}
