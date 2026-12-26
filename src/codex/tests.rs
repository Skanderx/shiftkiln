use super::*;

#[test]
fn probe_exchanges_only_account_metadata_requests() {
    let mut sent = Vec::new();
    let events = [
        json!({"id":1,"result":{"userAgent":"codex"}}),
        json!({"method":"remoteControl/status/changed","params":{}}),
        json!({"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus"}}),
        json!({"id":2,"result":{"requiresOpenaiAuth":true,"account":{"type":"chatgpt","planType":"plus","email":"hidden@example.com"}}}),
        json!({"id":3,"result":{"ordinaryUsageAllowed":true,"rateLimits":{"primary":{"usedPercent":3}}}}),
    ];
    let readings = account(&mut sent, events.into_iter().map(Ok)).unwrap();
    assert_eq!(
        readings,
        vec![Meter {
            name: "Primary".into(),
            used: 3,
            resets_at: None
        }]
    );
    let calls: Vec<_> = messages(&sent[..], 4096).collect::<Result<_>>().unwrap();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0]["method"], "initialize");
    assert_eq!(calls[1], json!({"method":"initialized"}));
    assert_eq!(calls[2]["method"], "account/read");
    assert_eq!(calls[2]["params"]["refreshToken"], false);
    assert_eq!(calls[3]["method"], "account/rateLimits/read");
}

#[test]
fn fails_closed_before_metering_wrong_auth_or_unrecognized_plans() {
    for invalid in [
        json!({"id":2, "error":{"message":"sensitive"}}),
        json!({"id":2,"result":{"account":null,"requiresOpenaiAuth":true}}),
        json!({"id":2,"result":{"account":{"type":"apiKey"},"requiresOpenaiAuth":true}}),
        json!({"id":2,"result":{"account":{"type":"chatgpt","planType":"plus"},"requiresOpenaiAuth":false}}),
        json!({"id":2,"result":{"account":{"type":"chatgpt","planType":"unknown","email":"sensitive"},"requiresOpenaiAuth":true}}),
        json!({"id":42,"result":{"account":{"type":"chatgpt","planType":"pro"},"requiresOpenaiAuth":true}}),
    ] {
        let mut sent = Vec::new();
        let events = [json!({"id":1, "result":{"userAgent":"codex"}}), invalid];
        let error = account(&mut sent, events.into_iter().map(Ok)).unwrap_err();
        assert!(!format!("{error:#}").contains("sensitive"));
        assert!(!String::from_utf8(sent).unwrap().contains("rateLimits/read"));
    }
}

#[test]
fn rejects_conflicting_startup_and_mid_probe_account_changes() {
    let init = json!({"id":1,"result":{"userAgent":"codex"}});
    let auth = json!({"id":2,"result":{"requiresOpenaiAuth":true,"account":{"type":"chatgpt","planType":"plus"}}});
    let usage = json!({"id":3,"result":{"rateLimits":{"primary":{"usedPercent":10}}}});
    let update =
        json!({"method":"account/updated","params":{"authMode":"chatgpt","planType":"pro"}});
    for events in [
        [init.clone(), update.clone(), auth.clone(), usage.clone()],
        [init, auth, update, usage],
    ] {
        assert!(account(Vec::new(), events.into_iter().map(Ok)).is_err());
    }
}

#[test]
fn checks_both_windows_and_accepts_weekly_only() {
    let weekly = json!({"usedPercent":50,"windowDurationMins":10080,"resetsAt":601});
    let bucket = json!({"limitId":"codex","primary":{"usedPercent":0,"windowDurationMins":300,"resetsAt":201},"secondary":weekly});
    let data = json!({"rateLimits":bucket, "rateLimitsByLimitId":{"codex":bucket,"other":{"primary":{"usedPercent":100}}}});
    let all = meters(&data, "plus", 100).unwrap();
    assert_eq!(
        all,
        [
            Meter {
                name: "5h".into(),
                used: 0,
                resets_at: Some(201)
            },
            Meter {
                name: "7d".into(),
                used: 50,
                resets_at: Some(601)
            },
        ]
    );
    let only = json!({"rateLimits":{"primary":null,"secondary":weekly,"planType":"pro"}});
    assert_eq!(meters(&only, "pro", 100).unwrap(), all[1..]);
}

