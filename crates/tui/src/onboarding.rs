//! First-run setup wizard: GitLab URL → token → group/project selection.
//!
//! Runs its own terminal event loop (separate from the dashboard) and, on success, persists the
//! token to the keyring and the chosen sources to `projects.toml`, returning a ready client.

use std::io::{self, Stdout};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use anyhow::Result;
use crossterm::event::{Event as CEvent, KeyEventKind};
use gitlab::{AccessibleGroup, AccessibleProject, GitLabClient};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use storage::TokenStore;
use tokio::sync::mpsc;

use crate::{restore_terminal, InstanceRuntime, RefreshSources, TerminalModeGuard};

mod render;
mod state;

use state::{OnboardingCommand, OnboardingState, Step, DEFAULT_GITLAB_URL};

#[derive(Debug)]
enum OnbEvent {
    Input(CEvent),
    Validated(Box<Result<ValidatedData, String>>),
}

#[derive(Debug)]
struct ValidatedData {
    client: GitLabClient,
    groups: Vec<AccessibleGroup>,
    projects: Vec<AccessibleProject>,
    existing: Option<RefreshSources>,
}

/// Runs the setup wizard, looping so the user can configure several instances in one pass. Returns
/// `Ok(None)` if cancelled before any instance was committed, otherwise the committed instances.
/// The caller is responsible for persisting them to the config (tokens are already saved to the
/// keyring during validation).
///
/// # Errors
///
/// Returns an error if the terminal cannot be set up or a token cannot be saved to the keyring.
pub async fn run_onboarding(default_url: Option<String>, cfg: &config::AppConfig) -> Result<Option<Vec<InstanceRuntime>>> {
    let start_url = default_url.filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_GITLAB_URL.to_string());
    let mut state = OnboardingState::new(start_url);
    state.load_connections(cfg);
    wizard(state).await
}

pub(super) async fn dashboard_wizard(
    cfg: &config::AppConfig, active: Option<String>,
) -> Result<Option<Vec<InstanceRuntime>>> {
    let mut state = OnboardingState::new(DEFAULT_GITLAB_URL.to_string());
    state.load_connections(cfg);
    state.existing = cfg.instances.iter().map(|i| i.url.clone()).collect();
    if let Some(url) = active {
        anyhow::ensure!(state.existing.contains(&url), "Instance no longer configured");
        state.url = url;
        state.updating = true;
        state.enter_token();
    }
    wizard(state).await
}

async fn wizard(state: OnboardingState) -> Result<Option<Vec<InstanceRuntime>>> {
    let mut mode_guard = TerminalModeGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;

    let result = run_loop(&mut terminal, state).await;

    restore_terminal(&mut terminal)?;
    mode_guard.restore()?;
    result
}

async fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    mut state: OnboardingState,
) -> Result<Option<Vec<InstanceRuntime>>> {
    let (tx, mut rx) = mpsc::channel::<OnbEvent>(64);
    let stop = Arc::new(AtomicBool::new(false));
    let reader = crate::spawn_event_reader(tx.clone(), stop.clone(), OnbEvent::Input);

    let mut completed: Vec<InstanceRuntime> = Vec::new();

    let result = loop {
        if let Err(err) = terminal.draw(|frame| render::render(frame, &state)) {
            break Err(err.into());
        }

        match rx.recv().await {
            Some(OnbEvent::Input(CEvent::Key(key))) => {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match state.apply_key(&key) {
                    Some(OnboardingCommand::Cancel | OnboardingCommand::Finish) => {
                        break Ok(done(completed));
                    }
                    Some(OnboardingCommand::Validate { url, token }) => {
                        if completed.iter().any(|rt| crate::cache::cache_identity(&rt.url) == crate::cache::cache_identity(&url)) {
                            state.error = Some("Instance already added. Press Esc to go back.".into());
                            continue;
                        }
                        state.step = Step::Validating;
                        state.error = None;
                        spawn_validate(tx.clone(), url, token, state.updating, state.proxy().map(str::to_owned));
                    }
                    Some(OnboardingCommand::Commit) => {
                        completed.push(commit(&mut state));
                        state.step = Step::AddMore;
                    }
                    Some(OnboardingCommand::AddAnother) => state.reset_for_next(),
                    None => {}
                }
            }
            Some(OnbEvent::Input(_)) => {}
            Some(OnbEvent::Validated(result)) => match *result {
                Ok(data) => {
                    // An empty token reuses the active credential. Never copy an environment token into the keyring.
                    if !state.token_input().is_empty() {
                        if let Err(err) = TokenStore::for_instance(state.gitlab_url()).save_token(state.token_input()) {
                            state.error = Some(err.to_string());
                            state.step = Step::Token;
                            continue;
                        }
                    }
                    if let Some(sources) = data.existing {
                        completed.push(InstanceRuntime {
                            proxy: state.proxy().map(str::to_owned),
                            url: state.url,
                            client: data.client,
                            sources,
                            releases: Vec::new(),
                            request_overrides: Default::default(),
                        });
                        break Ok(done(completed));
                    }
                    state.enter_selection(&data.groups, &data.projects);
                    state.client = Some(data.client);
                }
                Err(message) => {
                    state.error = Some(message);
                    state.step = Step::Token;
                }
            },
            None => break Ok(done(completed)),
        }
    };
    drop(rx);
    stop.store(true, Ordering::SeqCst);
    let _ = reader.await;
    result
}

