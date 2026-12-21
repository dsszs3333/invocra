//! Follow the single upstream trigger exposed by GitLab, from the requested run to its root.
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Backend, GitLabClient, Pipeline, Result};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PipelineLink {
    pub project_id: u64,
    pub project: String,
    pub pipeline: Pipeline,
}

impl PipelineLink {
    #[must_use]
    pub fn key(&self) -> (u64, u64) {
        (self.project_id, self.pipeline.id)
    }
}

#[derive(Debug, Serialize)]
pub struct PipelineChain {
    pub runs: Vec<PipelineLink>,
    pub notice: Option<&'static str>,
}

const QUERY: &str = r"query InvocraUpstream($path: ID!, $iid: ID!) {
  project(fullPath: $path) {
    pipeline(iid: $iid) {
      id
      upstream { id project { id fullPath } }
    }
  }
}";

#[derive(Deserialize)]
struct QueryResult {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Data { project: Option<Project> }
#[derive(Deserialize)]
struct Project { pipeline: Option<Run> }
#[derive(Deserialize)]
struct Run { id: String, upstream: Option<Parent> }
#[derive(Deserialize)]
struct Parent { id: String, project: Owner }
#[derive(Deserialize)]
struct Owner {
    id: String,
    #[serde(rename = "fullPath")]
    path: String,
}

fn pipeline_id(gid: &str) -> Option<u64> {
    gid.strip_prefix("gid://gitlab/Ci::Pipeline/")?.parse().ok()
}

impl GitLabClient {
    /// Resolve a project-local number without guessing from a REST 404.
    pub async fn pipeline_id_by_iid(&self, project_id: u64, iid: u64) -> Result<Option<u64>> {
        let Backend::Http(client) = &self.backend else { return Ok(None) };
        let project = self.get_project(project_id).await?;
        let Some(path) = project.path_with_namespace else { return Ok(None) };
        let body = json!({
            "query":"query ByIid($path: ID!, $iid: ID!) { project(fullPath: $path) { pipeline(iid: $iid) { id } } }",
            "variables":{"path":path,"iid":iid.to_string()}
        });
        let result: QueryResult = client.post_body("/api/graphql", Some(&body)).await?;
        if project.id != project_id || !result.errors.is_empty() {
            return Ok(None);
        }
        Ok(result.data.and_then(|d| d.project).and_then(|p| p.pipeline).and_then(|run| pipeline_id(&run.id)))
    }

    /// Returns visible runs in trigger order. Check scope before fetching each parent.
    ///
    /// # Errors
    /// Returns an error when the starting project or pipeline cannot be loaded.
    pub async fn get_pipeline_chain(
        &self, project_id: u64, id: u64, allowed: impl Fn(u64) -> bool,
    ) -> Result<PipelineChain> {
        let mut runs = Vec::new();
        if !allowed(project_id) {
            return Ok(PipelineChain { runs, notice: Some("Project outside configured scope") });
        }
        let pipeline = self.get_pipeline(project_id, id).await?;
        let project = self.get_project(project_id).await?;
        runs.push(PipelineLink {
            project_id, project: project.path_with_namespace.unwrap_or(project.name), pipeline,
        });
        let unavailable = Some("Upstream unavailable · showing known runs");
        let notice = loop {
            let Some(current) = runs.last() else { break unavailable };
            let Backend::Http(client) = &self.backend else { break None };
            let Some(iid) = current.pipeline.iid else { break unavailable };
            let body = json!({"query":QUERY, "variables":{"path":current.project,"iid":iid.to_string()}});
            let Ok(response) = client.post_body::<QueryResult>("/api/graphql", Some(&body)).await else {
                break unavailable;
            };
            let Some(run) = response.data.and_then(|d| d.project).and_then(|p| p.pipeline) else {
                break unavailable;
            };
            if pipeline_id(&run.id) != Some(current.pipeline.id) || !response.errors.is_empty() {
                break unavailable;
            }
            let Some(parent) = run.upstream else { break None };
            let Some(pid) = parent.project.id.strip_prefix("gid://gitlab/Project/")
                .and_then(|s| s.parse::<u64>().ok()) else { break unavailable };
            if !allowed(pid) {
                break Some("Upstream outside configured scope");
            }
            let Some(id) = pipeline_id(&parent.id) else { break unavailable };
            if runs.iter().any(|r| r.key() == (pid, id)) {
                break Some("Repeated pipeline · stopped following triggers");
            }
            if runs.len() >= 64 {
                break Some("Showing the nearest 64 runs");
            }
            let Ok(pipeline) = self.get_pipeline(pid, id).await else { break unavailable };
            if pipeline.id != id {
                break unavailable;
            }
            runs.push(PipelineLink { project_id: pid, project: parent.project.path, pipeline });
        };
        runs.reverse();
        Ok(PipelineChain { runs, notice })
    }
}

#[cfg(test)]
mod tests {
    use httpmock::{Method, MockServer};
    use super::*;

    #[tokio::test]
    async fn follows_project_iids_but_fetches_by_global_id_and_stops_at_scope() {
        let server = MockServer::start_async().await;
        server.mock_async(|when, then| {
            when.path("/api/v4/projects/3");
            then.json_body(json!({"id":3,"name":"deploy","path_with_namespace":"team/deploy"}));
        }).await;
        for (project, name, parent) in [(3, "deploy", "build"), (2, "build", "app"), (1, "app", "deploy")] {
            let id = project * 100;
            let previous = if project == 1 { 3 } else { project - 1 };
            server.mock_async(|when, then| {
                when.path(format!("/api/v4/projects/{project}/pipelines/{id}"));
                then.json_body(json!({"id":id,"iid":7,"status":"success"}));
            }).await;
            server.mock_async(|when, then| {
                when.method(Method::POST).path("/api/graphql")
                    .json_body(json!({"query":QUERY,"variables":{"path":format!("team/{name}"),"iid":"7"}}));
                then.json_body(json!({"data":{"project":{"pipeline":{
                    "id":format!("gid://gitlab/Ci::Pipeline/{id}"),
                    "upstream":{"id":format!("gid://gitlab/Ci::Pipeline/{}",previous*100),
                        "project":{"id":format!("gid://gitlab/Project/{previous}"),"fullPath":format!("team/{parent}")}}
                }}}}));
            }).await;
        }
        let client = GitLabClient::new(server.base_url(), "test", None).unwrap();
        let scoped = client.get_pipeline_chain(3, 300, |id| id != 1).await.unwrap();
        assert_eq!(scoped.notice, Some("Upstream outside configured scope"));
        assert_eq!(scoped.runs.iter().map(PipelineLink::key).collect::<Vec<_>>(), [(2,200),(3,300)]);
        let all = client.get_pipeline_chain(3, 300, |_| true).await.unwrap();
        assert_eq!(all.runs.len(), 3);
        assert_eq!(all.runs[0].project, "team/app");
        assert!(all.notice.unwrap().contains("Repeated"));
    }
}
