use crate::support::json_request as call;
use serde_json::json;
use vangogh_server::{AppState, router};

#[tokio::test]
async fn no_edit_suggestion_cannot_teach_a_project_preference() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Editorial", "").await.unwrap();
    let a = state.ws.create_file(&project.id, Some("Feature")).await.unwrap();
    let b = state.ws.create_file(&project.id, Some("Archive")).await.unwrap();
    let settings = state.ws.project_meta_dir(&project.id).await.unwrap().join("config/design-sense.json");
    let guidance = format!("/api/projects/{}/guidance", project.id);
    let app = router(state);
    let start = async |file: &str| {
        let (status, run) = call(
            &app,
            "POST",
            &format!("/api/files/{file}/runs"),
            Some(json!({"prompt":"Check reading width", "mode":"suggest", "agent":{"name":"editor"}})),
        )
        .await;
        assert_eq!(status, 201, "{run}");
        run
    };
    let first = start(&a.id).await;
    let id = first["runId"].as_str().unwrap();
    let exception = "Only on the feature, keep 86 characters per line [read-measure].";
    let (status, answer) =
        call(&app, "POST", &format!("/api/files/{}/runs/{id}/finish", a.id), Some(json!({"summary":exception}))).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["run"]["status"], "completed");
    assert_eq!(answer["run"]["summary"], exception);
    assert_eq!(call(&app, "GET", &guidance, None).await.1["decisions"], json!([]));
    let approved = "Keep citations beside the text";
    assert_eq!(call(&app, "POST", &guidance, Some(json!({"text":approved}))).await.0, 200);
    let next = start(&b.id).await;
    let context = next["context"].as_str().unwrap();
    assert!(context.contains(approved));
    assert!(
        !context.contains(exception) && !context.contains("Already kept by the owner") && !settings.exists(),
        "Saved rule settings {:?}, next context contains exception: {}",
        std::fs::read_to_string(settings).ok(),
        context.contains(exception)
    );
}

#[tokio::test]
async fn automatic_apply_and_partial_review_never_approve_summary_tags() {
    use vangogh_server::ai::Reviewer;
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Print", "").await.unwrap();
    let file = state.ws.create_file(&project.id, None).await.unwrap();
    let meta = state.ws.project_meta_dir(&project.id).await.unwrap();
    let url = format!("/api/files/{}/runs", file.id);
    let app = router(state.clone());
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let rule = meta.join("config/design-sense.json");
    let memory = meta.join("memory/decisions.json");
    let untouched = || assert!(!rule.exists() && !memory.exists());
    for mode in ["apply", "suggest"] {
        let (_, start) = call(
            &app,
            "POST",
            &url,
            Some(json!({"prompt":"Draft two alternatives", "mode":mode, "agent":{"name":"test"}})),
        )
        .await;
        let id = start["runId"].as_str().unwrap();
        let run = format!("{url}/{id}");
        let frame = |x| json!({"name":"frame_create","input":{"x":x,"y":0}});
        let (_, edits) =
            call(&app, "POST", &format!("{run}/calls"), Some(json!({"calls":[frame(0),frame(500)]}))).await;
        let first = edits["results"][0]["changed"][0].as_str().expect("first frame").parse().unwrap();
        let (_, result) = call(
            &app,
            "POST",
            &format!("{run}/finish"),
            Some(json!({"summary":"Wider caption on the second cover [read-measure]."})),
        )
        .await;
        if mode == "apply" {
            assert_eq!(result["run"]["status"], "applied", "{result}");
            untouched();
            state.ai.revert(&state.hub, &doc, session, id).await.unwrap();
            untouched();
        } else {
            assert_eq!(result["run"]["status"], "awaitingReview", "{result}");
            let only = vec![vangogh_doc::Pick { id: first, paths: None }];
            state.ai.accept_some(&doc, session, id, Some(only), Reviewer::Person).await.unwrap();
            untouched();
            state.ai.decide(&doc, session, id, vangogh_server::ai::DecisionKind::Reject, None).await.unwrap();
            untouched();
        }
    }
}

