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
struct Target {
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
        let pending = self.pending.as_ref().ok_or("Writes disabled")?;
        let instance = self.instance(url).await?;
        let target = instance.target(project, pipeline, iid, action).await?;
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

pub(crate) async fn approve(id: &str) -> anyhow::Result<()> {
    ensure!(io::stdin().is_terminal() && io::stdout().is_terminal(), "Approval requires a terminal");
    ensure!(id.len() == 20 && id.bytes().all(|b| b.is_ascii_alphanumeric()), "Invalid approval ID");
    let path = config::config_dir()?.join(format!("approval-{id}"));
    let file = std::fs::File::open(&path).context("Unknown or already consumed approval")?;
    let created = file.metadata()?.modified()?;
    let target: Target = serde_json::from_reader(file)?;
    ensure!(created.elapsed()? < TTL, "Approval expired");
    let config = config::load_config_from_path(&config::config_path()?)?;
    let item = config.instances.iter().find(|i| i.url == target.instance)
        .context("Instance no longer configured")?;
    let instance = Instance::connect(&config, item, false)?.context("No GitLab token")?;
    println!("Review GitLab action (may deploy to production)");
    println!("Instance  {:?}", target.instance);
    println!("Project   {:?} (#{}), pipeline #{}", target.project, target.project_id, target.pipeline_id);
    println!("Ref       {:?} at {:?}", target.git_ref, target.sha);
    match target.action {
        Action::PlayJob(job) => println!("Play job  #{job} {:?}", target.job_name.as_deref().unwrap_or("")),
        Action::RetryJob(job) => println!("Retry job #{job} {:?}", target.job_name.as_deref().unwrap_or("")),
        Action::RetryPipeline => println!("Retry failed or canceled jobs in this pipeline"),
    }
    println!("Status    {:?}", target.status);
    print!("Type yes to execute once > ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    // Unlink before the POST so two terminals cannot execute the same request.
    std::fs::remove_file(path).context("Approval expired or already consumed")?;
    ensure!(answer.trim() == "yes", "Action declined");
    let project = target.project_id;
    let current = instance.target(project, Some(target.pipeline_id), None, target.action).await.map_err(|e| anyhow!(e))?;
    ensure!(current == target, "Target changed, request a new approval");
    ensure!(created.elapsed()? < TTL, "Approval expired");
    let client = &instance.client;
    let result = match target.action {
        Action::PlayJob(id) => client.play_job(project, id).await.map(|job| job.id),
        Action::RetryJob(id) => client.retry_job(project, id).await.map(|job| job.id),
        Action::RetryPipeline => client.retry_pipeline(project, target.pipeline_id).await.map(|p| p.id),
    };
    let id = result.map_err(|e| anyhow!("{}. Verify GitLab before retrying", api_error(e)))?;
    println!("GitLab accepted the action (ID {id})");
    Ok(())
}
