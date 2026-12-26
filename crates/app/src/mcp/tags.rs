use super::{api_error, Instance};
use gitlab::GitLabError;
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    pub instance: String,
    pub project_id: u64,
    pub tag: String,
    pub branch: Option<String>,
    pub sha: Option<String>,
    #[serde(default)]
    pub message: String,
}

#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Request {
    pub instance: String,
    pub(super) project_id: u64,
    project: String,
    action: Action,
    pub(super) tag: String,
    branch: Option<String>,
    pub(super) sha: String,
    message: String,
}

#[derive(Serialize, Deserialize, PartialEq)]
enum Action { CreateTag }

fn full_sha(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_ref(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.ends_with('.') && name != "@"
        && !name.contains("..") && !name.contains("@{")
        && !name.contains([' ', '~', '^', ':', '?', '*', '[', '\\'])
        && !name.chars().any(char::is_control)
        && name.split('/').all(|s| !s.is_empty() && !s.starts_with('.') && !s.ends_with(".lock"))
}

impl Create {
    pub(super) async fn resolve(self, instance: &Instance) -> Result<Request, String> {
        if !valid_ref(&self.tag) || full_sha(&self.tag) { return Err("Invalid Git tag name".into()); }
        let id = self.project_id;
        let client = &instance.client;
        let sha = match (&self.branch, self.sha) {
            (Some(branch), None) if valid_ref(branch) => {
                let (name, sha) = client.branch_head(id, branch).await.map_err(api_error)?;
                if name != *branch || !full_sha(&sha) { return Err("Unexpected GitLab branch or SHA".into()); }
                sha
            }
            (None, Some(sha)) if full_sha(&sha) => {
                let commit = client.commit_sha(id, &sha).await.map_err(api_error)?;
                if !commit.eq_ignore_ascii_case(&sha) { return Err("Unexpected GitLab commit".into()); }
                commit
            }
            _ => return Err("Provide exactly one branch or full commit SHA".into()),
        };
        let project = client.get_project(id).await.map_err(api_error)?;
        if project.id != id { return Err("Unexpected GitLab project".into()); }
        match client.tag_sha(id, &self.tag).await {
            Err(GitLabError::Status { status: Some(404), .. }) => {}
            Err(e) => return Err(api_error(e)),
            Ok(_) => return Err("Tag already exists. Existing tags cannot be replaced.".into()),
        }
        Ok(Request {
            instance:self.instance, project_id:id, project:project.path_with_namespace.unwrap_or(project.name),
            action:Action::CreateTag, tag:self.tag, branch:self.branch, sha, message:self.message,
        })
    }
}

impl Request {
    pub(super) fn review(&self) {
        println!("Create tag {:?} in {:?} (#{})", self.tag, self.project, self.project_id);
        if let Some(branch) = &self.branch { println!("Branch: {branch:?}"); }
        println!("Commit: {}", self.sha);
        if self.message.is_empty() {
            println!("Lightweight tag");
        } else {
            println!("Annotated tag message:");
            for line in self.message.split('\n') { println!("  | {line:?}"); }
        }
        println!("Creating a tag can trigger a pipeline or deployment.");
    }

    pub(super) async fn verify(&self, instance: &Instance) -> Result<(), String> {
        instance.authorize(self.project_id).await?;
        let source = Create {
            instance:self.instance.clone(), project_id:self.project_id, tag:self.tag.clone(),
            branch:self.branch.clone(), sha:self.branch.is_none().then(|| self.sha.clone()),
            message:self.message.clone(),
        };
        if source.resolve(instance).await? != *self {
            return Err("Project or branch SHA changed. Request a new approval.".into());
        }
        Ok(())
    }

    pub(super) async fn execute(&self, instance: &Instance) -> anyhow::Result<serde_json::Value> {
        let client = &instance.client;
        let tag = client.create_tag(self.project_id, &self.tag, &self.sha, &self.message).await
            .map_err(|e| anyhow::anyhow!("{}. Check GitLab before retrying.", api_error(e)))?;
        anyhow::ensure!(tag.name == self.tag, "Unexpected tag in response. Check GitLab.");
        let sha = client.tag_sha(self.project_id, &self.tag).await
            .map_err(|_| anyhow::anyhow!("GitLab accepted the tag but verification failed. Check GitLab."))?;
        anyhow::ensure!(sha == self.sha, "Unexpected tag commit. Check GitLab.");
        Ok(serde_json::json!({"tag":self.tag,"sha":sha}))
    }
}