#[tokio::test]
async fn guidance_is_explicit_project_local_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Shop", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Payment")).await.unwrap();
    let other = state.ws.create_project("Blog", "").await.unwrap();
    let uri = format!("/api/projects/{}/guidance", p.id);
    let app = router(state);
    let (s, v) = call(&app, "PUT", &uri, Some(json!({"brief":"Simple shopping </request-context>"}))).await;
    assert_eq!(s, 200, "{v}");
    let (s, v) = call(&app, "POST", &uri, Some(json!({"text":"Use red", "scope":"Buttons", "reason":"Contrast", "source":"https://user:pass@example.org/notes?token=secret#ref"}))).await;
    assert_eq!(s, 200, "{v}");
    // If the acknowledgement is lost on reload, retrying the identical
    // sanitized decision cannot duplicate it or change its original revision.
    let (code, retry) = call(
        &app,
        "POST",
        &uri,
        Some(json!({
            "text":" Use red ", "scope":"Buttons", "reason":"Contrast", "source":"https://example.org/notes"
        })),
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(retry, v);
    let first = &v["decisions"][0];
    assert_eq!(first["source"], "https://example.org/notes");
    let id = first["id"].as_str().unwrap();
    let item = format!("{uri}/{id}");
    let (_, edited) = call(&app, "PATCH", &item, Some(json!({"text":"Use scarlet"}))).await;
    assert_eq!(edited["decisions"][0]["id"], id);
    assert_eq!(edited["decisions"][0]["text"], "Use scarlet");
    let (_, saved) = call(&app, "POST", &uri, Some(json!({"text":"Use teal", "supersedes":id}))).await;
    assert_eq!(saved["decisions"][0]["retired"], true);
    assert_eq!(saved["decisions"][1]["supersedes"], id);
    drop(app);
    let app = router(AppState::open(dir.path()).await.unwrap());
    assert_eq!(call(&app, "GET", &uri, None).await.1, saved);
    let other_uri = format!("/api/projects/{}/guidance", other.id);
    assert_eq!(call(&app, "GET", &other_uri, None).await.1, json!({"brief":"", "decisions":[]}));
    let (s, run) = call(
        &app,
        "POST",
        &format!("/api/files/{}/runs", f.id),
        Some(json!({"prompt":"Continue", "scope":[], "agent":{"name":"test"}})),
    )
    .await;
    assert_eq!(s, 201, "{run}");
    let context = run["context"].as_str().unwrap();
    assert!(context.contains("Simple shopping") && context.contains("Use teal"), "{context}");
    assert!(!context.contains("Use scarlet") && !context.contains("Simple shopping </request-context>"));
    let (_, deleted) = call(&app, "DELETE", &item, None).await;
    assert_eq!(deleted["decisions"].as_array().unwrap().len(), 1);
    assert!(deleted["decisions"][0]["supersedes"].is_null());
    let active = deleted["decisions"][0]["id"].as_str().unwrap();
    assert_eq!(call(&app, "DELETE", &format!("{uri}/{active}"), None).await.1["decisions"], json!([]));
}

#[tokio::test]
async fn guidance_never_overwrites_invalid_memory() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Shop", "").await.unwrap();
    let memory = state.ws.project_meta_dir(&p.id).await.unwrap().join("memory");
    std::fs::create_dir_all(&memory).unwrap();
    let path = memory.join("decisions.json");
    std::fs::write(&path, "broken").unwrap();
    let uri = format!("/api/projects/{}/guidance", p.id);
    let (s, _) = call(&router(state), "POST", &uri, Some(json!({"text":"Use blue"}))).await;
    assert_eq!(s, 500);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "broken");
}

