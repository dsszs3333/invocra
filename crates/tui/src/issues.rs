use crate::{input::Command, state::{AppState, Focus, Overlay}};
use crossterm::event::KeyCode;
use gitlab::{GitLabClient, GitLabError, issues::{Draft, Label, Member, quick_actions}};
use ratatui::{Frame, layout::Rect, style::Stylize, text::Line, widgets::{Block, Clear, Paragraph}};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Task {
    Labels(u64, String),
    Members(u64, String),
    Create(u64, Draft),
}

#[derive(Debug, PartialEq)]
pub(crate) enum Response {
    Labels(Vec<Label>),
    Members(Vec<Member>),
    Created(String),
    Error(String),
}

impl Task {
    pub(crate) fn spawn(self, client: GitLabClient, tx: tokio::sync::mpsc::Sender<crate::AppEvent>,
        instance: usize, generation: u64) {
        tokio::spawn(async move {
            let result = self.run(&client).await;
            let _ = tx.send(crate::AppEvent::IssueReady { instance, generation, result }).await;
        });
    }

    async fn run(self, client: &GitLabClient) -> Response {
        let result = match self {
            Self::Labels(id, query) => client.issue_labels(id, &query).await.map(Response::Labels),
            Self::Members(id, query) => client.issue_members(id, query.trim_start_matches('@')).await.map(Response::Members),
            Self::Create(id, draft) => {
                if let Err(e) = client.verify_draft(id, &draft).await {
                    return error(e);
                }
                client.create_issue(id, &draft).await.map(|issue|
                    Response::Created(format!("Created issue #{} · {}", issue.iid, issue.web_url)))
            }
        };
        result.unwrap_or_else(error)
    }
}

fn error(e: GitLabError) -> Response {
    Response::Error(match e {
        GitLabError::Issue(reason) => reason.into(),
        GitLabError::Status { status: Some(code), .. } => format!("GitLab HTTP {code}. Check project access and fields."),
        _ => "Request failed. Check GitLab before retrying.".into(),
    })
}

#[derive(Debug, PartialEq)]
pub(crate) struct Form {
    project: u64,
    name: String,
    draft: Draft,
    field: usize,
    cursor: usize,
    query: String,
    options: Option<Response>,
    selected: usize,
    review: bool,
    scroll: usize,
    max_scroll: usize,
    busy: bool,
    notice: String,
}

impl AppState {
    pub(crate) fn issue_description(&self) -> String {
        let (Some(job), Some(p)) = (self.selected_job_item(), self.active_pipeline()) else { return String::new() };
        let link = |id, url: &Option<String>| url.clone().unwrap_or_else(|| format!("#{id}"));
        format!("Pipeline: {}\nJob: {}\nRef: {}\nSHA: {}", link(p.id, &p.web_url), link(job.id, &job.web_url),
            p.ref_.as_deref().unwrap_or("unknown"), p.sha.as_deref().unwrap_or("unknown"))
    }

    pub(crate) fn open_issue(&mut self) -> Vec<Command> {
        let target = match self.focus {
            Focus::Projects => self.selected_project_id.map(|id| (id, String::new(), String::new())),
            Focus::Detail => self.active_pipeline_project_id().zip(self.selected_job_item())
                .map(|(id, job)| (id, job.name.clone(), self.issue_description())),
            Focus::Log => self.log.as_ref().map(|log| (log.project_id, log.job_name.clone(), log.issue_description.clone())),
            _ => None,
        };
        let Some((project, title, description)) = target else {
            self.status_message = "Select a project, job or log first".into();
            return vec![];
        };
        let Some(item) = self.items.iter().find(|i| i.configured.id == project) else {
            self.status_message = "Issue project is outside the dashboard".into();
            return vec![];
        };
        let name = item.project.as_ref().and_then(|p| p.path_with_namespace.clone()).unwrap_or_else(|| item.configured.name.clone());
        self.issue_generation += 1;
        self.overlay = Overlay::Issue(Box::new(Form {
            project, name, cursor:title.len(), draft:Draft {title, description, ..Draft::default()},
            field:0, query:String::new(), options:None, selected:0, review:false,
            scroll:0, max_scroll:0, busy:false, notice:String::new(),
        }));
        vec![]
    }

    pub(crate) fn issue_key(&mut self, key: KeyCode) -> Vec<Command> {
        let Overlay::Issue(form) = &mut self.overlay else { return vec![] };
        if key == KeyCode::Esc && !form.review && form.options.is_none() {
            self.overlay = Overlay::None;
            return vec![];
        }
        if form.busy { return vec![]; }
        if let Some(task) = form.key(key) {
            form.busy = true;
            return vec![Command::Issue(task)];
        }
        vec![]
    }

