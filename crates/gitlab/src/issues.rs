use super::{Backend, GitLabClient, GitLabError, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Member {
    pub id: u64,
    pub username: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Label {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Issue {
    pub id: u64,
    pub iid: u64,
    pub project_id: u64,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub confidential: bool,
    pub web_url: String,
    pub labels: Vec<String>,
    pub assignees: Vec<Member>,
    pub author: Option<Member>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Note {
    pub id: u64,
    pub body: String,
    pub author: Option<Member>,
    pub created_at: Option<String>,
    pub system: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Draft {
    pub title: String,
    pub description: String,
    pub labels: Vec<Label>,
    pub assignees: Vec<Member>,
    pub confidential: bool,
}

pub fn quick_actions(text: &str) -> bool {
    text.split(['\r','\n']).any(|s| s.trim_start().starts_with('/'))
}

impl GitLabClient {
    pub async fn issues(&self, project: u64, search: Option<&str>, limit: u32, page: usize)
        -> Result<(Vec<Issue>, Option<usize>)>
    {
        let Backend::Http(http) = &self.backend else { return Err(GitLabError::DemoAction) };
        let mut path = format!("/api/v4/projects/{project}/issues?scope=all&per_page={limit}");
        if let Some(q) = search {
            path.push_str(&format!("&search={}", urlencoding::encode(q)));
        }
        let (items, next) = http.get_page::<Issue>(&path, page).await?;
        if items.iter().any(|i| i.project_id != project) {
            return Err(GitLabError::Issue("Unexpected issue project"));
        }
        Ok((items, next))
    }

    pub async fn issue(&self, project: u64, iid: u64) -> Result<Issue> {
        let issue: Issue = self.get_json(&format!("/api/v4/projects/{project}/issues/{iid}")).await?;
        if issue.project_id != project || issue.iid != iid {
            return Err(GitLabError::Issue("Unexpected issue target"));
        }
        Ok(issue)
    }

    pub async fn comments(&self, project: u64, iid: u64, page: usize)
        -> Result<(Vec<Note>, Option<usize>)>
    {
        let Backend::Http(http) = &self.backend else { return Err(GitLabError::DemoAction) };
        let path = format!("/api/v4/projects/{project}/issues/{iid}/notes?per_page=20&activity_filter=only_comments");
        let (mut notes, next) = http.get_page::<Note>(&path, page).await?;
        notes.retain(|n| !n.system);
        Ok((notes, next))
    }

    pub async fn issue_labels(&self, project: u64, search: &str) -> Result<Vec<Label>> {
        self.get_paginated_json(&format!(
            "/api/v4/projects/{project}/labels?per_page=100&search={}", urlencoding::encode(search)
        )).await
    }

    pub async fn issue_members(&self, project: u64, query: &str) -> Result<Vec<Member>> {
        self.get_paginated_json(&format!(
            "/api/v4/projects/{project}/members/all?per_page=100&query={}", urlencoding::encode(query)
        )).await
    }

    pub async fn resolve_fields(&self, project: u64, labels: &[String], users: &[String])
        -> Result<(Vec<Label>, Vec<Member>)>
    {
        let mut selected = Vec::new();
        for name in labels {
            if name.trim().is_empty() || name.contains(',') || name.trim() != name {
                return Err(GitLabError::Issue("Expected a single existing label per entry"));
            }
            let label = self.issue_labels(project, name).await?.into_iter()
                .find(|l| l.name == *name).ok_or(GitLabError::Issue("Project label not found"))?;
            if !selected.contains(&label) { selected.push(label); }
        }
        let mut members = Vec::new();
        for user in users {
            let username = user.strip_prefix('@').unwrap_or(user);
            if username.trim().is_empty() { return Err(GitLabError::Issue("Empty username")); }
            let member = self.issue_members(project, username).await?.into_iter()
                .find(|m| m.username.eq_ignore_ascii_case(username))
                .ok_or(GitLabError::Issue("Project member not found"))?;
            if !members.contains(&member) { members.push(member); }
        }
        Ok((selected, members))
    }

    pub async fn verify_draft(&self, project: u64, draft: &Draft) -> Result<()> {
        let labels: Vec<_> = draft.labels.iter().map(|l| l.name.clone()).collect();
        let users: Vec<_> = draft.assignees.iter().map(|m| m.username.clone()).collect();
        let (current, members) = self.resolve_fields(project, &labels, &users).await?;
        if current != draft.labels || members != draft.assignees {
            return Err(GitLabError::Issue("Labels or project members changed. Review the issue again."));
        }
        Ok(())
    }

    pub async fn create_issue(&self, project: u64, draft: &Draft) -> Result<Issue> {
        let Backend::Http(http) = &self.backend else { return Err(GitLabError::DemoAction) };
        let mut body = json!({"title":draft.title,"description":draft.description,"confidential":draft.confidential});
        if !draft.labels.is_empty() {
            body["labels"] = json!(draft.labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(","));
        }
        if !draft.assignees.is_empty() {
            body["assignee_ids"] = json!(draft.assignees.iter().map(|m| m.id).collect::<Vec<_>>());
        }
        http.post_body(&format!("/api/v4/projects/{project}/issues"), Some(&body)).await
    }

    pub async fn comment(&self, project: u64, iid: u64, body: &str) -> Result<Note> {
        let Backend::Http(http) = &self.backend else { return Err(GitLabError::DemoAction) };
        http.post_body(&format!("/api/v4/projects/{project}/issues/{iid}/notes"), Some(&json!({"body":body}))).await
    }
}
