use super::{api_error, Instance};
use gitlab::issues::{quick_actions, Draft};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct List {
    pub instance: String,
    pub project_id: u64,
    pub search: Option<String>,
    pub limit: Option<u32>,
    pub page: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Get {
    pub instance: String,
    pub project_id: u64,
    pub issue_iid: u64,
    pub comments_page: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    pub instance: String,
    pub project_id: u64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub confidential: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Comment {
    pub instance: String,
    pub project_id: u64,
    pub issue_iid: u64,
    pub body: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Request {
    pub instance: String,
    pub project_id: u64,
    project: String,
    pub(super) action: Change,
    pub(super) quick_actions_warning: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub(super) enum Change {
    CreateIssue(Draft),
    AddIssueComment { id: u64, iid: u64, title: String, confidential: bool, body: String },
}

impl Instance {
    pub(super) async fn comment_target(&self, project: u64, iid: u64, body: String) -> Result<Change,String> {
        if iid == 0 || body.trim().is_empty() { return Err("Supply an issue number and comment".into()); }
        let issue = self.client.issue(project, iid).await.map_err(api_error)?;
        Ok(Change::AddIssueComment {
            id:issue.id, iid, title:issue.title, confidential:issue.confidential, body,
        })
    }

    pub(super) async fn issue_request(&self, project_id: u64, action: Change) -> Result<Request,String> {
        let project = self.client.get_project(project_id).await.map_err(api_error)?;
        if project.id != project_id { return Err("Unexpected project".into()); }
        let quick_actions_warning = match &action {
            Change::CreateIssue(d) => quick_actions(&d.description),
            Change::AddIssueComment { body, .. } => quick_actions(body),
        };
        Ok(Request { instance:self.config.url.clone(), project_id,
            project:project.path_with_namespace.unwrap_or(project.name), action, quick_actions_warning })
    }
}

fn review_text(text: &str) {
    for line in text.split('\n') {
        println!("  | {line:?}");
    }
}

impl Request {
    pub(super) fn review(&self) {
        println!("Project   {:?} (#{})", self.project, self.project_id);
        match &self.action {
            Change::CreateIssue(d) => {
                println!("Create issue {:?}\nConfidential: {}", d.title, d.confidential);
                for label in &d.labels { println!("Label: {:?} (#{})", label.name, label.id); }
                for user in &d.assignees {
                    println!("Assignee: {:?} {:?} (#{})", user.username, user.name, user.id);
                }
                println!("Description:");
                review_text(&d.description);
            }
            Change::AddIssueComment { iid, title, confidential, body, .. } => {
                println!("Comment on #{iid} {title:?}\nConfidential: {confidential}\nComment:");
                review_text(body);
            }
        }
        if self.quick_actions_warning {
            println!("WARNING: GitLab may execute slash commands in this text.");
        }
    }

    pub(super) async fn verify(&self, instance: &Instance) -> Result<(),String> {
        let project = self.project_id;
        instance.authorize(project).await?;
        let change = match &self.action {
            Change::CreateIssue(d) => {
                instance.client.verify_draft(project, d).await.map_err(api_error)?;
                Change::CreateIssue(d.clone())
            }
            Change::AddIssueComment { iid, body, .. } =>
                instance.comment_target(project, *iid, body.clone()).await?,
        };
        if instance.issue_request(project, change).await? != *self {
            return Err("Issue target changed. Request a new approval.".into());
        }
        Ok(())
    }

    pub(super) async fn execute(&self, instance: &Instance) -> gitlab::Result<serde_json::Value> {
        match &self.action {
            Change::CreateIssue(d) => {
                let issue = instance.client.create_issue(self.project_id, d).await?;
                Ok(serde_json::json!({"issue_iid":issue.iid,"web_url":issue.web_url}))
            }
            Change::AddIssueComment { iid, body, .. } => {
                let note = instance.client.comment(self.project_id, *iid, body).await?;
                Ok(serde_json::json!({"issue_iid":iid,"comment_id":note.id}))
            }
        }
    }
}
