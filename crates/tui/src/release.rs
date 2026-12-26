use config::ReleaseRule;
use gitlab::{builds, CiStatus, GitLabClient, Pipeline};
use tokio::sync::mpsc::Sender;

use crate::actions::Action;
use crate::refresh::describe_gitlab_error;
use crate::state::{AppState, Focus, Overlay};
use crate::AppEvent;

#[derive(Debug, Default)]
pub(crate) struct State {
    pub rules: Vec<ReleaseRule>,
    pub build: Option<Build>,
    pub review: Option<Review>,
    pub scroll: u16,
    generation: u64,
}

#[derive(Debug)]
pub(crate) struct Build {
    key: (u64, u64, String),
    generation: u64,
    pub result: Report,
}

#[derive(Debug)]
pub(crate) struct Report {
    pub status: &'static str,
    pub details: Vec<String>,
}

#[derive(Debug)]
pub(crate) enum Update {
    Build(usize, u64, Report),
    Head(usize, u64, Result<String, String>),
}

impl State {
    fn rule(&self, id: u64) -> Option<&ReleaseRule> {
        self.rules.iter().find(|r| r.project_id == id)
    }

    pub fn apply(&mut self, update: Update, instance: usize) {
        match update {
            Update::Build(i, g, report) if i == instance => {
                if let Some(b) = self.build.as_mut().filter(|b| b.generation == g) {
                    b.result = report;
                }
            }
            Update::Head(i, g, result) if i == instance => {
                if let Some(r) = self.review.as_mut().filter(|r| r.generation == g) {
                    match result {
                        Ok(sha) => r.sha = Some(sha),
                        Err(error) => r.blocked = Some(error),
                    }
                }
            }
            _ => {}
        }
    }

    pub fn scroll(&mut self, down: bool) {
        self.scroll = if down { self.scroll.saturating_add(1) } else { self.scroll.saturating_sub(1) };
    }
}

fn number(p: &Pipeline) -> String {
    p.iid.map_or_else(|| format!("ID {}", p.id), |iid| format!("#{iid}"))
}

async fn inspect(client: &GitLabClient, id: u64, sha: &str, names: &[String]) -> gitlab::Result<Report> {
    let Some(branch) = client.get_project(id).await?.default_branch else {
        return Ok(Report { status: "No default branch", details: vec![] });
    };
    let mut details = vec![format!("Branch  {branch}"), format!("SHA     {sha}")];
    let Some(run) = client.pipeline_at_sha(id, &branch, sha, false).await? else {
        return Ok(Report { status: "No pipeline for SHA", details });
    };
    details.push(format!("Pipeline {} · {}", number(&run), run.status));
    let jobs = client.get_pipeline_jobs(id, run.id).await?;
    let result = builds::assess(&jobs, names);
    if names.is_empty() { details.push("Candidates · no build rules".into()); }
    details.extend(result.matched.iter().map(|j| format!("{}  {}", j.status, j.name)));
    details.extend(result.missing.iter().map(|name| format!("Missing or ambiguous  {name}")));
    let status = match result.status {
        "unknown" => "Не определён",
        "in_progress" => "In progress",
        other => other,
    };
    Ok(Report { status, details })
}

