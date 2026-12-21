use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IsTerminal, Write};

use anyhow::{anyhow, ensure, Context, Result};
use config::ReleaseRule;
use gitlab::{DeploymentMatch, Job};

use super::Instance;

fn prompt(label: &str) -> Result<String> {
    print!("{label} ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_owned())
}

fn choose(projects: &BTreeMap<u64, String>) -> Result<u64> {
    ensure!(!projects.is_empty(), "No configured projects");
    if projects.len() == 1 {
        return projects.keys().next().copied().context("No configured projects");
    }
    for (id, name) in projects {
        println!("  {id}  {name:?}");
    }
    let id = prompt("Project ID >")?.parse()?;
    ensure!(projects.contains_key(&id), "Project outside configured scope");
    Ok(id)
}

fn production(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric())
        .any(|part| matches!(part, "prod" | "production"))
}

fn is_build(job: &Job) -> bool {
    let name = job.name.to_ascii_lowercase();
    let stage = job.stage.as_deref().unwrap_or_default().to_ascii_lowercase();
    let build = stage.contains("build") || name.starts_with("build")
        || matches!(name.as_str(), "app_prod" | "web_prod");
    build && !name.contains("deploy") && !stage.contains("deploy")
}

#[derive(Default)]
struct Evidence {
    builds: Option<BTreeSet<String>>,
    deploys: BTreeMap<String, BTreeSet<String>>,
    runs: usize,
}

impl Evidence {
    fn observe(&mut self, sha: &str, jobs: &[Job], builds: &[Job], deployments: &[DeploymentMatch]) {
        self.runs += 1;
        if !builds.is_empty() {
            let names: BTreeSet<_> = builds.iter().filter(|j| is_build(j)).map(|j| j.name.clone()).collect();
            match &mut self.builds {
                None => self.builds = Some(names),
                Some(common) => common.retain(|name| names.contains(name)),
            }
        }
        for job in jobs {
            let envs: BTreeSet<_> = deployments.iter()
                .filter_map(|row| row.environment_for(job.id, sha)).map(str::to_owned).collect();
            if !envs.is_empty() || job.name.to_ascii_lowercase().starts_with("deploy")
                || job.stage.as_deref() == Some("deploy")
            {
                self.deploys.entry(job.name.clone()).or_default().extend(envs);
            }
        }
    }

    fn suggest(self, id: u64) -> Result<ReleaseRule> {
        ensure!(self.runs > 0, "No current tag pipelines found");
        let mut candidates = self.deploys;
        if candidates.keys().any(|name| production(name)) {
            candidates.retain(|name, _| production(name));
        }
        ensure!(candidates.len() <= 1, "Ambiguous deploy jobs {candidates:?}. No changes made");
        let (deploy_job, environment) = match candidates.pop_first() {
            Some((name, mut envs)) => {
                ensure!(envs.len() <= 1, "Ambiguous environments {envs:?}. No changes made");
                (Some(name), envs.pop_first())
            }
            None => (None, None),
        };
        let build_jobs: Vec<_> = self.builds.unwrap_or_default().into_iter().collect();
        ensure!(deploy_job.is_some() || !build_jobs.is_empty(), "No recognizable release jobs");
        Ok(ReleaseRule { project_id: id, build_jobs, deploy_job, environment })
    }
}

pub(crate) async fn detect(url: Option<String>, project_id: Option<u64>) -> Result<()> {
    let path = config::config_path()?;
    let original = std::fs::read_to_string(&path)?;
    let config = config::load_config_from_path(&path)?;
    let url = crate::pick_instance_url(&config, url)?;
    let item = config.instances.iter().find(|i| i.url == url).context("Unknown instance")?;
    let instance = Instance::connect(&config, item, false)?.context("No GitLab token")?;
    let id = match project_id {
        Some(id) => {
            instance.authorize(id).await.map_err(|e| anyhow!(e))?;
            id
        }
        None => choose(&instance.projects().await.map_err(|e| anyhow!(e))?)?,
    };
    let client = &instance.client;
    let project = client.get_project(id).await?;
    ensure!(project.id == id, "Unexpected project");
    let branch = project.default_branch.context("No default branch")?;
    println!("Project {:?} ({id}) on {url:?}, build branch {branch:?}", project.name);
    let deployments = client.recent_deployments(id).await.unwrap_or_else(|_| {
        eprintln!("Deployments unavailable. Environment detection skipped.");
        Vec::new()
    });
    let mut evidence = Evidence::default();
    let runs = client.recent_tag_runs(id).await?;
    let total = runs.len();
    for (index, run) in runs.into_iter().enumerate() {
        let number = run.iid.map_or_else(String::new, |iid| format!("  pipeline #{iid}"));
        let progress = format!("Analyzing release {}/{total}", index + 1);
        let (Some(tag), Some(sha)) = (run.ref_, run.sha) else {
            println!("{progress}{number}  skipped (missing tag or SHA)");
            continue;
        };
        println!("{progress}  {tag:?}{number}  {sha:?}");
        if matches!(tag.as_str(), "" | "." | "..") || sha.is_empty() || client.tag_sha(id, &tag).await? != sha {
            continue;
        }
        let jobs = client.get_pipeline_jobs(id, run.id).await?;
        let (_, builds) = instance.run_at(id, &branch, &sha, false).await.map_err(|e| anyhow!(e))?;
        evidence.observe(&sha, &jobs, &builds, &deployments);
    }
    let mut rule = evidence.suggest(id)?;
    if let Some(old) = item.releases.iter().find(|r| r.project_id == id) {
        if rule.build_jobs.is_empty() {
            rule.build_jobs.clone_from(&old.build_jobs);
        }
        if rule.deploy_job.is_none() {
            rule.deploy_job.clone_from(&old.deploy_job);
        }
        if old.deploy_job == rule.deploy_job && rule.environment.is_none() {
            rule.environment.clone_from(&old.environment);
        }
        println!("Existing rule\n{}", old.preview()?);
        if rule == *old {
            println!("Already configured.");
            return Ok(());
        }
    }
    println!("Proposed rule\n[[instance.release]]\n{}", rule.preview()?);
    if io::stdin().is_terminal() && io::stdout().is_terminal()
        && prompt("Type yes to save to projects.toml >")? == "yes"
    {
        rule.save(&path, &original, &url)?;
        println!("Saved to {}. Restart MCP to reload.", path.display());
    } else {
        println!("No changes made.");
    }
    Ok(())
}