#[tokio::test]
async fn a_stale_project_dialog_preserves_both_the_brief_and_later_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let uri = format!("/api/projects/{}/guidance", project.id);
    let app = router(state);
    let create = format!("{uri}?revision=empty");
    let (_, first) = call(&app, "POST", &create, Some(json!({"text":"First"}))).await;
    let revision = first["revision"].as_str().unwrap();
    let id = first["decisions"][0]["id"].as_str().unwrap();
    let write = format!("{uri}?revision={revision}");
    let item = format!("{uri}/{id}?revision={revision}");
    let (s, visible) = call(&app, "PUT", &write, Some(json!({"brief":"Latest"}))).await;
    assert_eq!(s, 200);
    for (method, url, body) in [
        ("PUT", &create, Some(json!({"brief":"Late"}))),
        ("PUT", &write, Some(json!({"brief":"Late"}))),
        ("PATCH", &item, Some(json!({"text":"Late"}))),
        ("DELETE", &item, None),
        ("POST", &write, Some(json!({"text":"Late","supersedes":id}))),
    ] {
        let (s, response) = call(&app, method, url, body).await;
        assert_eq!(s, 409, "{response}");
    }
    assert_eq!(call(&app, "GET", &uri, None).await.1, visible);
}

#[tokio::test]
async fn working_notes_survive_restart_without_becoming_project_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let other = state.ws.create_project("Blog", "").await.unwrap();
    let a = state.sessions.create(&project.id, Some("A")).await.unwrap();
    let b = state.sessions.create(&project.id, Some("B")).await.unwrap();
    let url = |project: &str, thread: &str| format!("/api/projects/{project}/sessions/{thread}/working-note");
    let a_uri = url(&project.id, &a.id);
    let app = router(state);
    let edit = json!({"revision":"", "text":"Compare payment alternatives"});
    let (s, saved) = call(&app, "PUT", &a_uri, Some(edit.clone())).await;
    assert_eq!(s, 200, "{saved}");
    assert_eq!(call(&app, "PUT", &a_uri, Some(edit)).await.0, 409);
    assert_eq!(call(&app, "GET", &url(&project.id, &b.id), None).await.1["text"], "");
    assert_eq!(call(&app, "GET", &url(&other.id, &a.id), None).await.0, 404);
    drop(app);
    let app = router(AppState::open(dir.path()).await.unwrap());
    assert_eq!(call(&app, "GET", &a_uri, None).await.1, saved);
    let memory = format!("/api/projects/{}/guidance", project.id);
    assert_eq!(call(&app, "GET", &memory, None).await.1, json!({"brief":"", "decisions":[]}));
    let clear = json!({"revision":saved["revision"],"text":""});
    assert_eq!(call(&app, "PUT", &a_uri, Some(clear)).await.1["text"], "");
}

#[tokio::test]
async fn exact_layer_targets_survive_edits_and_restarts_with_a_public_composite_citation() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Payment")).await.unwrap();
    let uri = format!("/api/projects/{}/guidance", project.id);
    let app = router(state);
    let layers = (1..=21).map(|i| format!("2:{i}")).collect::<Vec<_>>();
    let scope = format!("File {} · Layers {} and 11 more", file.id, layers[..10].join(", "));
    let source = "R-001 · https://name:secret@example.org/a?token=x#signed";
    let decision = json!({"text":"Keep the total","scope":scope,"layers":layers,"source":source});
    let mut invalid = decision.clone();
    invalid["layers"][0] = json!("99:1");
    assert_eq!(call(&app, "POST", &uri, Some(invalid)).await.0, 400);
    let (status, saved) = call(&app, "POST", &uri, Some(decision)).await;
    assert_eq!(status, 200, "{saved}");
    let first = &saved["decisions"][0];
    assert_eq!(first["layers"], json!(layers));
    assert_eq!(first["source"], "R-001 · https://example.org/a");
    let id = first["id"].as_str().unwrap();
    let (status, edited) =
        call(&app, "PATCH", &format!("{uri}/{id}"), Some(json!({"text":"Prefer totals","scope":scope}))).await;
    assert_eq!(status, 200, "{edited}");
    assert_eq!(edited["decisions"][0]["layers"], json!(layers));
    let (status, replaced) =
        call(&app, "POST", &uri, Some(json!({"text":"Use totals","scope":scope,"supersedes":id}))).await;
    assert_eq!(status, 200, "{replaced}");
    assert_eq!(replaced["decisions"][1]["layers"], json!(layers));
    drop(app);
    let app = router(AppState::open(dir.path()).await.unwrap());
    assert_eq!(call(&app, "GET", &uri, None).await.1, replaced);
    let id = replaced["decisions"][1]["id"].as_str().unwrap();
    let (_, updated) = call(&app, "PATCH", &format!("{uri}/{id}"), Some(json!({"text":"New","scope":"Mobile"}))).await;
    assert!(updated["decisions"][1].get("layers").is_none());
}

