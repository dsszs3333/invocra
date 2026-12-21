use crossterm::event::KeyCode;
use gitlab::{PipelineChain, PipelineLink};

use crate::input::{self, Command};
use crate::state::{AppState, Focus, Overlay};

#[derive(Debug, PartialEq)]
pub(crate) struct ChainView {
    pub owner: u64,
    pub runs: Vec<PipelineLink>,
    pub current: usize,
    pub selected: usize,
    pub loading: bool,
    pub notice: Option<&'static str>,
}

impl AppState {
    pub(crate) fn chain_position(&self) -> Option<usize> {
        let path = self.chains.get(&self.selected_project_id?)?;
        let key = (self.active_pipeline_project_id()?, self.active_pipeline()?.id);
        path.iter().position(|run| run.key() == key)
    }

    fn remember_run(&mut self) -> Option<(u64, usize)> {
        let item = self.selected_item()?;
        let owner = item.configured.id;
        let project_id = self.active_pipeline_project_id()?;
        let pipeline = self.active_pipeline()?.clone();
        if let Some(index) = self.chain_position() {
            self.chains.get_mut(&owner)?[index].pipeline = pipeline;
            return Some((owner, index));
        }
        let project = self.items.iter().find(|p| p.configured.id == project_id)
            .map_or_else(|| format!("Project {project_id}"), |p| p.configured.name.clone());
        self.chains.insert(owner, vec![PipelineLink { project_id, project, pipeline }]);
        Some((owner, 0))
    }

    pub(crate) fn open_chain(&mut self) -> Vec<Command> {
        let Some((owner, current)) = self.remember_run() else {
            self.status_message = "No pipeline selected".into();
            return Vec::new();
        };
        let runs = self.chains[&owner].clone();
        let (project_id, pipeline_id) = runs.last().expect("remembered run").key();
        self.chain_generation += 1;
        self.overlay = Overlay::Chain(ChainView {
            owner, runs, current, selected: current, loading: true, notice: None,
        });
        vec![Command::FetchChain { project_id, pipeline_id }]
    }

    pub(crate) fn accept_chain(&mut self, generation: u64, result: Option<PipelineChain>) {
        let Overlay::Chain(view) = &mut self.overlay else { return };
        if generation != self.chain_generation || self.selected_project_id != Some(view.owner) {
            return;
        }
        view.loading = false;
        let Some(chain) = result else {
            view.notice = Some("GitLab unavailable · showing known runs");
            return;
        };
        // A permission boundary can hide a prefix we already traversed via bridge jobs.
        let overlap = chain.runs.len().min(view.runs.len());
        if !chain.runs.iter().rev().zip(view.runs.iter().rev()).all(|(a, b)| a.key() == b.key()) {
            view.notice = Some("Trigger path changed · reopen to refresh");
            return;
        }
        let added = chain.runs.len() - overlap;
        view.selected += added;
        view.current += added;
        view.notice = chain.notice;
        view.runs.splice(view.runs.len() - overlap.., chain.runs);
        self.chains.insert(view.owner, view.runs.clone());
    }

    pub(crate) fn chain_input(&mut self, code: KeyCode) -> Vec<Command> {
        let Overlay::Chain(view) = &mut self.overlay else { return Vec::new() };
        match code {
            KeyCode::Char('j') | KeyCode::Down => { input::step(&mut view.selected, view.runs.len(), true); }
            KeyCode::Char('k') | KeyCode::Up => { input::step(&mut view.selected, view.runs.len(), false); }
            KeyCode::Enter => {
                let owner = view.owner;
                let selected = view.selected;
                let key = view.runs[view.current].key();
                self.overlay = Overlay::None;
                if self.selected_project_id == Some(owner)
                    && self.active_pipeline_project_id() == Some(key.0)
                    && self.active_pipeline().map(|p| p.id) == Some(key.1)
                {
                    self.focus = Focus::Detail;
                    return self.jump_to_run(selected);
                }
                self.status_message = "Pipeline changed · reopen chain".into();
            }
            _ => {}
        }
        Vec::new()
    }

    pub(crate) fn follow_bridge(&mut self, child: PipelineLink) -> Vec<Command> {
        let Some((owner, index)) = self.remember_run() else { return Vec::new() };
        let path = self.chains.get_mut(&owner).expect("remembered run");
        if path[..=index].iter().any(|r| r.key() == child.key()) {
            self.status_message = "Repeated pipeline in trigger path".into();
            return Vec::new();
        }
        if path.get(index + 1).map(PipelineLink::key) != Some(child.key()) {
            path.truncate(index + 1);
            path.push(child);
        }
        self.jump_to_run(index + 1)
    }

    pub(crate) fn jump_to_run(&mut self, index: usize) -> Vec<Command> {
        let Some(owner) = self.selected_project_id else { return Vec::new() };
        let Some(run) = self.chains.get(&owner).and_then(|path| path.get(index)).cloned() else {
            return Vec::new();
        };
        if self.chain_position() == Some(index) {
            return Vec::new();
        }
        if owner == run.project_id && self.selected_item().and_then(|p| p.pipeline.as_ref())
            .is_some_and(|p| p.id == run.pipeline.id)
        {
            self.clear_viewed_pipeline();
            self.restore_trigger();
            return Vec::new();
        }
        vec![input::inspect_pipeline(self, owner, run.project_id, run.pipeline)]
    }

    pub(crate) fn restore_trigger(&mut self) {
        let Some(index) = self.chain_position() else { return };
        let Some(path) = self.selected_project_id.and_then(|id| self.chains.get(&id)) else { return };
        let Some(next) = path.get(index + 1) else { return };
        if let Some(row) = self.active_bridges().iter().position(|bridge| {
            bridge.downstream_pipeline.as_ref().is_some_and(|d| (d.project_id, d.id) == next.key())
        }) {
            self.selected_job = self.active_jobs().len() + row;
        }
    }
}

pub(crate) fn fetch(
    client: gitlab::GitLabClient, tx: tokio::sync::mpsc::Sender<crate::AppEvent>,
    instance: usize, generation: u64, project_id: u64, pipeline_id: u64,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let result = client.get_pipeline_chain(project_id, pipeline_id, |_| true).await.ok();
        let _ = tx.send(crate::AppEvent::ChainLoaded { instance, generation, result }).await;
    })
}