    pub(crate) fn issue_result(&mut self, result: Response) {
        let Overlay::Issue(form) = &mut self.overlay else { return };
        form.busy = false;
        match result {
            Response::Created(message) => {
                self.status_message = message;
                self.overlay = Overlay::None;
            }
            Response::Error(message) => {
                form.review = false;
                form.notice = message;
            }
            list => {
                form.options = Some(list);
                form.selected = 0;
                if form.count() == 0 {
                    form.options = None;
                    form.notice = "No matches".into();
                }
            }
        }
    }
}

fn toggle<T: Clone + PartialEq>(list: &mut Vec<T>, value: &T) {
    if let Some(index) = list.iter().position(|v| v == value) { list.remove(index); }
    else { list.push(value.clone()); }
}

impl Form {
    fn count(&self) -> usize {
        match &self.options {
            Some(Response::Labels(items)) => items.len(),
            Some(Response::Members(items)) => items.len(),
            _ => 0,
        }
    }

    fn key(&mut self, key: KeyCode) -> Option<Task> {
        use KeyCode::*;
        self.notice.clear();
        if self.review {
            match key {
                Esc => self.review = false,
                Char('y') => return Some(Task::Create(self.project, self.draft.clone())),
                Up => self.scroll = self.scroll.saturating_sub(1),
                Down => self.scroll = (self.scroll + 1).min(self.max_scroll),
                Home => self.scroll = 0,
                End => self.scroll = self.max_scroll,
                _ => {}
            }
        } else if let Some(options) = &self.options {
            match key {
                Up => self.selected = self.selected.saturating_sub(1),
                Down => self.selected = (self.selected + 1).min(self.count() - 1),
                Enter => match options {
                    Response::Labels(v) => toggle(&mut self.draft.labels, &v[self.selected]),
                    Response::Members(v) => toggle(&mut self.draft.assignees, &v[self.selected]),
                    _ => {}
                },
                Esc => self.options = None,
                _ => {}
            }
        } else {
            match key {
                Tab | BackTab => {
                    self.field = (self.field + if key == Tab { 1 } else { 4 }) % 5;
                    self.query.clear();
                    self.cursor = match self.field {
                        0 => self.draft.title.len(),
                        1 => self.draft.description.len(),
                        _ => 0,
                    };
                }
                F(2) => {
                    if self.draft.title.trim().is_empty() {
                        self.notice = "Enter a title first".into();
                    } else {
                        self.review = true;
                        self.scroll = 0;
                    }
                }
                Enter if self.field == 2 => return Some(Task::Labels(self.project, self.query.clone())),
                Enter if self.field == 3 => return Some(Task::Members(self.project, self.query.clone())),
                Char(' ') | Enter if self.field == 4 => self.draft.confidential = !self.draft.confidential,
                _ if self.field < 4 => self.edit(key),
                _ => {}
            }
        }
        None
    }

    fn edit(&mut self, key: KeyCode) {
        use KeyCode::*;
        let text = match self.field {
            0 => &mut self.draft.title,
            1 => &mut self.draft.description,
            _ => &mut self.query,
        };
        let i = self.cursor;
        let prev = text[..i].char_indices().next_back().map_or(0, |(pos,_)| pos);
        match key {
            Left => self.cursor = prev,
            Right => self.cursor += text[i..].chars().next().map_or(0, char::len_utf8),
            Home => self.cursor = 0,
            End => self.cursor = text.len(),
            Backspace => { text.replace_range(prev..i, ""); self.cursor = prev; }
            Delete if i < text.len() => { text.remove(i); }
            Enter if self.field == 1 => { text.insert(i, '\n'); self.cursor += 1; }
            Char(c) if !c.is_control() => { text.insert(i, c); self.cursor += c.len_utf8(); }
            _ => {}
        }
    }
}

