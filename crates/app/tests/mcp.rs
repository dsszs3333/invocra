#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use httpmock::{Method, MockServer};
use serde_json::{json, Value};

#[test]
fn stdio_enforces_scope_and_only_prepares_writes() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".config/invocra");
    std::fs::create_dir_all(&dir).unwrap();
    let server = MockServer::start();
    let url = server.base_url();
    std::fs::write(dir.join("projects.toml"), format!(r#"
        [[instance]]
        url = "{url}"
        allow_insecure_http = true
        requests_per_minute = "unlimited"
        [[instance.project]]
        id = 1
        name = "test"
        [[instance.release]]
        project_id = 1
        build_jobs = ["app_prod", "web_prod"]
        deploy_job = "deploy_prod"
        environment = "prod"
        [[instance.group]]
        id = 88
    "#)).unwrap();
    mock_release(&server);
    server.mock(|when, then| {
        when.path("/api/v4/projects/1");
        then.json_body(json!({"id":1,"name":"test","path_with_namespace":"demo/test","default_branch":"main"}));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/1/pipelines/2");
        then.json_body(json!({"id":2,"iid":20,"ref":"v1","sha":"abc","status":"skipped"}));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/1/pipelines/2/jobs");
        then.json_body(json!([{"id":3,"name":"deploy_prod","status":"manual"}]));
    });
    let outside = server.mock(|when, then| {
        when.path("/api/v4/projects/9/repository/tags");
        then.json_body(json!([]));
    });
    server.mock(|when, then| {
        when.method(Method::POST).path("/api/graphql");
        then.json_body(json!({"data":{"project":{"pipeline":{
            "id":"gid://gitlab/Ci::Pipeline/2",
            "upstream":{"id":"gid://gitlab/Ci::Pipeline/55",
                "project":{"id":"gid://gitlab/Project/9","fullPath":"private/hidden"}}
        }}}}));
    });
    let parent = server.mock(|when, then| {
        when.path("/api/v4/projects/9/pipelines/55");
        then.status(403);
    });
    let post = server.mock(|when, then| {
        when.method(Method::POST).path_prefix("/api/v4/");
        then.status(403);
    });
    for write in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_invocra"));
        command.arg("mcp").env("HOME", home.path()).env("INVOCRA_GITLAB_TOKEN", "test-token");
        if write {
            command.arg("--allow-write");
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut rpc = |method: &str, params: Value| send(&mut input, &mut output, method, params);
        let init = rpc("initialize", json!({
            "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}
        }));
        assert_eq!(init["result"]["serverInfo"]["name"], "invocra");
        let listed = rpc("tools/list", json!({}));
        let tools = listed["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.iter().any(|t| t["name"] == "play_job"), write);
        if !write {
            check_reads(&url, &mut rpc);
        }
        let denied = rpc("tools/call", json!({"name":"list_tags","arguments":{"instance":url,"project_id":9}}));
        assert_eq!(denied["result"]["isError"], true);
        let chain = rpc("tools/call", json!({"name":"get_pipeline_chain","arguments":{
            "instance":url,"project_id":1,"pipeline_id":2
        }}));
        assert_eq!(chain["result"]["structuredContent"]["runs"][0]["pipeline"]["id"], 2);
        assert!(!chain.to_string().contains("private/hidden"));
        let action = rpc("tools/call", json!({"name":"play_job","arguments":{
            "instance":url,"project_id":1,"pipeline_iid":20,"job_id":3
        }}));
        if write {
            let content = &action["result"]["structuredContent"];
            let bin = std::fs::canonicalize(env!("CARGO_BIN_EXE_invocra")).unwrap();
            let id = content["approval_id"].as_str().unwrap();
            assert_eq!(content["human_command"], format!("'{}' approve {id}", bin.display()));
            assert_eq!(content["target"]["pipeline_id"], 2);
            assert_eq!(action["result"]["structuredContent"]["status"], "pending_approval");
        } else {
            assert!(action.get("error").is_some() || action["result"]["isError"] == true);
        }
        drop(input);
        assert!(child.wait().unwrap().success());
    }
    outside.assert_calls(0);
    parent.assert_calls(0);
    post.assert_calls(0);
}

fn send(input: &mut impl Write, output: &mut impl BufRead, method: &str, params: Value) -> Value {
    let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
    writeln!(input, "{request}").unwrap();
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    if method == "initialize" {
        writeln!(input, r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#).unwrap();
    }
    assert!(!line.contains("test-token"));
    serde_json::from_str::<Value>(&line).unwrap()
}

fn mock_release(server: &MockServer) {
    server.mock(|when, then| {
        when.path("/api/v4/groups/88/projects");
        then.json_body(json!([{"id":4,"name":"other","path_with_namespace":"demo/other"}]));
    });
    for (id, branch) in [(1, "main"), (4, "custom")] {
        server.mock(|when, then| {
            when.path(format!("/api/v4/projects/{id}/repository/tags/v1"));
            then.json_body(json!({"commit":{"id":"abc"}}));
        });
        for (scope, reference, run) in [("tags", "v1", 2), ("branches", branch, 5)] {
            server.mock(|when, then| {
                when.path(format!("/api/v4/projects/{id}/pipelines")).query_param("sha","abc")
                    .query_param("scope",scope).query_param("ref",reference).query_param("per_page","1");
                let sha = if run == 5 && id == 4 { "new" } else { "abc" };
                then.json_body(json!([{"id":run,"ref":reference,"sha":sha,"status":"skipped"}]));
            });
        }
        server.mock(|when, then| {
            when.path(format!("/api/v4/projects/{id}/pipelines/5/jobs"));
            then.json_body(json!([{"id":6,"name":"app_prod","status":"success"},
                {"id":7,"name":"web_prod","status":"success"}]));
        });
    }
    server.mock(|when, then| {
        when.path("/api/v4/projects/4/pipelines").query_param("sha","abc")
            .query_param("ref","custom").query_param("per_page","100");
        then.json_body(json!([
            {"id":9,"ref":"custom","sha":"abc","status":"success"},
            {"id":5,"ref":"custom","sha":"abc","status":"success"}
        ]));
    });
    for id in [9,5] {
        server.mock(|when, then| {
            when.path(format!("/api/v4/projects/4/pipelines/{id}"));
            then.json_body(json!({"id":id,"tag":id==9,"ref":"custom","sha":"abc","status":"success"}));
        });
    }
    server.mock(|when, then| {
        when.path("/api/v4/projects/4/pipelines/2/jobs");
        then.json_body(json!([{"id":8,"name":"deploy_prod","status":"success"}]));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/1/deployments").query_param("environment","prod").query_param("page","1");
        then.header("x-next-page","2").json_body(json!([
            {"id":13,"deployable":{"id":6},"sha":"abc","environment":{"name":"prod"}},
            {"id":12,"deployable":{"id":3},"sha":"old","environment":{"name":"prod"}},
            {"id":11,"deployable":{"id":3},"sha":"abc","environment":{"name":"staging"}}
        ]));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/1/deployments").query_param("page","2");
        then.json_body(json!([{"id":10,"deployable":{"id":3},"sha":"abc",
            "environment":{"name":"prod"},"status":"success"}]));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/1/jobs/3/trace");
        then.body("section_start:123:build\r\x1b[32mtest-token\x1b[0m done\nsection_end:124:build\r\x1b[0K");
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/1/repository/tags").query_param("search","^r+")
            .query_param("page","2").query_param("per_page","1");
        then.header("x-next-page","3").json_body(json!([{"name":"r+2"}]));
    });
    for (id, status) in [(10,"running"),(11,"success"),(12,"manual")] {
        server.mock(|when, then| {
            when.path(format!("/api/v4/projects/1/pipelines/{id}"));
            then.json_body(json!({"id":id,"status":status}));
        });
    }
    for id in [11,12] {
        server.mock(|when, then| {
            when.path(format!("/api/v4/projects/1/pipelines/{id}/jobs"));
            then.json_body(json!([{"id":3,"name":"deploy_prod","status":"manual"}]));
        });
    }
}

fn check_reads(url: &str, rpc: &mut impl FnMut(&str, Value) -> Value) {
    let mut call = |name: &str, mut args: Value| {
        args["instance"] = json!(url);
        if args["project_id"].is_null() {
            args["project_id"] = json!(1);
        }
        rpc("tools/call",json!({"name":name,"arguments":args}))["result"].clone()
    };
    let release = call("get_release_status",json!({"tag":"v1"}));
    let r = &release["structuredContent"];
    assert_eq!(r["build"]["status"], "success", "{release}");
    assert_eq!(r["tag_pipeline"]["status"], "skipped");
    assert_eq!(r["manual_jobs"][0]["id"], 3);
    assert_eq!(r["deploy"]["status"], "manual");
    assert_eq!(r["deployment"]["id"], 10);
    let unknown = call("get_release_status",json!({"tag":"v1","project_id":4,"build_branch":"custom"}));
    let r = &unknown["structuredContent"];
    assert_eq!(r["build"]["status"], "unknown");
    assert_eq!(r["build"]["candidates"][0]["id"], 6);
    assert_eq!(r["deploy"]["status"], "unknown");
    assert_eq!(r["deploy"]["candidates"][0]["id"], 8);
    let wait = call("wait_pipeline",json!({"pipeline_iid":20}));
    assert_eq!(wait["structuredContent"]["manual_jobs"][0]["id"], 3);
    for (id, reason) in [(10,"timeout"), (11,"completed"), (12,"manual")] {
        let w = call("wait_pipeline",json!({"pipeline_id":id,"timeout_seconds":1}));
        assert_eq!(w["structuredContent"]["reason"], reason);
        if id != 10 {
            assert_eq!(w["structuredContent"]["manual_jobs"][0]["id"], 3);
        }
    }
    let missing = call("wait_pipeline",json!({"pipeline_id":999}));
    assert!(missing.to_string().contains("projects/1/pipelines/999"));
    assert!(missing.to_string().contains("pipeline_iid"));
    assert_eq!(call("wait_pipeline",json!({"pipeline_id":2,"pipeline_iid":20}))["isError"], true);
    let page = call("list_tags",json!({"search":"^r+","page":2,"limit":1}));
    assert_eq!(page["structuredContent"]["next_page"], 3);
    assert_eq!(page["structuredContent"]["tags"][0]["name"], "r+2");
    let log = call("get_job_log",json!({"job_id":3}));
    assert_eq!(log["structuredContent"]["tail"], "[REDACTED] done");
}

#[test]
fn detect_previews_group_project_and_ignores_piped_confirmation() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".config/invocra");
    std::fs::create_dir_all(&dir).unwrap();
    let server = MockServer::start();
    let config = format!(r#"
        [[instance]]
        url = "{}"
        allow_insecure_http = true
        requests_per_minute = "unlimited"
        [[instance.group]]
        id = 88
    "#, server.base_url());
    let path = dir.join("projects.toml");
    std::fs::write(&path, &config).unwrap();
    mock_release(&server);
    server.mock(|when, then| {
        when.path("/api/v4/projects/4");
        then.json_body(json!({"id":4,"name":"other","default_branch":"custom"}));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/4/pipelines").query_param("scope","tags")
            .query_param("per_page","5");
        then.json_body(json!([
            {"id":20,"ref":"moved","sha":"old","status":"success"},
            {"id":2,"iid":1231,"ref":"v1","sha":"abc","status":"skipped"}
        ]));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/4/repository/tags/moved");
        then.json_body(json!({"commit":{"id":"new"}}));
    });
    server.mock(|when, then| {
        when.path("/api/v4/projects/4/deployments");
        then.json_body(json!([
            {"id":13,"deployable":{"id":6},"sha":"abc","environment":{"name":"wrong"}},
            {"id":12,"deployable":{"id":8},"sha":"old","environment":{"name":"wrong"}},
            {"id":11,"deployable":{"id":8},"sha":"abc","environment":{"name":"prod"}}
        ]));
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_invocra"))
        .args(["release","detect"]).env("HOME", home.path()).env("INVOCRA_GITLAB_TOKEN","test-token")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    assert!(text.lines().any(|line| line == r#"Analyzing release 1/2  "moved"  "old""#));
    assert!(text.contains(r#"Analyzing release 2/2  "v1"  pipeline #1231"#));
    assert!(!text.contains("pipeline #2"));
    assert!(text.contains("project_id = 4"));
    assert!(text.contains(r#"build_jobs = ["app_prod", "web_prod"]"#));
    assert!(text.contains(r#"deploy_job = "deploy_prod""#));
    assert!(text.contains(r#"environment = "prod""#));
    assert!(!text.contains("wrong"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), config);
}
