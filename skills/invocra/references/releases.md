# Release decisions

For a known tag, call `get_release_status` with `instance`, `project_id` and `tag`.
The default branch supplies the build pipeline. If the user specifies another branch, pass `build_branch`.

If the user only needs a pipeline link, use `get_tag_pipeline`.
A null pipeline means no matching pipeline for the current tag commit.
If the tag name is incomplete, use `list_tags` with `search` and a small `limit`.
If you need more results, pass `next_page` as `page`. Stop at null.

## Interpret the result

- Use the current tag `sha`. Compare full SHAs before you act. You can shorten them in the report.
- Use `build.status` for image builds. Success requires all configured build jobs on the same commit to succeed.
  A successful branch pipeline can omit required jobs.
- Use `deploy.status` for the configured job in the tag pipeline.
  Read `manual_jobs` even for a `skipped` or `success` pipeline.
  A manual job still needs a start request.
- Report `deployment` separately. Invocra matches deployment records by job ID, SHA and environment.
  For example, `app_prod` and `deploy_prod` can share a SHA and environment.
  Success for `app_prod` does not prove that `deploy_prod` succeeded.
  If `deployment_error` is present, state the limitation. A missing record alone proves neither failure nor success.
- For `unknown`, report candidates or missing jobs. Never guess a production target from a name.
  For missing rules, suggest `invocra release detect` in a terminal.
  The operator reviews the proposed names and environment before saving. Restart MCP after configuration changes.

## Before a deployment request

Make sure the user authorized deployment to the intended environment.
If the target environment is unclear, ask the user. Do not infer it from the job name alone.
Repeat `get_release_status` immediately before the request.
Require matching tag and build SHAs, successful required builds and the exact manual deploy job in the tag pipeline.
If evidence is missing, inconsistent or stale, stop and explain the gap.
If the job already started or succeeded, report its status and do not request it again.
Use the tag pipeline ID and deploy job ID for the action procedure in `SKILL.md`.

After approval, inspect the original pipeline and job. If the tag moved, report the change separately.
Do not attribute the original result to the new commit.

## Example report

> The builds for `v2.4.0` passed on `main` at `a83cd17e`. Pipeline #789 shows `skipped`.
> The `deploy_prod` job is available for manual start. No deployment result is available.
