use std::io::{self, IsTerminal, Write};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, ensure, Context};
use gitlab::CiStatus;
use rmcp::model::CallToolResult;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tempfile::TempPath;

use super::{api_error, Instance, Reply, Server};

const TTL: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(super) struct Pending(Mutex<Vec<(SystemTime, TempPath)>>);

#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq)]
pub(super) enum Action {
    PlayJob(u64),
    RetryJob(u64),
    RetryPipeline,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Target {
    instance: String,
    project_id: u64,
    project: String,
    pipeline_id: u64,
    git_ref: String,
    sha: String,
    action: Action,
    job_name: Option<String>,
    status: CiStatus,
}

impl Instance {
    async fn target(
        &self, project_id: u64, id: Option<u64>, iid: Option<u64>, action: Action,
    ) -> Result<Target, String> {
        self.authorize(project_id).await?;
        let pipeline_id = self.resolve(project_id, id, iid).await?;
        let project = self.client.get_project(project_id).await.map_err(api_error)?;
        let pipeline = self.client.get_pipeline(project_id, pipeline_id).await.map_err(api_error)?;
        if project.id != project_id || pipeline.id != pipeline_id {
            return Err("Unexpected GitLab target".into());
        }
        let (job_name, status) = match action {
            Action::RetryPipeline => (None, pipeline.status),
            Action::PlayJob(id) | Action::RetryJob(id) => {
                let jobs = self.client.get_pipeline_jobs(project_id, pipeline_id).await.map_err(api_error)?;
                let job = jobs.into_iter().find(|job| job.id == id)
                    .ok_or("Job not found in pipeline")?;
                (Some(job.name), job.status)
            }
        };
        let allowed = match action {
            Action::PlayJob(_) => status == CiStatus::Manual,
            Action::RetryJob(_) | Action::RetryPipeline => status.is_retryable(),
        };
        if !allowed {
            return Err("Action unavailable for current status".into());
        }
        Ok(Target {
            instance: self.config.url.clone(), project_id,
            project: project.path_with_namespace.unwrap_or(project.name),
            pipeline_id, action, job_name, status,
            git_ref: pipeline.ref_.filter(|r| !r.is_empty()).ok_or("Missing ref")?,
            sha: pipeline.sha.filter(|s| !s.is_empty()).ok_or("Missing commit SHA")?,
        })
    }
}

impl Server {
    pub(super) async fn request(&self, url: &str, project: u64, pipeline: Option<u64>, iid: Option<u64>, action: Action) -> Reply {
        let instance = self.instance(url).await?;
        let target = instance.target(project, pipeline, iid, action).await?;
        self.submit(instance, Approval::Pipeline(target)).await
    }