#[test]
fn no_free_capacity_from_missing_stale_ambiguous_or_invalid_data() {
    let valid = json!({"primary":{"usedPercent":43}});
    for report in [
        json!({}),
        json!({"rateLimits":{"primary":null,"secondary":null}}),
        json!({"rateLimits":{"primary":{"usedPercent":101}}}),
        json!({"rateLimits":{"primary":{"usedPercent":1.2}}}),
        json!({"rateLimits":{"primary":{"usedPercent":9,"resetsAt":10}}}),
        json!({"rateLimits":{"primary":{"usedPercent":2,"resetsAt":1700000000000_i64}}}),
        json!({"rateLimits":{"primary":{"usedPercent":1},"secondary":{"usedPercent":"2"}}}),
        json!({"rateLimits":{"planType":"pro","primary":{"usedPercent":1}}}),
        json!({"rateLimits":{"limitId":"another","primary":{"usedPercent":1}}}),
        json!({"rateLimits":valid, "rateLimitsByLimitId":{"other":valid}}),
        json!({"rateLimits":valid, "rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":50}}}}),
        json!({"rateLimits":valid, "ordinaryUsageAllowed":null}),
        json!({"rateLimits":valid, "ordinaryUsageAllowed":"false"}),
        json!({"rateLimits":valid, "ordinaryUsageAllowed":false}),
    ] {
        assert!(meters(&report, "plus", 10).is_err(), "{report}");
    }
}

#[test]
fn backend_denial_wins_over_low_percentages_and_preserves_reset() {
    for mut report in [
        json!({"ordinaryUsageAllowed":false}),
        json!({"rateLimits":{"rateLimitReachedType":"rate_limit_reached"}}),
        json!({"rateLimits":{"spendControlReached":true}}),
    ] {
        report["rateLimits"]["primary"] = json!({"usedPercent":30, "resetsAt":89});
        let reading = meters(&report, "pro", 15).unwrap();
        assert_eq!(reading[0].used, 30);
        assert_eq!(reading[1].used, 100);
        assert_eq!(reading[1].resets_at, Some(89));
    }
    let full = json!({"rateLimits":{"primary":{"usedPercent":100, "resetsAt":90}}, "ordinaryUsageAllowed":false});
    assert_eq!(meters(&full, "pro", 15).unwrap().len(), 1);
}

fn turn(answer: &str, review: bool) -> Result<Reply> {
    let events = [
        json!({"type":"thread.started","thread_id":"example"}),
        json!({"type":"turn.started"}),
        json!({"type":"item.completed","item":{"type":"agent_message","phase":"commentary","text":"Checking changes"}}),
        json!({"type":"item.completed","item":{"type":"command_execution","aggregated_output":"You’ve hit your usage limit."}}),
        json!({"type":"item.completed","item":{"type":"agent_message","phase":"final_answer","text":answer}}),
        json!({"type":"turn.completed","usage":{"output_tokens":40}}),
    ];
    Ok(result(
        events.into_iter().map(Ok),
        if review {
            Operation::Review
        } else {
            Operation::Implement
        },
    )?
    .reply)
}

#[test]
fn only_completed_structured_review_can_approve() {
    let approve = r#"{"verdict":"approve","summary":"Tests cover the change"}"#;
    let revise = r#"{"verdict":"revise","summary":"Handle empty inputs"}"#;
    assert!(matches!(turn(approve, true), Ok(Reply::Approved(s)) if s == "Tests cover the change"));
    assert!(matches!(turn(revise, true), Ok(Reply::Revise(s)) if s == "Handle empty inputs"));
    assert!(matches!(turn(approve, false), Ok(Reply::Complete(s)) if s == approve));
    for answer in [
        "approved",
        "{}",
        "[]",
        r#"{"verdict":"approve","summary":"  "}"#,
        r#"{"verdict":"approve","summary":"ok","other":true}"#,
        r#"{"verdict":"approve","verdict":"revise","summary":"ok"}"#,
        r#"{"verdict":"approved","summary":"ok"}"#,
    ] {
        assert!(turn(answer, true).is_err(), "{answer}");
    }
    let start = json!({"type":"turn.started"});
    let message = json!({"type":"item.completed","item":{"type":"agent_message","text":approve}});
    let end = json!({"type":"turn.completed"});
    for stream in [
        vec![start.clone(), message.clone()],
        vec![
            start.clone(),
            json!({"type":"item.started","item":{"type":"mcp_tool_call"}}),
            message.clone(),
            end.clone(),
        ],
        vec![
            start.clone(),
            json!({"type":"item.completed","item":{"type":"file_change"}}),
            message.clone(),
            end.clone(),
        ],
        vec![start.clone(), message.clone(), message.clone(), end.clone()],
        vec![
            start.clone(),
            message.clone(),
            end.clone(),
            json!({"type":"error"}),
        ],
        vec![start, end],
    ] {
        assert!(result(stream.into_iter().map(Ok), Operation::Review).is_err());
    }
}