impl Form {
    fn hint(&self) -> &'static str {
        if self.busy { return "Working…" }
        if self.review { return "y create · Esc edit · ↑↓ scroll" }
        if self.options.is_some() { return "↑↓ move · Enter toggle · Esc back" }
        match self.field {
            2 | 3 => "Enter search · Tab next · F2 review · Esc cancel",
            4 => "Space toggle · Tab next · F2 review · Esc cancel",
            _ => "Tab next · F2 review · Esc cancel",
        }
    }

    fn fields(&self) -> [String; 5] {
        let d = &self.draft;
        let mut values = [
            d.title.clone(), d.description.clone(),
            d.labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(", "),
            d.assignees.iter().map(|m| format!("@{}", m.username)).collect::<Vec<_>>().join(", "),
            if d.confidential { "Yes" } else { "No" }.into(),
        ];
        if !self.review && self.field < 4 {
            if self.field < 2 {
                values[self.field].insert(self.cursor, '▏');
            } else {
                let mut query = self.query.clone();
                query.insert(self.cursor, '▏');
                values[self.field].push_str(&format!("  Search: {query}"));
            }
        }
        values
    }

    fn rows(&self, width: usize) -> (Vec<Line<'static>>, usize) {
        let mut rows = vec![];
        let mut focus = 0;
        let labels = ["Title", "Description", "Labels", "Assignees", "Confidential"];
        for (i, value) in self.fields().into_iter().enumerate() {
            let active = i == self.field && !self.review;
            let name = labels[i];
            rows.push(if active { Line::from(format!("› {name}")).cyan().bold() }
                      else { Line::from(name).dark_gray().bold() });
            for part in value.split('\n') {
                let mut row = String::new();
                let mut used = 0;
                for c in part.chars() {
                    let c = if c.is_control() { '�' } else { c };
                    let mut bytes = [0; 4];
                    let size = ratatui::text::Span::raw(&*c.encode_utf8(&mut bytes)).width();
                    if used + size > width {
                        rows.push(Line::from(std::mem::take(&mut row)));
                        used = 0;
                    }
                    if active && c == '▏' { focus = rows.len(); }
                    row.push(c);
                    used += size;
                }
                rows.push(Line::from(row));
                if active && i == 4 { focus = rows.len() - 1; }
            }
        }
        (rows, focus)
    }

    fn choices(&self, list: &Response, height: usize) -> Vec<Line<'static>> {
        let start = self.selected.saturating_sub(height / 2);
        (start..self.count()).take(height).map(|i| {
            let (on, name) = match list {
                Response::Labels(v) => (self.draft.labels.contains(&v[i]), v[i].name.clone()),
                Response::Members(v) => (self.draft.assignees.contains(&v[i]), format!("@{} · {}", v[i].username, v[i].name)),
                _ => unreachable!(),
            };
            let line = Line::from(format!("[{}] {name}", if on { 'x' } else { ' ' }));
            if i == self.selected { line.black().on_cyan() } else { line }
        }).collect()
    }

    pub(crate) fn update_viewport(&mut self, area: Rect) {
        if self.review {
            let width = area.width.min(92).saturating_sub(2);
            let height = area.height.min(26).saturating_sub(4);
            self.max_scroll = self.rows(width.into()).0.len().saturating_sub(height.into());
            self.scroll = self.scroll.min(self.max_scroll);
        }
    }

    pub(crate) fn render(&self, frame: &mut Frame) {
        let full = frame.area();
        let w = full.width.min(92);
        let h = full.height.min(26);
        let area = Rect::new(full.x+(full.width-w)/2, full.y+(full.height-h)/2, w, h);
        let mode = if self.review { "Review issue" } else { "New issue" };
        let block = Block::bordered().title(format!(" {mode} · #{} {} ", self.project, self.name));
        let inner = block.inner(area);
        frame.render_widget(Clear, area);
        frame.render_widget(block, area);
        if inner.height < 3 || inner.width < 2 { return; }
        let height = inner.height - 2;
        let body = Rect::new(inner.x, inner.y, inner.width, height);
        let lines = if let Some(list) = &self.options {
            self.choices(list, height.into())
        } else {
            let (lines, focus) = self.rows(inner.width.into());
            let offset = if self.review { self.scroll } else { focus.saturating_sub(usize::from(height)/2) };
            let start = offset.min(lines.len().saturating_sub(height.into()));
            lines.into_iter().skip(start).take(height.into()).collect()
        };
        frame.render_widget(Paragraph::new(lines), body);
        let warning = if self.review && quick_actions(&self.draft.description) {
            if inner.width >= 38 { "Warning: GitLab may run slash commands" } else { "Warning: slash commands" }
        } else { &self.notice };
        frame.render_widget(Paragraph::new(warning).yellow(), Rect::new(inner.x, body.bottom(), inner.width, 1));
        let hint = if inner.width < 48 && !self.busy && !self.review && self.options.is_none() && matches!(self.field, 2 | 3) {
            "Enter search · Tab next · F2 review"
        } else { self.hint() };
        frame.render_widget(Paragraph::new(hint).cyan(), Rect::new(inner.x, body.bottom()+1, inner.width, 1));
    }
}
