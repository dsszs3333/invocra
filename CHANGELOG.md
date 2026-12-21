# Changelog

## 0.4.0

You can open a release tag, follow its pipeline across projects and return to the branch you were watching.
Invocra also includes a local Model Context Protocol (MCP) server for CI tools and agents.

### In the terminal

- Press `T`, select a tag and press `Enter` to see the latest pipeline for its current commit.
  Press `i` for tag details. If the tag moved, Invocra ignores pipelines for the old commit.
- Press `C` to see the pipeline chain. Select a run to inspect its jobs.
  In the pipeline pane, `Esc` takes you back to the trigger job in the parent project.
  The chain keeps the downstream run available for your next visit.

### Release checks

- Use `invocra release detect` to draft release rules from up to five recent tag pipelines.
  Review the job names and environment before you type `yes` to save.
- Ask `get_release_status` to compare a tag with image builds for the same commit.
  The deploy job on the tag determines the result. A build in the same environment cannot mark the release as deployed.
- A skipped pipeline can still have a manual deploy job. Both `get_release_status` and `wait_pipeline` show available manual jobs, even after success.

### Local MCP server

Start with `invocra mcp` for read-only access to configured projects and groups.
You can search tags, inspect jobs, follow pipeline chains and read logs without GitLab Runner section markers.
Use `pipeline_iid` for the project number or `pipeline_id` for the REST ID.

To let an agent request a job start or retry, add `--allow-write`.
Each action needs separate approval in a terminal within five minutes.
The approval command uses the full path to the running copy of Invocra.

### Upgrade from 0.3.0

Keep your existing configuration. Release rules are optional.
For Homebrew, run `brew update` and then `brew upgrade dsszs3333/tap/invocra`.
For Cargo, run `cargo install invocra --locked`.

[Setup and examples](https://github.com/dsszs3333/invocra/blob/v0.4.0/README.md) · [Changes since 0.3.0](https://github.com/dsszs3333/invocra/compare/v0.3.0...v0.4.0)