#[test]
fn only_implementation_may_report_edits_and_no_role_may_call_mcp() {
    for stage in ["item.started", "item.updated", "item.completed"] {
        for operation in [Operation::Implement, Operation::Research, Operation::Review] {
            for kind in ["mcp_tool_call", "file_change"] {
                let text = if operation == Operation::Review {
                    r#"{"verdict":"approve","summary":"covered"}"#
                } else {
                    "finished"
                };
                let stream = [
                    json!({"type":"turn.started"}),
                    json!({"type":stage,"item":{"type":kind,"arguments":"private-arguments"}}),
                    json!({"type":"item.completed","item":{"type":"agent_message","text":text}}),
                    json!({"type":"turn.completed"}),
                ];
                let response = result(stream.into_iter().map(Ok), operation);
                if operation == Operation::Implement && kind == "file_change" {
                    assert!(matches!(response.unwrap().reply, Reply::Complete(_)));
                } else {
                    let error = response.unwrap_err().to_string();
                    assert!(!error.contains("private-arguments"));
                    assert!(error.contains(if kind == "file_change" {
                        "file change"
                    } else {
                        "MCP"
                    }));
                }
            }
        }
    }
}

#[test]
fn separate_quota_from_transport_failure_and_model_text() {
    for error in [
        json!({"message":"You've hit your usage limit. Check settings."}),
        json!({"message":"You’ve hit your usage limit for a model. Try again later."}),
        json!({"codexErrorInfo":"usageLimitExceeded"}),
        json!({"code":"usage_limit_reached"}),
    ] {
        let event = json!({"type":"turn.failed", "error":error});
        assert!(matches!(
            result(std::iter::once(Ok(event)), Operation::Implement),
            Ok(Response {
                reply: Reply::Limited,
                ..
            })
        ));
    }
    let error = json!({"type":"error","message":"429 sensitive server details"});
    let err = result(std::iter::once(Ok(error)), Operation::Implement).unwrap_err();
    assert!(!format!("{err:#}").contains("sensitive"));
    assert!(matches!(
        turn("You’ve hit your usage limit.", false),
        Ok(Reply::Complete(_))
    ));
}

#[test]
fn caps_total_output_and_never_echoes_invalid_cli_bytes() {
    let data = b"{}\n{}\n";
    assert_eq!(
        messages(data.as_slice(), 6)
            .collect::<Result<Vec<_>>>()
            .unwrap()
            .len(),
        2
    );
    assert!(
        messages(data.as_slice(), 5)
            .collect::<Result<Vec<_>>>()
            .is_err()
    );
    let err = messages(b"sensitive".as_slice(), 1024)
        .next()
        .unwrap()
        .unwrap_err();
    assert!(!format!("{err:#}").contains("sensitive"));
}

#[test]
fn deadline_covers_a_descendant_holding_a_pipe() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = Command::new("/bin/sh");
    cmd.current_dir(dir.path())
        .args(["-c", "(sleep 0.5 && touch leaked) & wait"]);
    let error = exchange(
        Provider::Codex,
        cmd,
        Instant::now() + Duration::from_millis(150),
        |_, mut stdout| {
            std::io::copy(&mut stdout, &mut std::io::sink())?;
            Ok(())
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("timed out"));
    std::thread::sleep(Duration::from_millis(550));
    assert!(!dir.path().join("leaked").exists());
}

#[test]
fn routing_can_be_ready_after_account_read_but_only_for_the_same_login() {
    let events = [
        json!({"id":1,"result":{"userAgent":"codex"}}),
        json!({"id":2,"result":{"requiresOpenaiAuth":true,"account":{"type":"chatgpt","planType":"plus"},"workspaceRouting":{"chatgptAccountId":"local"}}}),
        json!({"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus","reason":"workspaceRoutingReady"}}),
        json!({"id":3,"result":{"accountId":"local","ordinaryUsageAllowed":true,"rateLimits":{"primary":{"usedPercent":3}}}}),
    ];
    assert!(account(Vec::new(), events.clone().into_iter().map(Ok)).is_ok());
    for (i, key) in [
        (2, "reason"),
        (2, "authMode"),
        (2, "planType"),
        (3, "accountId"),
    ] {
        let mut v = events.clone();
        v[i][if i == 2 { "params" } else { "result" }][key] = json!("other");
        assert!(account(Vec::new(), v.into_iter().map(Ok)).is_err());
    }
}