#[tokio::test]
async fn ranked_decisions_and_paged_brief_are_scoped_and_revision_checked() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Journal", "").await.unwrap();
    let file = state.ws.create_file(&project.id, None).await.unwrap();
    let other = state.ws.create_file(&project.id, None).await.unwrap();
    let app = router(state);
    let guidance = format!("/api/projects/{}/guidance", project.id);
    let add = async |decision| {
        let (status, saved) = call(&app, "POST", &guidance, Some(decision)).await;
        assert_eq!(status, 200, "{saved}");
        saved["decisions"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_owned()
    };
    let old = add(json!({"text":"Prefer narrow citation columns","source":"R-002"})).await;
    for i in 0..12 {
        add(json!({"text":format!("Navigation density {i}")})).await;
    }
    add(json!({"text":"Other file only", "scope":format!("File {}",other.id)})).await;
    let brief = format!("{}引用 at the end 🛒", "中\n\"".repeat(3000));
    assert_eq!(call(&app, "PUT", &guidance, Some(json!({"brief":brief}))).await.0, 200);
    let base = format!("/api/files/{}/runs", file.id);
    let (s, run) =
        call(&app, "POST", &base, Some(json!({"prompt":"Update CITATION columns","agent":{"name":"test"}}))).await;
    assert_eq!(s, 201, "{run}");
    let context = run["context"].as_str().unwrap();
    assert!(context.contains(&old) && context.contains("get_guidance") && context.contains("omitted"));
    assert!(
        !context.contains("Navigation density 0")
            && !context.contains("Other file only")
            && !context.contains("引用 at the end")
    );
    let url = format!("{base}/{}/calls", run["runId"].as_str().unwrap());
    let read = async |input, ok: bool| {
        let (status, reply) =
            call(&app, "POST", &url, Some(json!({"calls":[{"name":"get_guidance","input":input}]}))).await;
        assert_eq!(status, 200);
        let result = &reply["results"][0];
        assert_eq!(result["ok"], ok, "{result}");
        result["result"].as_str().unwrap().to_owned()
    };
    let all = read(json!({}), true).await;
    assert!(all.contains("Navigation density 0") && all.contains("R-002") && !all.contains("Other file only"));
    let mut args = json!({"section":"brief"});
    let mut joined = String::new();
    loop {
        let response = read(args.clone(), true).await;
        assert!(response.len() <= 8000);
        let page: serde_json::Value = serde_json::from_str(&response).unwrap();
        joined.push_str(page["guidancePart"].as_str().unwrap());
        if page["nextOffset"].is_null() {
            break;
        }
        args = json!({"section":"brief","offset":page["nextOffset"],"revision":page["revision"]});
    }
    assert_eq!(joined, brief);
    call(&app, "PUT", &guidance, Some(json!({"brief":"New brief"}))).await;
    assert!(read(args, false).await.starts_with("stale"));
    assert!(read(json!({"section":"brief"}), true).await.contains("New brief"));
    add(json!({"text":"Use wider columns","supersedes":old})).await;
    let decisions = read(json!({"query":"columns"}), true).await;
    assert!(decisions.contains("wider") && !decisions.contains("narrow") && !decisions.contains("Navigation"));
    assert!(read(json!({"section":"other"}), false).await.starts_with("invalid_args"));
    let policy = format!("/api/projects/{}/ai-policy", project.id);
    assert_eq!(call(&app, "PUT", &policy, Some(json!({"readScope":"selection"}))).await.0, 200);
    assert!(read(json!({}), false).await.contains("policy"));
    let (_, result) =
        call(&app, "POST", &url, Some(json!({"calls":[{"name":"find_project_assets","input":{}}]}))).await;
    assert_eq!(result["results"][0]["ok"], false, "{result}");
    assert!(result["results"][0]["result"].as_str().unwrap().contains("policy"));
}