/// `Some` of the committed instances, or `None` when nothing was committed.
fn done(completed: Vec<InstanceRuntime>) -> Option<Vec<InstanceRuntime>> {
    if completed.is_empty() {
        None
    } else {
        Some(completed)
    }
}

/// Captures the instance the user just finished configuring into a runtime descriptor.
fn commit(state: &mut OnboardingState) -> InstanceRuntime {
    let (projects, groups) = state.collect_selection();
    let client = state
        .client
        .take()
        .expect("client is set before reaching the selection step");
    InstanceRuntime {
        releases: Vec::new(),
        request_overrides: Default::default(),
        proxy: state.proxy().map(str::to_owned),
        url: state.gitlab_url().to_string(),
        client,
        sources: RefreshSources { projects, groups },
    }
}

fn spawn_validate(tx: mpsc::Sender<OnbEvent>, url: String, token: String, updating: bool, proxy: Option<String>) {
    tokio::spawn(async move {
        let result = match config::load_config() {
            Ok(cfg) => validate(cfg, url, token, updating, proxy).await,
            Err(err) => Err(err.to_string()),
        };
        let _ = tx.send(OnbEvent::Validated(Box::new(result))).await;
    });
}

async fn validate(cfg: config::AppConfig, url: String, token: String, updating: bool, proxy: Option<String>) -> Result<ValidatedData, String> {
    let requests = cfg.requests_for(&url);
    let token = if updating && token.is_empty() {
        TokenStore::for_instance(&url).load_token().map_err(|_| "Cannot read the saved token")?
            .ok_or("No saved token. Enter a Personal Access Token.")?
    } else { token };
    let existing = if updating {
        let item = cfg.instances.into_iter().find(|i| i.url == url)
            .ok_or("Instance no longer configured")?;
        Some(RefreshSources { projects:item.projects, groups:item.groups })
    } else {
        None
    };
    let client = GitLabClient::new(&url, &token, proxy.as_deref())
        .map_err(|err| err.to_string())?
        .with_request_policy(requests.limit(), requests.automatic());
    client.get_current_user().await.map_err(|err| {
        if err.is_unauthorized() {
            String::from("Invalid token (401). Check the token and its scope.")
        } else if matches!(err, gitlab::GitLabError::Status { status: Some(407), .. }) {
            "Proxy authentication failed (407). Check proxy credentials.".into()
        } else {
            let route = match proxy.as_deref() {
                None => "Check environment proxy settings",
                Some("direct") => "Check direct access or VPN",
                Some(_) => "Check the proxy or tunnel",
            };
            match &err {
                gitlab::GitLabError::Request { source, .. } if source.is_timeout() =>
                    format!("Connection timed out. {route}."),
                gitlab::GitLabError::Request { source, .. } if source.is_connect() =>
                    format!("Cannot connect to GitLab. {route}."),
                _ => format!("{route}. {err}"),
            }
        }
    })?;
    let (groups, projects) = if updating {
        (Vec::new(), Vec::new())
    } else {
        let groups = client.list_groups().await.map_err(|err| err.to_string())?;
        let projects = client.list_projects().await.map_err(|err| err.to_string())?;
        (groups, projects)
    };
    Ok(ValidatedData { client, groups, projects, existing })
}

#[cfg(test)]
mod tests {
    use httpmock::{Method, MockServer};

    #[tokio::test]
    async fn token_update_validates_only_the_current_user_and_retains_sources() {
        let server = MockServer::start_async().await;
        let url = server.base_url();
        let mut cfg = config::default_config().unwrap();
        cfg.instances[0].url = url.clone();
        let projects = cfg.instances[0].projects.clone();
        let groups = cfg.instances[0].groups.clone();
        let user = server.mock_async(|when,then| {
            when.method(Method::GET).path("/api/v4/user").header("PRIVATE-TOKEN", "valid");
            then.json_body(serde_json::json!({"username":"test"}));
        }).await;
        let denied = server.mock_async(|when,then| {
            when.method(Method::GET).path("/api/v4/user").header("PRIVATE-TOKEN", "bad");
            then.status(401);
        }).await;
        let err = super::validate(cfg.clone(), url.clone(), "bad".into(), true, None).await.unwrap_err();
        assert!(err.contains("401"));
        let data = super::validate(cfg, url, "valid".into(), true, Some("direct".into())).await.unwrap();
        let sources = data.existing.unwrap();
        assert_eq!(sources.projects, projects);
        assert_eq!(sources.groups, groups);
        user.assert_async().await;
        denied.assert_async().await;
    }
}