    fn prepare(&self, target: impl Serialize) -> Reply {
        let pending = self.pending.as_ref().ok_or("Writes disabled")?;
        let mut files = pending.0.lock().map_err(|_| "Approval unavailable")?;
        files.retain(|(time, path)| time.elapsed().is_ok_and(|age| age < TTL) && path.exists());
        if files.len() >= 32 {
            return Err("Too many pending approvals".into());
        }
        let dir = config::config_dir().map_err(|_| "Missing config directory")?;
        let mut file = tempfile::Builder::new().prefix("approval-").rand_bytes(20)
            .tempfile_in(dir).map_err(|_| "Cannot create approval")?;
        serde_json::to_writer(&mut file, &target).map_err(|_| "Cannot save approval")?;
        let id = file.path().file_name().and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("approval-")).ok_or("Invalid approval ID")?.to_owned();
        let exe = std::env::current_exe().map_err(|_| "Cannot locate Invocra executable")?;
        let exe = exe.to_str().ok_or("Executable path is not UTF-8")?;
        #[cfg(not(windows))]
        let command = format!("'{}' approve {id}", exe.replace('\'', "'\\''"));
        #[cfg(windows)]
        let command = format!("& '{}' approve {id}", exe.replace('\'', "''"));
        files.push((SystemTime::now(), file.into_temp_path()));
        Ok(CallToolResult::structured(json!({
            "status":"pending_approval", "approval_id":id, "expires_in_seconds":TTL.as_secs(),
            "target":target, "human_command":command
        })))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Approval {
    Pipeline(Target),
    Issue(super::issues::Request),
    Tag(super::tags::Request),
}

fn review_pipeline(target: &Target) {
    println!("Project   {:?} (#{}), pipeline #{}", target.project, target.project_id, target.pipeline_id);
    println!("Ref       {:?} at {:?}", target.git_ref, target.sha);
    match target.action {
        Action::PlayJob(job) => println!("Play job  #{job} {:?}", target.job_name.as_deref().unwrap_or("")),
        Action::RetryJob(job) => println!("Retry job #{job} {:?}", target.job_name.as_deref().unwrap_or("")),
        Action::RetryPipeline => println!("Retry failed or canceled jobs in this pipeline"),
    }
    println!("Status    {:?}", target.status);
}

pub(crate) async fn approve(id: &str) -> anyhow::Result<()> {
    ensure!(io::stdin().is_terminal() && io::stdout().is_terminal(), "Approval requires a terminal");
    ensure!(id.len() == 20 && id.bytes().all(|b| b.is_ascii_alphanumeric()), "Invalid approval ID");
    let path = config::config_dir()?.join(format!("approval-{id}"));
    let file = std::fs::File::open(&path).context("Unknown or already consumed approval")?;
    let created = file.metadata()?.modified()?;
    let request: Approval = serde_json::from_reader(file)?;
    ensure!(created.elapsed()? < TTL, "Approval expired");
    let url = match &request {
        Approval::Pipeline(t) => &t.instance,
        Approval::Issue(t) => &t.instance,
        Approval::Tag(t) => &t.instance,
    };
    let config = config::load_config_from_path(&config::config_path()?)?;
    let item = config.instances.iter().find(|i| i.url == *url)
        .context("Instance no longer configured")?;
    let instance = Instance::connect(&config, item, false)?.context("No GitLab token")?;
    println!("Review GitLab action on {url:?}");
    match &request {
        Approval::Pipeline(t) => {
            println!("This action may deploy to production");
            review_pipeline(t);
        }
        Approval::Issue(t) => t.review(),
        Approval::Tag(t) => t.review(),
    }
    print!("Type yes to execute once > ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    // Unlink before the POST so two terminals cannot execute the same request.
    std::fs::remove_file(path).context("Approval expired or already consumed")?;
    ensure!(answer.trim() == "yes", "Action declined");
    let result = request.execute(&instance, created).await?;
    match request {
        Approval::Pipeline(_) => println!("GitLab accepted the action (ID {})", result["id"]),
        Approval::Tag(t) => println!("Created tag {:?} at {}", t.tag, t.sha),
        Approval::Issue(_) if result.get("comment_id").is_some() =>
            println!("Added comment {} to issue #{}", result["comment_id"], result["issue_iid"]),
        Approval::Issue(_) => println!("Created issue #{} {}", result["issue_iid"], result["web_url"]),
    }
    Ok(())
}

impl Approval {
    fn policy(&self) -> (u64, &'static str, Option<&str>) {
        use super::issues::Change;
        match self {
            Self::Pipeline(t) => (t.project_id, match t.action {
                Action::PlayJob(_) => "play_job",
                Action::RetryJob(_) => "retry_job",
                Action::RetryPipeline => "retry_pipeline",
            }, t.job_name.as_deref()),
            Self::Issue(t) => (t.project_id, match t.action {
                Change::CreateIssue(_) => "create_issue",
                Change::AddIssueComment { .. } => "add_issue_comment",
            }, None),
            Self::Tag(t) => (t.project_id, "create_tag", Some(&t.tag)),
        }
    }

    async fn execute(&self, instance: &Instance, created: SystemTime) -> anyhow::Result<serde_json::Value> {
        let client = &instance.client;
        match self {
            Self::Tag(t) => t.verify(instance).await.map_err(|e| anyhow!(e))?,
            Self::Issue(t) => t.verify(instance).await.map_err(|e| anyhow!(e))?,
            Self::Pipeline(t) => {
                let current = instance.target(t.project_id, Some(t.pipeline_id), None, t.action)
                    .await.map_err(|e| anyhow!(e))?;
                ensure!(current == *t, "Target changed, request a new approval");
            }
        }
        ensure!(created.elapsed()? < TTL, "Approval expired");
        let result = match self {
            Self::Tag(t) => return t.execute(instance).await,
            Self::Issue(t) => t.execute(instance).await,
            Self::Pipeline(t) => match t.action {
                Action::PlayJob(id) => client.play_job(t.project_id, id).await.map(|job| job.id),
                Action::RetryJob(id) => client.retry_job(t.project_id, id).await.map(|job| job.id),
                Action::RetryPipeline => client.retry_pipeline(t.project_id, t.pipeline_id).await.map(|p| p.id),
            }.map(|id| json!({"id":id})),
        };
        result.map_err(|e| anyhow!("{}. Verify GitLab before retrying", api_error(e)))
    }
}

impl Server {
    pub(super) async fn submit(&self, instance: &Instance, request: Approval) -> Reply {
        if self.pending.is_none() { return Err("Writes disabled".into()); }
        let (project, action, name) = request.policy();
        let commands = matches!(&request, Approval::Issue(t) if t.quick_actions_warning);
        let allowed = instance.config.mcp.iter().any(|rule|
            rule.project_id == project && rule.allows(action, name));
        if !self.yolo && (commands || !allowed) {
            return self.prepare(request);
        }
        let created = SystemTime::now();
        let mode = if self.yolo { "yolo" } else { "project" };
        let mut record = json!({
            "unix_ms":created.duration_since(SystemTime::UNIX_EPOCH).map_err(|_| "Invalid clock")?.as_millis(),
            "instance":instance.config.url,"project_id":project,"action":action,"mode":mode,
        });
        match &request {
            Approval::Pipeline(t) => {
                record["pipeline_id"] = json!(t.pipeline_id);
                record["target"] = json!(t.action);
            }
            Approval::Tag(t) => record["sha"] = json!(t.sha),
            Approval::Issue(t) => if let super::issues::Change::AddIssueComment { iid, .. } = t.action {
                record["issue_iid"] = json!(iid);
            }
        }
        audit(&mut record, "started").map_err(|_| "Cannot log automatic action. No change sent.")?;
        let result = request.execute(instance, created).await;
        let status = if result.is_ok() { "executed" } else { "error" };
        let logged = audit(&mut record, status).is_ok();
        let result = result.map_err(|e| e.to_string())?;
        Ok(CallToolResult::structured(json!({
            "status":status,"mode":mode,"action":action,"project_id":project,
            "result":result,"audit_complete":logged
        })))
    }
}

fn audit(record: &mut serde_json::Value, status: &str) -> anyhow::Result<()> {
    let path = config::config_dir()?.join("mcp-actions.jsonl");
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    record["status"] = json!(status);
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    options.create(true).append(true).open(path)?.write_all(&line)?;
    Ok(())
}