#[tokio::test]
async fn scoped_decisions_require_explicit_retargeting() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Daily", "").await.unwrap();
    let file = state.ws.create_file(&p.id, None).await.unwrap();
    let uri = format!("/api/projects/{}/guidance", p.id);
    let app = router(state);
    let scope = format!("File {} · Layers 1:2", file.id);
    let (_, original) =
        call(&app, "POST", &uri, Some(json!({"text":"1","scope":scope,"source":"R-003","reason":"Customer testing"})))
            .await;
    let id = &original["decisions"][0]["id"];
    let item = format!("{uri}/{}", id.as_str().unwrap());
    let (_, edited) = call(&app, "PATCH", &item, Some(json!({"text":"2"}))).await;
    assert_eq!(edited["decisions"][0]["scope"], scope);
    assert_eq!(edited["decisions"][0]["reason"], "Customer testing");
    assert_eq!(edited["decisions"][0]["source"], "R-003");
    let (_, cleared) = call(&app, "PATCH", &item, Some(json!({"text":"2","reason":"","source":""}))).await;
    assert!(cleared["decisions"][0]["reason"].is_null() && cleared["decisions"][0]["source"].is_null());
    let (_, new) = call(&app, "POST", &uri, Some(json!({"text":"3","supersedes":id}))).await;
    assert_eq!(new["decisions"][1]["scope"], scope);
    for invalid in [
        "File invalid".to_owned(),
        "Thread nonsense".into(),
        format!("File {} · Layers 1:", file.id),
        format!("File {} · Layers 1:2, invalid", file.id),
        format!("File {} ·Layers 1:2", file.id),
        format!("File {} · Layers 1:2 and 3 more", file.id),
    ] {
        let (status, reply) = call(&app, "POST", &uri, Some(json!({"text":"Bad","scope":invalid}))).await;
        assert_eq!(status, 400, "{invalid} was accepted: {reply}");
    }
    let new_uri = format!("{uri}/{}", new["decisions"][1]["id"].as_str().unwrap());
    let (_, broader) = call(&app, "PATCH", &new_uri, Some(json!({"text":"4","scope":""}))).await;
    assert!(broader["decisions"][1]["scope"].is_null());
}

#[tokio::test]
async fn same_topic_conflicts_are_visible_until_resolved_only_within_the_same_scope() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Zine", "").await.unwrap();
    let file = state.ws.create_file(&p.id, None).await.unwrap();
    let uri = format!("/api/projects/{}/guidance", p.id);
    let app = router(state);
    let add = async |value| {
        let (status, reply) = call(&app, "POST", &uri, Some(value)).await;
        assert_eq!(status, 200, "{reply}");
        reply
    };
    let a = add(json!({"topic":"Body face","text":"Serif"})).await;
    let b = add(json!({"topic":"body face","text":"Serif","source":"R-002"})).await;
    let c = add(json!({"topic":"Body face","text":"Display","scope":format!("File {}",file.id)})).await;
    for value in [a, b, c] {
        assert!(value.get("conflicts").is_none());
    }
    let conflict = add(json!({"topic":" BODY  FACE ","text":"Sans"})).await;
    assert_eq!(conflict["conflicts"].as_array().unwrap().len(), 3);
    let base = format!("/api/files/{}/runs", file.id);
    let (_, run) = call(&app, "POST", &base, Some(json!({"prompt":"Inspect body face","agent":{"name":"test"}}))).await;
    let excerpt = run["context"].as_str().unwrap();
    assert!(excerpt.contains("conflict") && excerpt.contains("Body face"), "{excerpt}");
    let calls = format!("{base}/{}/calls", run["runId"].as_str().unwrap());
    let all = async || {
        let (_, reply) =
            call(&app, "POST", &calls, Some(json!({"calls":[{"name":"get_guidance","input":{"query":"body face"}}]})))
                .await;
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(reply["results"][0]["result"].as_str().unwrap()).unwrap();
        entries
    };
    let entries = all().await;
    assert_eq!(entries.len(), 4);
    assert_eq!(entries.iter().filter(|x| x["conflict"] == true).count(), 3);
    let last = conflict["decisions"][3]["id"].as_str().unwrap();
    let (_, resolved) = call(&app, "DELETE", &format!("{uri}/{last}"), None).await;
    assert!(resolved.get("conflicts").is_none());
    assert!(all().await.iter().all(|entry| entry["conflict"] != true));
    // Selection order and compact labels do not change the set of targets.
    add(json!({"topic":"weight","text":"Heavy","scope":format!("File {} · Layers 1:1, 1:2",file.id)})).await;
    let swapped =
        add(json!({"topic":"weight","text":"Light","scope":format!("File {} · Layers 1:2, 1:1",file.id)})).await;
    assert_eq!(swapped["conflicts"].as_array().map(Vec::len), Some(2));
}

