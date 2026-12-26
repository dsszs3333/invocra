use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use gitlab::MergeRequest;

use super::util::{columns, fit, status_text, status_width, width, panel_block, spinner_frame, status_color, status_icon};
use crate::state::{AppState, Focus, HeadPipelineSlot};

/// Renders the `[5] MRs` panel. Collapsed (title line only) it still shows the count, so the
/// panel is informative without stealing space from the log.
pub(crate) fn render(frame: &mut Frame, area: Rect, state: &AppState) {
    let panel = &state.mr_panel;
    let focused = state.focus == Focus::MergeRequests;

    let count = if panel.mrs.len() == 50 {
        String::from("50+")
    } else {
        panel.mrs.len().to_string()
    };
    let loading_marker = if panel.loading {
        format!(" {}", spinner_frame())
    } else {
        String::new()
    };
    let title = format!(
        "[5] MRs ({count}) — {}{loading_marker}",
        panel.scope.label()
    );
    let block = panel_block(&title, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 {
        return; // collapsed to the title line
    }

    if panel.loading && panel.mrs.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("{} Loading merge requests...", spinner_frame())),
            inner,
        );
        return;
    }
    if let Some(error) = &panel.error {
        frame.render_widget(
            Paragraph::new(error.as_str())
                .style(Style::default().fg(Color::Yellow))
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    if panel.mrs.is_empty() {
        frame.render_widget(Paragraph::new("No open merge requests"), inner);
        return;
    }

    let number = panel.mrs.iter().map(|m| width(&format!("!{}", m.iid))).max().unwrap_or(2);
    let statuses = panel.mrs.iter().filter_map(|m| match panel.head_pipelines.get(&(m.project_id, m.iid)) {
        Some(HeadPipelineSlot::Loaded(Some(p))) => Some(&p.status),
        _ => None,
    });
    let ci = status_width(statuses, inner.width.saturating_sub(number + 16).max(9));
    let status = panel.mrs.iter().map(|m| width(&mr_status(m))).max().unwrap_or(6).clamp(6, 24);
    let (widths, title_room) = columns(inner.width, &[number, 0, ci], &[status, 12, 24], 16);
    let rows = panel.mrs.iter().map(|mr| {
        Row::new([
            Cell::from(format!("!{}", mr.iid)),
            Cell::from(fit(&mr.title, title_room)),
            ci_cell(state, mr, ci),
            Cell::from(fit(&mr_status(mr), status)),
            Cell::from(mr.author.as_ref().map_or("-", |a| a.username.as_str())),
            Cell::from(format!("{}→{}", mr.source_branch, mr.target_branch)),
        ])
    });
    let highlight = if focused {
        Style::default().bg(Color::Blue).fg(Color::Black)
    } else {
        Style::default().add_modifier(Modifier::DIM)
    };
    let table = Table::new(rows, widths)
    .header(Row::new(["MR", "Title", "CI", "Status", "Author", "Branches"]))
    .row_highlight_style(highlight);

    let mut table_state = TableState::default();
    table_state.select(Some(panel.selected));
    frame.render_stateful_widget(table, inner, &mut table_state);

    let viewport = usize::from(inner.height).saturating_sub(1);
    super::util::render_vertical_scrollbar(frame, area, panel.mrs.len(), viewport, panel.selected);
}

/// The CI column: the head pipeline's status once fetched, a spinner while loading, `-` when the
/// MR has no pipeline, and `?` before the row has been selected (fetch is selection-driven).
fn ci_cell(state: &AppState, mr: &MergeRequest, room: u16) -> Cell<'static> {
    match state.mr_panel.head_pipelines.get(&(mr.project_id, mr.iid)) {
        Some(HeadPipelineSlot::Loading) => Cell::from(spinner_frame().to_string()),
        Some(HeadPipelineSlot::Loaded(Some(pipeline))) => Cell::from(
            status_text(&pipeline.status, status_icon(&pipeline.status), room))
        .style(Style::default().fg(status_color(&pipeline.status))),
        Some(HeadPipelineSlot::Loaded(None)) => Cell::from("-"),
        Some(HeadPipelineSlot::Failed(_)) => {
            Cell::from("error").style(Style::default().fg(Color::Yellow))
        }
        None => Cell::from("?"),
    }
}

/// The Status column: draft/conflicts trump the server's detailed merge status.
pub(super) fn mr_status(mr: &MergeRequest) -> String {
    if mr.draft {
        String::from("draft")
    } else if mr.has_conflicts {
        String::from("conflicts")
    } else {
        match mr.detailed_merge_status.as_deref() {
            Some("mergeable") | None => String::from("open"),
            Some(other) => other.replace('_', " "),
        }
    }
}
