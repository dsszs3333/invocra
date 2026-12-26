use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use super::state::{OnboardingState, Step, Tab};
use crate::render::invocra;

pub(super) fn render(frame: &mut Frame, state: &OnboardingState) {
    match state.step {
        Step::Url => render_url(frame, state),
        Step::Token | Step::Validating => render_connection(frame, state),
        Step::Select => render_select(frame, state),
        Step::AddMore => render_message(
            frame,
            "Instance added.\n\n[a] add another instance     [Enter] finish",
        ),
    }
}

fn render_connection(frame: &mut Frame, state: &OnboardingState) {
    let area = crate::render::util::centered_rect(95, Constraint::Length(16), frame.area());
    let title = if state.updating { " Update access token / connection " } else { " Step 2/3 · Connection " };
    let block = Block::bordered().title(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let mut lines = vec![
        Line::styled(state.gitlab_url(), Style::default().fg(Color::Cyan)),
        Line::from(""),
        Line::from("Personal Access Token"),
    ];
    let token = if state.updating && state.token_input().is_empty() {
        "Keep current token".into()
    } else { state.masked_token() };
    for (value, focused) in [(token, !state.connection_focus), (state.connection_label(), state.connection_focus)] {
        lines.push(if focused {
            Line::styled(format!("› {value}▌"), Style::default().fg(Color::Yellow))
        } else { Line::from(format!("  {value}")) });
    }
    lines.push(Line::from("Tab switch field · ←/→ connection"));
    if state.connection_focus {
        lines.push(Line::from("Proxy URL example · socks5://127.0.0.1:1080"));
    } else if !state.updating {
        lines.push(Line::from("Token scope · read_api to view, api to write."));
    }
    if state.step == Step::Validating {
        lines.push(Line::from("Checking connection…"));
    } else {
        lines.push(Line::from(if state.updating { "Enter validate and save · Esc cancel" } else { "Enter continue · Esc back" }));
        if let Some(error) = &state.error {
            lines.push(Line::styled(error.as_str(), Style::default().fg(Color::Red)));
        } else if std::env::var(storage::TOKEN_ENV_VAR).is_ok_and(|v| !v.trim().is_empty()) {
            lines.push(Line::from("INVOCRA_GITLAB_TOKEN overrides the saved token on restart."));
        }
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
}

fn render_url(frame: &mut Frame, state: &OnboardingState) {
    let screen = frame.area();
    let form_height = 11;
    let art_height = if screen.width >= invocra::ART_WIDTH
        && screen.height > invocra::ART_HEIGHT + form_height
    {
        invocra::ART_HEIGHT
    } else if screen.width >= invocra::WORDMARK_WIDTH
        && screen.height > invocra::WORDMARK_HEIGHT + form_height
    {
        invocra::WORDMARK_HEIGHT
    } else {
        1
    };
    let content_height = art_height + form_height + 1;
    let form_area = if screen.height >= content_height {
        let top = screen.y + (screen.height - content_height) / 2;
        invocra::render_placeholder(frame, Rect::new(screen.x, top, screen.width, art_height));
        Rect::new(screen.x, top + art_height + 1, screen.width, form_height)
    } else {
        screen
    };
    let area = crate::render::util::centered_rect(70, Constraint::Length(form_height), form_area);
    let block = Block::default()
        .title("Invocra — first run")
        .borders(Borders::ALL);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let step_no = "Step 1/3";
    let hint = "Press Enter for the default (https://gitlab.com).";
    let mut lines = vec![
        Line::from(Span::styled(
            step_no,
            Style::default().add_modifier(Modifier::DIM),
        )),
        Line::from(""),
        Line::from("GitLab URL"),
        Line::from(Span::styled(
            format!("> {}▌", state.url),
            Style::default().fg(Color::Yellow),
        )),
        Line::from(""),
        Line::from(Span::styled(
            hint,
            Style::default().add_modifier(Modifier::DIM),
        )),
    ];
    if let Some(error) = &state.error {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            error.as_str(),
            Style::default().fg(Color::Red),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Enter continue    Esc back",
        Style::default().add_modifier(Modifier::DIM),
    )));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
}