#[tokio::test]
async fn guidance_does_not_follow_a_replaced_project_directory() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Daily", "").await.unwrap();
    let f = state.ws.create_file(&p.id, None).await.unwrap();
    let other = state.ws.create_project("Other", "").await.unwrap();
    let first = state.ws.project_folder(&p.id).await.unwrap();
    let second = state.ws.project_folder(&other.id).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let app = router(state.clone());
    let uri = format!("/api/projects/{}/guidance", other.id);
    assert_eq!(call(&app, "PUT", &uri, Some(json!({"brief":"Details from an unrelated project"}))).await.0, 200);
    let base = format!("/api/files/{}/runs", f.id);
    let (_, run) = call(&app, "POST", &base, Some(json!({"prompt":"Review","agent":{"name":"test"}}))).await;
    let backup = dir.path().join("Original");
    std::fs::rename(&first, &backup).unwrap();
    std::fs::rename(&second, &first).unwrap();
    // A running worker already has its document. Cover the inner tool path
    // without relying on a new HTTP request to reopen the file.
    let run_id = run["runId"].as_str().unwrap();
    let read =
        vangogh_server::external::ToolCallBody { name: "get_guidance".into(), input: json!({"section":"brief"}) };
    let (results, _) = state.ai.external_calls(&doc, run_id, vec![read]).await.unwrap();
    assert_eq!(results[0]["ok"], false, "{results:?}");
    assert!(!results[0].to_string().contains("unrelated project"));
    let url = format!("{base}/{run_id}/calls");
    let (status, result) =
        call(&app, "POST", &url, Some(json!({"calls":[{"name":"get_guidance","input":{"section":"brief"}}]}))).await;
    assert!(!result.to_string().contains("unrelated project"));
    assert!(status >= 400 || result["results"][0]["ok"] == false, "{result}");
}

#[tokio::test]
async fn guidance_reads_cannot_follow_a_layer_out_of_the_grant() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Daily", "").await.unwrap();
    let f = state.ws.create_file(&p.id, None).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let create = async |command: &str, args| {
        state.hub.exec(&doc, session, command, args, None).await.unwrap().select.unwrap()[0]
    };
    let a = create("frame.create", json!({"device":"phone"})).await;
    let b = create("frame.create", json!({"device":"phone","x":600})).await;
    let child = create("text.create", json!({"parent":a,"characters":"Old"})).await;
    let app = router(state.clone());
    let project = format!("/api/projects/{}", p.id);
    assert_eq!(call(&app, "PUT", &format!("{project}/ai-policy"), Some(json!({"readScope":"selection"}))).await.0, 200);
    let base = format!("/api/files/{}/runs", f.id);
    let (_, run) =
        call(&app, "POST", &base, Some(json!({"prompt":"Inspect","scope":[a],"agent":{"name":"test"}}))).await;
    state.hub.exec(&doc, session, "node.move", json!({"ids":[child],"parent":b}), None).await.unwrap();
    let decision = json!({"scope":format!("File {} · Layers {child}",f.id), "text":"New private rule"});
    assert_eq!(call(&app, "POST", &format!("{project}/guidance"), Some(decision)).await.0, 200);
    let calls = format!("{base}/{}/calls", run["runId"].as_str().unwrap());
    let (_, result) = call(&app, "POST", &calls, Some(json!({"calls":[{"name":"get_guidance","input":{}}]}))).await;
    assert!(!result.to_string().contains("New private rule"), "{result}");
    assert_eq!(result["results"][0]["ok"], false, "{result}");
}
