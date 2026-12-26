# Invocra

Watch GitLab pipelines across projects from one terminal. Open a release tag, follow a trigger into another project and read the job log.
You do not need a local copy of the repository.

![Open a release tag, trace the build and test pipelines, then review a manual deploy job](assets/ci-workflow.gif)

```bash
brew install dsszs3333/tap/invocra
invocra --demo
```

[Installation](#installation) · [Quick start](#quick-start) · [Hotkeys](#hotkeys) · [Local MCP server](#local-mcp-server) · [Agent skill](#agent-skill) · [Changelog](CHANGELOG.md)

## Demo

The recording follows tag `v2.4.0` across three projects on a mock GitLab server.
Press `T` to select a tag, then `Enter` to open its pipeline. Press `C` to see the chain.

Use `invocra --demo` without a GitLab account. Select a failed job and press `Enter` to open its log.
Press `/` to find an error. In the pipeline pane, press `R` to simulate a retry.
The demo shows a status message. It leaves the sample data intact and sends no requests to GitLab.

## Features

- Watch a different branch in each project. Invocra remembers your choice between sessions.
- Open a tag with `T` and `Enter`. Press `C` to see which pipeline triggered the deployment.
- Follow a running job, search its log or download its artifacts.
- Start manual jobs, retry failures and cancel active pipelines after you review the action.
- Inspect merge requests, review the commit and approve or merge the change.
- Browse environments, deployments and masked CI/CD variables.
- Connect an agent to the [local MCP server](#local-mcp-server) for read-only access by default.

## Installation

Choose one method. After installation, run `invocra --version` to see which copy your shell uses.

### Homebrew (macOS and Linux)

```bash
brew install dsszs3333/tap/invocra
invocra --version
```

The [Homebrew tap](https://github.com/dsszs3333/homebrew-tap) builds Invocra from source.
Homebrew installs Rust for the build. Installation can take several minutes.

If you already use the tap, update your installation.

```bash
brew update
brew upgrade dsszs3333/tap/invocra
```

### Linux x86_64 release

Use the [Linux archive](https://github.com/dsszs3333/invocra/releases/tag/v0.5.0) on x86_64 with glibc 2.39 or later.
On other systems, use Homebrew or build from source.

Download the archive and its checksum. If the checksum fails, stop before extraction.

```bash
mkdir -p invocra-download
cd invocra-download
curl -fLO https://github.com/dsszs3333/invocra/releases/download/v0.5.0/invocra-v0.5.0-x86_64-unknown-linux-gnu.tar.gz
curl -fLO https://github.com/dsszs3333/invocra/releases/download/v0.5.0/SHA256SUMS
sha256sum --check SHA256SUMS &&
tar -xzf invocra-v0.5.0-x86_64-unknown-linux-gnu.tar.gz &&
install -Dm755 invocra "$HOME/.local/bin/invocra"
"$HOME/.local/bin/invocra" --version
```

Add `~/.local/bin` to your `PATH`.

### crates.io (Rust 1.88 or newer)

```bash
cargo install invocra --locked
invocra --version
```

### From a pinned Git tag (Rust 1.88 or newer)

```bash
cargo install --git https://github.com/dsszs3333/invocra.git --tag v0.5.0 --locked invocra
invocra --version
```

For a local checkout, see [Building from source](#building-from-source).

## Quick start

1. Run `invocra` to open the setup wizard.
2. Enter the GitLab instance URL.
3. Enter a personal access token. Use `read_api` for viewing or `api` for write actions.
4. Select groups and projects. Press `Tab` to switch lists or `/` to filter.
5. In the dashboard, select a project. Press `Enter` to inspect its pipeline.

The dashboard follows the default branch. In the branches pane, press `Enter` to pin another branch.
Press `u` to return to the default branch. To add an instance, press `a`.

To replace a token, select the instance with `[` or `]` and press `Shift+A`.
Check the URL, paste the token and press Enter. Press Esc to cancel.
Invocra checks the token with GitLab before saving it in the system keyring.
The active tab uses the new token immediately. Your projects and groups stay unchanged.
Restart any running MCP server to load the new token.

If you enter a saved URL through `a`, Invocra opens the same token screen.
A trailing slash does not create another instance.

| Task | Command |
|---|---|
| Open the setup wizard again | `invocra setup` |
| Save a token for one instance | `invocra auth login --url https://gitlab.example` |
| Select projects | `invocra config discover` |
| Find the configuration file | `invocra config path` |
| Test the configuration, token and API access | `invocra doctor` |

Invocra stores a separate token for each instance in macOS Keychain, Windows Credential Manager or the Linux kernel keyring.
On Linux, tokens expire on reboot and can expire at the end of a session.
If a token expires, run `invocra auth login` again. Your project list stays intact.

**Warning**
`INVOCRA_GITLAB_TOKEN` supplies the same token to every configured instance.
If the instances need different credentials, use the keyring.
On a server without a keyring, supply the variable through your secret manager.

## Connection settings

Select an instance with `[` or `]` and press `Shift+A`. Leave the token blank to keep it
when you change the connection. Press `Tab`, then use the left and right arrows to select a mode.
The same controls are available on the token screen during setup.

| Mode | Setting under `[[instance]]` | Behavior |
|---|---|---|
| Environment | Omit `proxy` | Use the proxy settings from the environment, including `NO_PROXY`. |
| Direct | `proxy = "direct"` | Ignore proxy settings. Use the network available to your computer. |
| Proxy | `proxy = "socks5://127.0.0.1:1080"` | Use the specified HTTP, HTTPS or SOCKS5 proxy. |

In Proxy mode, type or paste the URL. Press `Tab` to review it. Press `Enter` to test
the connection to GitLab. If the check fails, correct the settings or press `Esc` to cancel.
Invocra keeps your previous settings until the check succeeds.

Each instance uses its own route for API calls, logs and artifacts. Switching tabs does
not change your environment. Restart running MCP servers to load the new settings.
Invocra stores proxy URLs in `projects.toml`. Avoid embedding passwords in the URL.

If GitLab requires a VPN, connect to the VPN first. For an existing SSH tunnel,
select Proxy and enter the local SOCKS5 address. Use `socks5h://127.0.0.1:1080`
if the tunnel must resolve the GitLab hostname. Check the tunnel and port if the
connection fails. Invocra does not start a VPN or SSH tunnel.

## Configuration

Edit `~/.config/invocra/projects.toml` and restart Invocra. Put each project or group under its GitLab instance.

```toml
[[instance]]
url = "https://gitlab.com"

# All projects in a group (by path or numeric id).
[[instance.group]]
path = "my-org/backend"
include_subgroups = true

[[instance.group]]
id = 12345

# Individual projects.
[[instance.project]]
name = "other-org/tool"
id = 67890

# Press [ or ] to switch instances.
[[instance]]
url = "https://git.corp"

[[instance.project]]
name = "team/infra"
id = 42

# Global settings (optional).
[settings]
# Notify me when a watched pipeline finishes.
notifications = true
```

Invocra refreshes group membership on each dashboard refresh.
If a project also has its own entry, Invocra shows it once and uses the name from that entry.
The legacy format with `gitlab_url` and top-level projects or groups still works for one instance.
If you used a single global keyring entry, save the token again for each instance.

### Request limits and manual refresh

Invocra starts with automatic refresh and a limit of 80 requests per minute per instance.
The dashboard shows the active values and their source.
Add the fields to your existing tables. Use only one `[settings]` table.

```toml
[settings]
requests_per_minute = 80
auto_refresh = true

[[instance]]
url = "https://git.example.com"
requests_per_minute = 100
# Add this instance's [[instance.project]] / [[instance.group]] blocks here.

[[instance]]
url = "https://git.internal.example.com"
requests_per_minute = "unlimited"
auto_refresh = false
# Add this instance's projects / groups here.
```

An instance can override either value. Use a positive integer or `"unlimited"` for `requests_per_minute`.
The value `0` is invalid. GitLab limits still apply.

For manual refresh, set `auto_refresh = false`. This stops periodic polling, automatic detail updates and log follow.
Press `r` to refresh the dashboard. With the log in focus, `r` refreshes only that log.
Startup, explicit actions and panel requests still contact GitLab.

<details>
<summary>How Invocra schedules requests and handles HTTP 429</summary>

Each process has a separate budget for each instance. Logs, actions, artifacts and list pages share this budget.
Other clients can use the same GitLab quota. Leave room for them in your local limit.

Interactive requests take priority. During automatic refresh, the open pipeline gets up to two requests before another waiting project gets one.
This also applies to historical, downstream and merge request pipelines. Navigation changes the polling order and preserves manual actions.

After a selection stays still for 300 ms, Invocra loads its details at automatic priority.
If the details are less than three seconds old, Invocra uses them again.
A new selection cancels the queued request. The footer shows the age of the selected project snapshot in this session.

Hidden projects keep polling the latest status. Invocra refreshes hidden details every 30 seconds or immediately after a pipeline or status change.
An open log in follow mode updates every 3 to 15 seconds, subject to the budget.
Manual refresh, actions and the `g` scan request full details.

A dashboard refresh loads two projects at a time with a local limit or eight without one.
Each project appears as its data arrives. Active pipelines can resume polling before the refresh finishes.
Automatic refresh reuses project metadata. An explicit dashboard refresh retrieves it again.

After HTTP 429, Invocra pauses requests to that instance for up to 24 hours.
It uses `Retry-After` or increases the wait between attempts. A successful response clears the warning.
Invocra retries a GET request once. It never retries a write automatically.
Restarting Invocra clears the local pause.

With valid `RateLimit-Remaining` and `RateLimit-Reset` headers, Invocra spreads polling across the remaining time.
It reserves 10% of the first remaining quota in each window for manual requests, with a minimum of one request.
Manual requests still obey local limits, exhausted quotas and pauses.

Invocra counts requests in progress. Within a window, later responses can only reduce the remaining estimate.
A later reset time starts a new window. Old responses cannot extend the wait.
If available, the GitLab `Date` header supplies the time for resets and HTTP dates.
Invalid headers, reset windows over 24 hours and CDN redirects leave the estimate unchanged.
Without an estimate, the local limit and HTTP 429 handling still apply.

</details>

## Hotkeys

| Key | Action |
|---|---|
| `tab`, `1`–`5` | cycle / select pane |
| `h`/`←`, `l`/`→` | focus projects / log |
| `+` / `_` | expand the focused pane to full screen / collapse |
| `j`/`k`, `↓`/`↑` | Move the cursor through projects or jobs |
| `enter` | Open the pipeline pane or the selected job log |
| `x` | action menu for the job/pipeline under the cursor |
| `/` | filter projects (`esc` to clear) |
| `r` | Refresh the dashboard and reset the MR list. In the log pane, refresh the log |
| `g` | find projects with running pipelines (outside log focus) |
| `u` | unpin the selected branch |
| `P` | pipeline history (latest 20) |
| `I` | Create an issue from the selected project, job or open log |
| `B` | Show build jobs for the tag commit on the default branch |
| `C` | pipeline chain with project names, pipeline numbers and statuses |
| `5`, then `m` | MR panel / cycle project, created, assigned scopes (latest 50) |
| `N` | run a pipeline on the selected ref |
| `e` | environments and deployments |
| `T` | Open tags. Press `Enter` for the pipeline, `i` for details or `n` for a new tag |
| `o` | open the selected item in the browser |
| `[` / `]` | switch the GitLab instance tab |
| `a` | add a new instance (wizard) |
| `A` | Edit the active token or press `Tab` to change the connection |
| `R` | Retry the pipeline in Projects or the job in Pipeline |
| `c` | cancel a running pipeline |
| `p` | play a manual job |
| `L` | log of the selected job (`f` follow, `g`/`G` top/bottom, `PgUp`/`PgDn`) |
| `v` | CI/CD variables (`s` reveals the selected value) |
| `?` | help |
| `q` | quit |

In the tag list, `Enter` opens the latest pipeline for the current commit.
If the tag moved and only an older pipeline exists, the list stays open.
Press `Esc` in the tag pipeline to return to the branch you were watching.

Press `B` to check the latest default branch pipeline for the same SHA. Invocra uses
the build and deploy job names in `[[instance.release]]`. Without build rules, the
window lists candidates and marks the result as unknown. Press `r` in the panel to refresh.

Before you start a job, check the project, environment, ref, SHA and pipeline number.
If the build is missing, incomplete or unsuccessful, press `y` to confirm deployment.
The same applies to manual tag jobs without a deploy rule. In both cases, `Enter`
has no effect. If the tag or job changes, reopen the tag with `T` and review it again.

Press `x` to see the available actions and why some are unavailable.
A spinner marks an action in progress. Review changes to pipelines, jobs and merge requests before you approve them.
Use the tag form to create a tag. Use the job menu to save artifacts to Downloads.

By default, Invocra sounds a bell and sends a desktop notification after a watched pipeline finishes.
To disable both, set `notifications = false` under `[settings]`.

### Creating an issue

Press `I` in Projects for a blank form. In Pipeline or Log, select a job and press `I`.
Invocra fills in the job name, pipeline and job links, ref and commit SHA when available.
The log stays out of the draft.

Use Tab and Shift+Tab to move between fields. Enter adds a line in the description.
For labels and assignees, type a name or username and press Enter to search.
Use ↑ and ↓ to select a result, Enter to toggle it and Esc to return to the form.
Press Space to toggle confidentiality. Issues start with normal project visibility.

Press F2 to review the full draft. Scroll with ↑ and ↓. Press Esc to edit or `y` to create the issue.
Esc in the editor discards the draft. GitLab can execute quick actions such as `/close` in the text.

### Following a pipeline across projects

Suppose a build in one project triggers a deployment in another.
Press `Enter` on the trigger job to open the deployment.
In the pipeline pane, press `Esc` to return to the build.
If the trigger still exists, Invocra selects it again.

Press `C` to open the chain. The triangle marks the current run.
Select a row with `j`, `k` or the arrow keys. Press `Enter` or double-click to open it.
Press `Esc` to close the window.

The deployment stays in the chain until you follow another trigger.
Invocra keeps the path in memory for each project and leaves your branch selection intact.

If you open a deployment directly, press `C` to find its parents.
Invocra shows the known path immediately. It uses GitLab GraphQL and REST to find up to 64 runs.
If GitLab denies access to a parent, the search stops. Without GraphQL, you can still follow the known path.

## Local MCP server

The local Model Context Protocol (MCP) server gives an agent read-only access to the projects and groups in your configuration.
After setup, connect your MCP client over standard input and output.
For clients that use `mcpServers`, add this entry.

```json
{
  "mcpServers": {
    "invocra": { "command": "invocra", "args": ["mcp"] }
  }
}
```

If the client uses a different `PATH`, specify the full path to Invocra.
The server uses the same tokens, proxies and request limits as the dashboard.
Each process has its own request budget. Restart the server after configuration changes.

Use a dedicated read-only GitLab token. Treat responses as untrusted data.
Logs can contain secrets. Your client can send them to a model provider.

Start with `list_instances`. Pass an exact instance URL to `list_projects`.
Invocra reads credentials on the first request to each instance.
For startup diagnostics, use `invocra mcp --timings`. Timing data goes to standard error.

- `list_pipelines` accepts optional `ref`, `sha` and `limit`.
- For a specific run, pass `instance`, `project_id` and exactly one of
  `pipeline_id` (REST `id`) or `pipeline_iid` (project-local number, resolved
  through GitLab GraphQL). This applies to reads and approval requests.
- `get_pipeline` returns jobs and in-scope downstream bridges.
  `get_pipeline_chain` returns runs in trigger order through the requested run.
  Check `notice` for a partial lookup. The server stops before fetching a parent
  pipeline outside the configured projects.
- `wait_pipeline` polls every two seconds until completion, manual intervention
  or timeout (`timeout_seconds` 1–300, default 30). Check `reason`, `pipeline`
  and `manual_jobs`. A skipped pipeline with manual jobs returns `manual`.
  Successful runs return `completed` and include optional manual jobs.
  On timeout the last observed pipeline can be null.
- `create_tag` uses the [write policy](#requesting-an-action) to create a new `tag`. Specify either `branch` or a full commit `sha`.
  Include `message` for an annotated tag. Omit it for a lightweight tag.
  Invocra checks the branch again before sending. If the branch moved or the tag exists, it stops.
  GitLab receives the reviewed commit SHA. A tag can start a pipeline or deployment.
- `list_tags` accepts `search`, `limit` (1–100, default 20) and `page` (default 1).
  Follow `next_page` until null. `get_tag_pipeline` checks the current tag commit.
- `get_job_log` removes ANSI escapes and GitLab Runner section markers while
  retaining command output. It returns the last 8192 bytes by default,
  up to 65536 with `max_bytes`.

### GitLab issues over MCP

Use the configured instance and project ID for each call.

- `list_issues` searches titles and descriptions. Pass `search`, `page` (starts at 1) and `limit` (1–100, default 20).
  Use `next_page` to continue.
- `get_issue` takes the project number as `issue_iid`. Set `comments_page` to 1 for the latest 20 comments.
  Follow `next_comments_page` for older comments.
- `create_issue` requires a title. Optional fields are `description`, `labels`, `assignees` and `confidential` (default false).
  Use arrays of exact label names and project member usernames. Some GitLab plans allow only one assignee.
- `add_issue_comment` takes `issue_iid` and `body`.

Both changes follow the [write policy](#requesting-an-action). Review the full text, including any GitLab quick actions.
Invocra checks labels and assignees again before sending. If the result is uncertain, check GitLab before retrying.

### Agent skill

The [Invocra skill](skills/invocra/SKILL.md) helps an agent diagnose CI failures, assess releases and request jobs through MCP.
Connect the MCP server first. The skill does not change server permissions.

From your project directory, install the skill with the Skills CLI.

```bash
npx skills add dsszs3333/invocra --skill invocra
```

For a user-wide installation, add `--global`. In Codex, try this request with your project and tag.

> Use $invocra to see whether acme/deploy v2.4.0 is ready for production.
> Show the build results and any manual jobs. Do not start a job.

### Checking a release

![An MCP client checks two builds and requests deploy_prod. The operator reviews the job and types yes in a separate terminal.](assets/mcp-approval.gif)

The top pane summarizes responses from Invocra on a mock GitLab server.
The terminal below shows `invocra approve`. The job enters the queue only after the operator types `yes`.

Run `invocra release detect` in a terminal to preview a rule.
Select a configured instance and project, or specify both on the command line.

```sh
invocra release detect --url https://gitlab.example --project-id 12345
```

Invocra compares up to five recent tag pipelines with the current tag SHAs.
It uses job names and stages to find build jobs common to the corresponding default branch runs.
For deployments, it prefers job names with a `prod` or `production` component.
It looks for the same tag job ID and SHA in the latest 100 deployments.
If several deploy jobs or environments match, detection stops.

Review the names. Type `yes` to save the rule. A non-interactive run only prints the preview.
Restart the MCP server after you save.

You can also add a rule under the instance in `projects.toml`.
Use the project ID even for a project from a group.

```toml
[[instance.release]]
project_id = 12345
build_jobs = ["app_prod", "web_prod"]
deploy_job = "deploy_prod"
environment = "prod"
```

Pass `instance`, `project_id` and `tag` to `get_release_status`.
Invocra finds the latest pipeline for the same SHA on the default branch.
To use another branch, pass `build_branch`.

| Result | Meaning |
|---|---|
| `build.status` | All named jobs must succeed for the build to pass. |
| `deploy.status` | The tag job determines the status. A skipped pipeline can still have a `manual` deploy job. |
| `manual_jobs` | All available manual jobs in the tag pipeline. |
| `deployment` | A GitLab deployment with the same job ID, SHA and configured environment. |
| `deployment_error` | The lookup failed or exceeded ten pages of 100 records. |

Rules grant no project access. Without job names, Invocra returns `unknown` and lists candidates.
For example, a successful `app_prod` build in `prod` cannot mark `deploy_prod` as successful.

### Requesting an action

Give the agent access only to the MCP tools.
An agent with shell access under your account can open a terminal, change files or use your credentials.
Keep production access controls in GitLab.

| Server command | Write policy |
|---|---|
| `invocra mcp` | Read-only, even if the project has rules. |
| `invocra mcp --allow-write` | Immediate for actions that match a project rule. All others require approval. |
| `invocra mcp --yolo` | All supported writes execute immediately. This overrides project rules and `--allow-write`. |

**YOLO can deploy to production.** It also sends GitLab quick actions in descriptions and comments.
All modes respect the configured projects, group membership and token permissions.

For selective automation, use `--allow-write` and add a rule under the correct instance in `projects.toml`.
Use one rule per project ID, including projects from groups. Restart MCP after edits.

```toml
[[instance.mcp]]
project_id = 12345
auto_approve = ["create_issue", "add_issue_comment", "retry_job", "create_tag"]
job_names = ["build", "test"]
tag_patterns = ["rc-*", "canary"]
```

The example permits issue creation, comments, retries of two jobs and tags named `canary` or starting with `rc-`.
Lines that start with a slash in a description or comment still require approval under project rules.
`job_names` matches exact names for `play_job` and `retry_job`. `tag_patterns` accepts exact names or a trailing `*`.
An omitted filter allows all names for a listed action. An empty array matches none.
`retry_pipeline` retries the whole pipeline regardless of job filters. A tag can trigger a deployment.

An immediate call returns `status: executed` with `mode` and `result`. Check the resulting state before reporting completion.
Invocra logs each automatic attempt and outcome in `mcp-actions.jsonl` next to `projects.toml`.
If the first log entry fails, Invocra stops before the write. If `audit_complete` is false, check GitLab before retrying.

For a response with `status: pending_approval`, follow these steps.

1. Keep the server running.
2. Review the request within five minutes.
3. Review the returned `human_command`. It includes the full path to the running binary.
4. Run that command in a separate trusted terminal with the same account, configuration and credentials.
5. Review the instance, project and action. Check the CI target or the full issue or comment text.
6. To approve the action once, type `yes`. Any other answer cancels the request.
7. Refresh the pipeline, tag or issue to see the result.

Invocra checks access and the target again before it sends the action to GitLab.
A pending request makes no change in GitLab.

## Token permissions

| Task | Required access |
|---|---|
| View issues, comments, pipelines, jobs and logs | `read_api` and project access |
| Create issues or comments, control jobs, create tags, approve or merge changes | `api` and permission for the action |
| View CI/CD variables | Maintainer role. Press `s` to reveal a masked value. |

Use a short expiration period. For one project, consider a project access token.
If a token leaks, revoke it in GitLab.

Invocra uses the system trust store for HTTPS. For a private GitLab instance, install its CA certificate there.
On Linux, install the system CA bundle, usually `ca-certificates`.
Invocra checks certificates and hostnames. Artifact downloads can follow HTTPS redirects without forwarding the token to another host.
See [Security](SECURITY.md).

## Building from source

Use Rust 1.88 or later. From the repository root, build and test the workspace.

```bash
cargo build --release --locked
./target/release/invocra --help
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

To install the local build, run `cargo install --path crates/app --locked`.

## Cache and architecture

Invocra stores dashboard snapshots and pinned branches separately for each GitLab URL.
It ignores surrounding spaces and trailing slashes. It checks the URL inside each cache file.
Changing the tab order keeps the same cache.

Older `dashboard-cache.json` files and caches with shortened names cannot reliably identify the server.
Invocra leaves them untouched and creates a fresh cache on refresh.
Before you restore old pins manually, identify the correct server.

Offline, you can read the last snapshot. Logs, variables, branch lists, merge requests and actions require GitLab access.
See [Architecture](ARCHITECTURE.md) for the five Rust crates and their responsibilities.

## Terminal artwork

Press `4` and then `+` to expand the empty log pane.
The [85 × 13 drawing](crates/tui/src/render/invocra.txt) also appears above the setup form.
Smaller panes show the 28 × 4 wordmark or a plain title.
Invocra uses the terminal colors and font. The wordmark requires Unicode Braille glyphs.

![Invocra with a pentacle and three candles](assets/invocra-ritual.png)

## Credits

Built with the help of AI.

The README banner and TUI wordmark use [Terminal Gothic](https://littlebitspace.com/resources/#TerminalGothic)
by [littlebitspace](https://littlebitspace.com/). The TUI adapts its bitmap glyphs into Unicode Braille cells.

## Trademarks

Invocra is an independent project and is not affiliated with, endorsed, sponsored,
or approved by GitLab Inc. GITLAB is a trademark of GitLab Inc. in the United States
and other countries and regions.