impl AppState {
    pub(crate) fn manual_label(&self, id: u64) -> Option<&'static str> {
        let deploy = self.release.rule(id).and_then(|r| r.deploy_job.as_deref());
        let mut manual = self.active_jobs().iter().filter(|j| j.status == CiStatus::Manual);
        if let Some(name) = deploy {
            if manual.clone().any(|j| j.name == name) { return Some("Ожидает запуска"); }
        }
        manual.next().map(|_| "Есть ручные задания")
    }

    fn tag_key(&self) -> Option<(u64, u64, String)> {
        let p = self.active_pipeline()?;
        (p.tag == Some(true)).then_some((self.active_pipeline_project_id()?, p.id, p.sha.clone()?))
    }

    pub(crate) fn sync_release(&mut self, tx: &Sender<AppEvent>, instance: usize, client: &GitLabClient) {
        let key = self.tag_key();
        if self.release.build.as_ref().map(|b| &b.key) != key.as_ref() {
            self.release.build = key.map(|key| {
                self.release.generation += 1;
                let generation = self.release.generation;
                let (id, _, sha) = key.clone();
                let names = self.release.rule(id).map(|r| r.build_jobs.clone()).unwrap_or_default();
                let (client, tx) = (client.clone(), tx.clone());
                tokio::spawn(async move {
                    let report = inspect(&client, id, &sha, &names).await.unwrap_or_else(|e| Report {
                        status: "Lookup failed", details: vec![describe_gitlab_error(&e)],
                    });
                    let _ = tx.send(AppEvent::Release(Update::Build(instance, generation, report))).await;
                });
                Build { key, generation, result: Report { status: "Loading", details: vec![] } }
            });
        }
        let Overlay::Confirm(action) = &self.overlay else {
            self.release.review = None;
            return;
        };
        // Freeze what the user sees, even when background refresh changes the selection.
        if self.release.review.is_some() || action.is_mr_action() { return; }
        self.release.scroll = 0;
        self.release.generation += 1;
        let mut review = Review::capture(self, action);
        if client.is_demo() && review.sha.is_none() { review.sha = Some("Demo".into()); }
        if matches!(action, Action::RunPipeline { .. }) && !review.tag && !client.is_demo() {
            let (client, tx) = (client.clone(), tx.clone());
            let (id, name, generation) = (action.project_id(), review.reference.clone(), review.generation);
            tokio::spawn(async move {
                let head = branch(&client, id, &name).await;
                let _ = tx.send(AppEvent::Release(Update::Head(instance, generation, head))).await;
            });
        }
        self.release.review = Some(review);
    }
}

#[derive(Debug)]
pub(crate) struct Review {
    generation: u64,
    pub project: String,
    pub environment: Option<String>,
    pub reference: String,
    pub tag: bool,
    pub sha: Option<String>,
    pub number: String,
    pub warning: Option<String>,
    pub blocked: Option<String>,
    pipeline: Option<u64>,
    status: Option<CiStatus>,
    check_builds: Option<Vec<String>>,
}

impl Review {
    fn capture(state: &AppState, action: &Action) -> Self {
        let id = action.project_id();
        let item = state.items.iter().find(|s| s.configured.id == id);
        let project = item.and_then(|s| s.project.as_ref()?.path_with_namespace.clone())
            .or_else(|| item.map(|s| s.configured.name.clone()))
            .or_else(|| Some(state.chains.get(&state.selected_project_id?)?.get(state.chain_position()?)?.project.clone()))
            .unwrap_or_else(|| "Unknown".into());
        let job = match action {
            Action::PlayJob { .. } | Action::RetryJob { .. } => state.selected_job_item(),
            _ => None,
        };
        let run = if state.focus == Focus::Detail || job.is_some() {
            state.active_pipeline()
        } else {
            item.and_then(|s| s.pipeline.as_ref())
        };
        let new = matches!(action, Action::RunPipeline { .. });
        let reference = match action {
            Action::RunPipeline { ref_, .. } => ref_.clone(),
            _ => run.and_then(|p| p.ref_.clone()).unwrap_or_default(),
        };
        let tag = run.is_some_and(|p| p.tag == Some(true) && p.ref_.as_ref() == Some(&reference));
        let rule = state.release.rule(id);
        let deploy = rule.and_then(|r| r.deploy_job.as_deref());
        let target = job.is_some_and(|j| Some(j.name.as_str()) == deploy);
        let blocked = state.viewed_pipeline_for_selected()
            .filter(|v| tag && Some(v.pipeline.id) == run.map(|p| p.id))
            .and_then(|v| v.error.clone());
        let mut warning = None;
        let mut check_builds = None;
        if tag && job.is_some() {
            if deploy.is_none() {
                warning = Some("No deploy rule for this tag".into());
            } else if target {
                match &state.release.build {
                    Some(b) if b.result.status == "success" => check_builds = rule.map(|r| r.build_jobs.clone()),
                    Some(b) => warning = Some(format!("Builds · {}", b.result.status)),
                    None => warning = Some("Builds unavailable".into()),
                }
            }
        }
        Self {
            generation: state.release.generation, project: format!("{project} (ID {id})"),
            environment: rule.filter(|_| target).and_then(|r| r.environment.clone()),
            reference, tag, warning, check_builds, blocked,
            sha: if new && !tag { None } else { run.and_then(|p| p.sha.clone()) },
            number: if new { "Not assigned".into() } else { run.map_or_else(|| "Unknown".into(), number) },
            pipeline: run.map(|p| p.id),
            status: job.map(|j| j.status.clone()).or_else(|| run.map(|p| p.status.clone())),
        }
    }