fn render_message(frame: &mut Frame, message: &str) {
    let area = crate::render::util::centered_rect(60, Constraint::Length(7), frame.area());
    let block = Block::default()
        .title("Invocra — first run")
        .borders(Borders::ALL);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: true }), inner);
}

fn render_select(frame: &mut Frame, state: &OnboardingState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(frame.area());

    frame.render_widget(tabs_line(state), chunks[0]);

    let active = match state.tab {
        Tab::Groups => &state.groups,
        Tab::Projects => &state.projects,
    };
    crate::picker::render_pick_list(frame, chunks[1], active);

    let footer = if active.filtering {
        Paragraph::new(format!("/{}▌  (Enter apply · Esc clear)", active.filter))
            .style(Style::default().fg(Color::Yellow))
    } else if let Some(error) = &state.error {
        Paragraph::new(error.as_str()).style(Style::default().fg(Color::Red))
    } else {
        Paragraph::new("space select  a all  c clear  / filter  tab switch list  enter add instance  esc cancel")
            .style(Style::default().add_modifier(Modifier::DIM))
    };
    frame.render_widget(footer, chunks[2]);
}

fn tabs_line(state: &OnboardingState) -> Paragraph<'static> {
    let groups = format!(" Groups: {} ", state.groups.selected_count());
    let projects = format!(" Projects: {} ", state.projects.selected_count());
    let active = Style::default().bg(Color::Green).fg(Color::Black);
    let idle = Style::default().add_modifier(Modifier::DIM);
    let (gs, ps) = match state.tab {
        Tab::Groups => (active, idle),
        Tab::Projects => (idle, active),
    };
    Paragraph::new(Line::from(vec![
        Span::styled(groups, gs),
        Span::raw("  "),
        Span::styled(projects, ps),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn startup_keeps_the_form_below_the_art_and_uses_a_compact_header_when_it_cannot_fit() {
        let state = OnboardingState::new("https://gitlab.com".into());
        for (width, height, art_height) in [
            (120, 36, 13),
            (85, 25, 13),
            (84, 25, 4),
            (85, 24, 4),
            (84, 16, 4),
            (84, 15, 1),
            (27, 16, 1),
        ] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
            terminal
                .draw(|frame| render(frame, &state))
                .expect("draw startup");
            let buffer = terminal.backend().buffer();
            let rows: Vec<String> = (0..height)
                .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
                .collect();
            assert!(rows.iter().any(|row| row.contains("Step 1/3")));
            if width >= 84 {
                assert!(rows.iter().any(|row| row.contains("https://gitlab.com")));
            }
            assert!(buffer.content().iter().all(|cell| cell.bg == Color::Reset));
            if art_height > 1 {
                let (art, art_width) = if art_height == 13 {
                    (include_str!("../render/invocra.txt"), invocra::ART_WIDTH)
                } else {
                    (
                        include_str!("../render/invocra-wordmark.txt"),
                        invocra::WORDMARK_WIDTH,
                    )
                };
                let top = usize::from((height - art_height - 12) / 2);
                let left = usize::from((width - art_width) / 2);
                for (y, line) in art.lines().enumerate() {
                    let actual: String = rows[top + y]
                        .chars()
                        .skip(left)
                        .take(usize::from(art_width))
                        .collect();
                    assert_eq!(actual, line, "startup artwork row {y}");
                }
            } else {
                assert!(rows.iter().any(|row| row.trim() == "Invocra"));
                assert!(!rows
                    .iter()
                    .flat_map(|row| row.chars())
                    .any(|ch| ('\u{2800}'..='\u{28ff}').contains(&ch)));
            }
        }
    }
}
