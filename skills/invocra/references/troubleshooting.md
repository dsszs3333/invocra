# Diagnosis and setup

## Find the failure

1. If the pipeline is unknown, call `list_pipelines` with a small `limit`.
   Filter by `ref` or `sha` as appropriate. For a tag, use `get_tag_pipeline` to exclude old commits.
2. Use `get_pipeline` to find failed jobs and downstream bridges.
   If a trigger failed, inspect the downstream pipeline with its own project and pipeline IDs.
3. To trace a failure upstream, call `get_pipeline_chain`. The oldest visible pipeline comes first.
   If `notice` reports a partial path, identify the limit. The first visible run can have an unseen parent.
4. Call `get_job_log` with the project and job IDs of the failed job.
   Start with the default tail of 8192 bytes. If the cause is missing, increase `max_bytes` up to 65536.
   Quote only the relevant lines. Remove credentials, tokens and sensitive values.
5. Identify the failing project, pipeline, job and commit. If the job has a safe `web_url`, include the link.
   Separate the observed error from a possible cause. If the tail lacks evidence, say what is missing.

## Connect the client

Use Invocra 0.4.0 or later. The skill does not install the binary or start the MCP server.
For a new installation, the operator can use `invocra setup` and `invocra doctor`.
Configure the client to start `invocra mcp` over standard input and output.
For clients with an `mcpServers` map, use this read-only entry.

```json
{
  "mcpServers": {
    "invocra": { "command": "invocra", "args": ["mcp"] }
  }
}
```

- If the client finds an older binary, set `command` to the full executable path.
- For a slow start, add `--timings` to the arguments. Invocra writes timing data to standard error.
- For a 404, inspect the instance, project, identifier type and token access.
  Project-local pipeline numbers and upstream links need GitLab GraphQL access. For REST IDs, use `id` from `list_pipelines`.
- For missing projects, review the configured groups and projects. Restart the server after changes.
- For write requests, the operator must explicitly enable `invocra mcp --allow-write`.
  Keep the server running during approval. A terminal prompt cannot protect credentials from agents with unrestricted shell access.