    pub fn accepts(&self, explicit: bool) -> bool {
        self.blocked.is_none() && self.sha.is_some() && (explicit || self.warning.is_none())
    }

    async fn verify(&self, client: &GitLabClient, action: &Action) -> Result<(), String> {
        let id = action.project_id();
        let sha = self.sha.as_deref().filter(|s| !s.is_empty()).ok_or("Unknown SHA")?;
        let name = &self.reference;
        let changed = if self.tag { "Target changed. Reopen tag (T)" } else { "Target changed. Refresh (r)" };
        if let Some(names) = &self.check_builds {
            if inspect(client, id, sha, names).await.map_err(api)?.status != "success" {
                return Err("Builds changed. Refresh (r) and review again".into());
            }
        }
        if self.tag {
            let latest = client.get_tag_pipeline(id, name).await.map_err(|_| "Cannot verify tag. Reopen tag (T)")?;
            if !latest.is_some_and(|p| Some(p.id) == self.pipeline && p.sha.as_deref() == Some(sha)) {
                return Err("Tag or pipeline changed. Reopen tag (T)".into());
            }
        }
        if let Action::RunPipeline { ref_, .. } = action {
            if name != ref_ || (!self.tag && branch(client, id, name).await? != sha) {
                return Err(changed.into());
            }
            return Ok(());
        }
        let pid = self.pipeline.ok_or("Unknown pipeline")?;
        let p = client.get_pipeline(id, pid).await.map_err(api)?;
        if p.id != pid || p.ref_.as_ref() != Some(name) || p.sha.as_deref() != Some(sha)
            || p.tag.is_some_and(|tag| tag != self.tag)
        {
            return Err(if p.tag == Some(true) { "Target changed. Reopen tag (T)" } else { changed }.into());
        }
        match action {
            Action::PlayJob { job_id, job_name, .. } | Action::RetryJob { job_id, job_name, .. } => {
                let jobs = client.get_pipeline_jobs(id, pid).await.map_err(api)?;
                if !jobs.iter().any(|j| j.id == *job_id && j.name == *job_name && Some(&j.status) == self.status.as_ref()) {
                    return Err(if self.tag { "Job changed. Reopen tag (T)" } else { "Job changed. Refresh (r)" }.into());
                }
            }
            _ if pid != action.item_id() || Some(&p.status) != self.status.as_ref() => return Err(changed.into()),
            _ => {}
        }
        Ok(())
    }
}

fn api(e: gitlab::GitLabError) -> String { describe_gitlab_error(&e) }

async fn branch(client: &GitLabClient, id: u64, name: &str) -> Result<String, String> {
    let (reference, sha) = client.branch_head(id, name).await.map_err(api)?;
    if reference != name || sha.is_empty() { return Err("Unknown branch head".into()); }
    Ok(sha)
}

pub(crate) async fn verify(client: &GitLabClient, action: &Action, review: Option<Review>) -> Result<(), String> {
    if action.is_mr_action() { return Ok(()); }
    review.ok_or("Missing confirmation")?.verify(client, action).await
}
