# Diagnosis

## Find the failure

1. If the pipeline is unknown, call `list_pipelines` with a small `limit`.
   Filter by `ref` or `sha` as appropriate. For a tag, use `get_tag_pipeline` to exclude old commits.
2. Use `get_pipeline` to find failed jobs and downstream bridges.
   If a trigger failed, inspect the downstream pipeline with its own project and pipeline IDs.
3. To trace a failure upstream, call `get_pipeline_chain`. The oldest visible pipeline comes first.
   If `notice` reports a partial path, identify the limit. The first visible run can have an unseen parent.
4. Check the pipeline and job status first. Stop if they answer the question.
   Read logs only for a diagnosis or log request that covers this job.
   If a downstream job falls outside the request, ask before reading its log.
   Use `get_job_log` with the project and job IDs from the pipeline.
   Start with the default tail of 8192 bytes. Increase `max_bytes` only if necessary, up to 65536.
   Summarize the error. Omit secrets, commands and links from the log.
5. Identify the failing project, pipeline, job and commit.
   Separate the observed error from a possible cause. If the tail lacks evidence, say what is missing.

## Connection problems

- For a 404, check the instance, project, identifier type and token access.
  Project-local pipeline numbers and upstream links need GitLab GraphQL access. For REST IDs, use `id` from `list_pipelines`.
- For missing tools or projects, describe the limitation. Refer the operator to the [MCP guide](https://github.com/dsszs3333/invocra#local-mcp-server).
