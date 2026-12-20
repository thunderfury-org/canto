mod studio_common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use canto::web::{WebState, create_app};
use serde_json::{Value, json};
use studio_common::{auth_req, json_body, test_settings, test_state};
use tower::ServiceExt;

#[tokio::test]
async fn test_templates_crud_persist_and_schema_validation() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let unauthorized = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/templates")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let (status, listed) = json_body(
        app.clone()
            .oneshot(auth_req("GET", "/api/templates", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]));

    let missing_name = json!({
        "name": "  ",
        "content": { "log": { "level": "warn" } }
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(missing_name.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("name"), "{err}");

    let array_content = json!({
        "name": "坏模板",
        "content": []
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(array_content.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("content"), "{err}");

    let bad_targets = json!({
        "name": "坏策略组",
        "content": {
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                {
                    "type": "selector",
                    "tag": "默认策略",
                    "outbounds": [1, 2]
                }
            ]
        }
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(bad_targets.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        err["error"].as_str().unwrap().contains("outbounds"),
        "{err}"
    );

    let create_body = json!({
        "name": "网关模板",
        "description": "tproxy + tailscale",
        "content": {
            "log": { "level": "warn", "timestamp": true },
            "experimental": { "clash_api": { "external_controller": "127.0.0.1:9090" } },
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "https", "server": "1.1.1.1" }],
                "final": "dns_direct"
            },
            "inbounds": [{ "type": "tproxy", "tag": "tproxy-in", "listen_port": 7893 }],
            "endpoints": [{ "type": "tailscale", "tag": "ts-ep", "auth_key": "" }],
            "policy_groups": [
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] },
                { "type": "direct", "tag": "直连" }
            ],
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|hk)}"] }
            ],
            "rule_sets": [{
                "tag": "cn",
                "type": "remote",
                "format": "binary",
                "url": "https://example.com/{tag}.srs"
            }],
            "route": {
                "final": "默认策略",
                "rules": [
                    { "protocol": "dns", "action": "hijack-dns" },
                    { "rule_set": ["cn"], "outbound": "直连" }
                ]
            }
        }
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["name"], "网关模板");
    assert_eq!(created["description"], "tproxy + tailscale");
    assert_eq!(created["content"]["log"]["level"], "warn");
    assert_eq!(created["content"]["dns"]["final"], "dns_direct");
    assert_eq!(created["content"]["inbounds"][0]["type"], "tproxy");
    assert_eq!(created["content"]["endpoints"][0]["tag"], "ts-ep");
    assert_eq!(created["content"]["route"]["final"], "默认策略");
    assert_eq!(created["content"]["rule_sets"][0]["tag"], "cn");
    assert_eq!(
        created["content"]["node_groups"][0]["outbounds"][0],
        "{(?i)(港|hk)}"
    );
    let id = created["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("tpl_"), "{id}");
    assert!(created["updatedAt"].as_str().is_some());

    let dir_path = dir.join("studio").join("templates").join(&id);
    assert!(dir_path.is_dir());
    let meta_file = dir_path.join("meta.json");
    let meta_json: Value =
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap()).unwrap();
    assert_eq!(meta_json["id"], id);
    let ng_file = dir_path.join("canto.node_groups.json");
    let ng_json: Value = serde_json::from_str(&std::fs::read_to_string(&ng_file).unwrap()).unwrap();
    assert_eq!(ng_json[0]["outbounds"][0], "{(?i)(港|hk)}");
    assert!(!dir_path.join("outbounds.json").exists());

    let (status, fetched) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/templates/{id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["id"], id);
    assert_eq!(
        fetched["content"]["experimental"]["clash_api"]["external_controller"],
        "127.0.0.1:9090"
    );

    let update_body = json!({
        "name": "网关模板-改",
        "content": {
            "log": { "level": "info" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|香港|hk)}", "{.*}"] }
            ],
            "route": { "final": "香港节点" }
        }
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{id}"),
                Body::from(update_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "网关模板-改");
    assert_eq!(updated["content"]["log"]["level"], "info");
    assert_eq!(
        updated["content"]["node_groups"][0]["outbounds"][0],
        "{(?i)(港|香港|hk)}"
    );

    let reloaded = create_app(WebState::new(test_settings(), dir.clone()));
    let (status, listed) = json_body(
        reloaded
            .clone()
            .oneshot(auth_req("GET", "/api/templates", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["name"], "网关模板-改");
    assert_eq!(
        listed[0]["content"]["node_groups"][0]["outbounds"][0],
        "{(?i)(港|香港|hk)}"
    );

    let missing = reloaded
        .clone()
        .oneshot(auth_req(
            "GET",
            "/api/templates/does-not-exist",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let delete_res = reloaded
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/templates/{id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(delete_res.status(), StatusCode::NO_CONTENT);
    assert!(!dir_path.exists());

    let (status, listed) = json_body(
        reloaded
            .oneshot(auth_req("GET", "/api/templates", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]));
}

#[tokio::test]
async fn test_template_update_honors_baseline_and_force() {
    let (state, _dir) = test_state(test_settings());
    let app = create_app(state);
    let create_body = json!({
        "name": "网关模板",
        "description": "家里",
        "content": {
            "log": { "level": "warn" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        }
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap();
    let updated_at = created["updatedAt"].as_str().unwrap().to_string();

    let stale = json!({
        "name": "被拒绝",
        "description": "家里",
        "content": {
            "log": { "level": "info" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        },
        "baseUpdatedAt": "2000-01-01T00:00:00Z",
        "force": false
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{id}"),
                Body::from(stale.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert!(err["error"].as_str().unwrap().contains("updated"), "{err}");

    let (status, fetched) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/templates/{id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["name"], "网关模板");
    assert_eq!(fetched["updatedAt"], updated_at);
    assert_eq!(fetched["content"]["log"]["level"], "warn");

    let invalid = json!({
        "name": "坏模板",
        "content": { "log": [] },
        "baseUpdatedAt": updated_at,
        "force": true
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{id}"),
                Body::from(invalid.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    let (_status, fetched) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/templates/{id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(fetched["name"], "网关模板");
    assert_eq!(fetched["updatedAt"], updated_at);

    let matched = json!({
        "name": "网关模板-改",
        "description": "家里",
        "content": {
            "log": { "level": "info" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        },
        "baseUpdatedAt": updated_at
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{id}"),
                Body::from(matched.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "网关模板-改");
    assert_eq!(updated["content"]["log"]["level"], "info");

    let forced = json!({
        "name": "强制",
        "description": "家里",
        "content": {
            "log": { "level": "debug" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        },
        "baseUpdatedAt": updated_at,
        "force": true
    });
    let (status, forced_body) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{id}"),
                Body::from(forced.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{forced_body}");
    assert_eq!(forced_body["name"], "强制");
    assert_eq!(forced_body["content"]["log"]["level"], "debug");

    let missing = app
        .clone()
        .oneshot(auth_req(
            "PUT",
            "/api/templates/tpl_missing",
            Body::from(forced.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let unconditional = json!({
        "name": "无基准",
        "content": {
            "log": { "level": "warn" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        }
    });
    let (status, replaced) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{id}"),
                Body::from(unconditional.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{replaced}");
    assert_eq!(replaced["name"], "无基准");
    assert_eq!(replaced["content"]["log"]["level"], "warn");
}

#[tokio::test]
async fn test_concurrent_template_saves_with_the_same_baseline_one_conflicts() {
    let (state, _dir) = test_state(test_settings());
    let app = create_app(state);
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(
                    json!({
                        "name": "并发",
                        "content": {
                            "log": { "level": "warn" },
                            "policy_groups": [{ "type": "direct", "tag": "直连" }]
                        }
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap().to_string();
    let updated_at = created["updatedAt"].as_str().unwrap().to_string();
    let uri = format!("/api/templates/{id}");
    let left_body = json!({
        "name": "左边",
        "content": {
            "log": { "level": "info" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        },
        "baseUpdatedAt": updated_at,
    });
    let right_body = json!({
        "name": "右边",
        "content": {
            "log": { "level": "debug" },
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        },
        "baseUpdatedAt": updated_at,
    });
    let (left, right) = tokio::join!(
        app.clone()
            .oneshot(auth_req("PUT", &uri, Body::from(left_body.to_string()),)),
        app.clone()
            .oneshot(auth_req("PUT", &uri, Body::from(right_body.to_string()))),
    );
    let mut statuses = vec![left.unwrap().status(), right.unwrap().status()];
    statuses.sort();
    assert_eq!(
        statuses,
        vec![StatusCode::OK, StatusCode::CONFLICT],
        "one save must win and the other must keep the previous template"
    );

    let (status, fetched) = json_body(
        app.oneshot(auth_req("GET", &uri, Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let name = fetched["name"].as_str().unwrap();
    assert!(name == "左边" || name == "右边", "{fetched}");
    let level = fetched["content"]["log"]["level"].as_str().unwrap();
    if name == "左边" {
        assert_eq!(level, "info");
    } else {
        assert_eq!(level, "debug");
    }
}

#[tokio::test]
async fn test_ruleset_presets_and_template_rule_sets_flow() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Presets endpoint
    let (status, presets) = json_body(
        app.clone()
            .oneshot(auth_req("GET", "/api/rulesets/presets", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let arr = presets.as_array().expect("presets array");
    assert!(
        arr.iter()
            .any(|p| p["tag"] == "sing-box-ruleset" && p["repo"] == "DustinWin/ruleset_geodata")
    );
    assert!(
        arr.iter()
            .all(|p| p["repo"] != "Loyalsoldier/sing-box-rules")
    );
    assert!(arr.iter().any(|p| p["id"] == "sagernet-geosite"));
    assert!(arr.iter().any(|p| p["id"] == "sagernet-geoip"));
    assert!(arr.iter().any(|p| p["id"] == "metacubex-geosite"));
    assert!(arr.iter().any(|p| p["id"] == "metacubex-geoip"));

    // 2. Inspect release empty input check
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/rulesets/inspect-release",
                Body::from(json!({ "url": "" }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("url is required"));

    // 3. Create template with top-level rule_sets & route reference
    let valid_tpl_payload = json!({
        "name": "规则集解耦模板",
        "content": {
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "node_groups": [{ "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }],
            "rule_sets": [
                {
                    "type": "remote",
                    "tag": ["cn", "ai", "netflix"],
                    "format": "binary",
                    "url": "https://github.com/DustinWin/ruleset_geodata/releases/download/sing-box-ruleset/{tag}.srs",
                    "http_client": { "detour": "ALL" }
                }
            ],
            "route": {
                "rules": [
                    { "rule_set": ["cn", "ai"], "outbound": "直连" }
                ]
            }
        }
    });

    let (status, created_tpl) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(valid_tpl_payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created_tpl}");
    let tpl_id = created_tpl["id"].as_str().unwrap();

    // 4. Undefined rule_set reference must be rejected
    let invalid_tpl_payload = json!({
        "name": "非法规则集模板",
        "content": {
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "rule_sets": [
                {
                    "type": "remote",
                    "tag": ["cn"],
                    "format": "binary",
                    "url": "https://example.com/{tag}.srs"
                }
            ],
            "route": {
                "rules": [
                    { "rule_set": ["unknown_tag"], "outbound": "直连" }
                ]
            }
        }
    });
    let (status, bad_res) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(invalid_tpl_payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        bad_res["error"]
            .as_str()
            .unwrap()
            .contains("references undefined rule_set 'unknown_tag'")
    );

    // 5. Create source and profile to test expansion into route.rule_set
    let invalid_node_source = json!({
        "name": "非法节点源",
        "type": "manual",
        "nodes": [{ "type": "direct", "tag": "direct" }]
    });
    let (status, _) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(invalid_node_source.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let source_body = json!({
        "name": "测试源",
        "type": "manual",
        "nodes": [{ "type": "vless", "tag": "HK-01", "server": "hk.example.com", "server_port": 443 }]
    });
    let (status, source) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(source_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let source_id = source["id"].as_str().unwrap();

    let profile_body = json!({
        "name": "测试Profile",
        "templateId": tpl_id,
        "sourceIds": [source_id]
    });
    let (status, profile) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(profile_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let token = profile["token"].as_str().unwrap();
    let public = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (status, compiled) = json_body(public).await;
    assert_eq!(status, StatusCode::OK);
    assert!(compiled.get("rule_sets").is_none());
    assert_eq!(
        compiled["route"]["rule_set"][0]["tag"],
        json!(["cn", "ai", "netflix"])
    );
    assert_eq!(compiled["route"]["rule_set"][0]["format"], "binary");
    assert_eq!(compiled["route"]["rule_set"][0]["http_client"], "http-ALL");
    assert_eq!(compiled["route"]["default_http_client"], "http-ALL");
    assert_eq!(compiled["http_clients"][0]["detour"], "ALL");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn test_template_inheritance_whole_modules_preview_profile_reload_and_detach() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create a valid base template and an unrelated standalone template
    let base_body = json!({
        "name": "基础全端模板",
        "description": "公共内核",
        "content": {
            "log": { "level": "warn", "timestamp": true },
            "experimental": { "clash_api": { "external_controller": "127.0.0.1:9090" } },
            "ntp": { "enabled": true, "server": "time.apple.com" },
            "certificate": { "store": "system" },
            "services": [{ "type": "resolved", "tag": "dns-svc", "listen": "127.0.0.1", "listen_port": 5353 }],
            "inbounds": [{ "type": "tun", "tag": "tun-in", "address": ["172.19.0.1/30"], "auto_route": true }],
            "endpoints": [{ "type": "tailscale", "tag": "ts-ep", "auth_key": "" }],
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|hk)}"] }
            ],
            "policy_groups": [
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] },
                { "type": "direct", "tag": "直连" }
            ],
            "rule_sets": [{
                "tag": "cn",
                "type": "remote",
                "format": "binary",
                "url": "https://example.com/{tag}.srs"
            }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local" }],
                "final": "dns_direct"
            },
            "route": {
                "final": "默认策略",
                "rules": [
                    { "protocol": "dns", "action": "hijack-dns" },
                    { "rule_set": ["cn"], "outbound": "直连" }
                ]
            }
        }
    });
    let (status, base_tpl) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(base_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{base_tpl}");
    let base_id = base_tpl["id"].as_str().unwrap().to_string();
    assert!(base_tpl.get("baseTemplateId").is_none());
    assert!(base_tpl.get("overlay").is_none());

    let other_body = json!({
        "name": "另一份独立模板",
        "content": {
            "policy_groups": [{ "type": "direct", "tag": "直连" }]
        }
    });
    let (status, other_tpl) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(other_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{other_tpl}");
    let other_id = other_tpl["id"].as_str().unwrap().to_string();

    // 2. Reject invalid derived creations
    let missing_base = json!({
        "name": "找不到基础",
        "baseTemplateId": "tpl_missing",
        "overlay": { "modules": {} }
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(missing_base.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    let bad_module = json!({
        "name": "非法模块覆写",
        "baseTemplateId": base_id,
        "overlay": { "modules": { "route": {} } }
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(bad_module.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    // 3. Create valid derived template with whole-module overrides including empty arrays []
    let derived_body = json!({
        "name": "OpenWrt ShellCrash 变体",
        "description": "空入站与空端点",
        "baseTemplateId": base_id,
        "overlay": {
            "modules": {
                "inbounds": [],
                "endpoints": [],
                "log": { "level": "debug" },
                "experimental": { "clash_api": { "external_controller": "0.0.0.0:9090" } },
                "ntp": { "enabled": false },
                "certificate": { "store": "mozilla" },
                "services": []
            }
        }
    });
    let (status, derived_tpl) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(derived_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{derived_tpl}");
    let derived_id = derived_tpl["id"].as_str().unwrap().to_string();
    assert_eq!(derived_tpl["baseTemplateId"], base_id);
    assert_eq!(derived_tpl["overlay"]["modules"]["inbounds"], json!([]));
    assert_eq!(derived_tpl["overlay"]["modules"]["endpoints"], json!([]));
    assert_eq!(derived_tpl["content"]["inbounds"], json!([]));
    assert_eq!(derived_tpl["content"]["endpoints"], json!([]));
    assert_eq!(derived_tpl["content"]["log"]["level"], "debug");
    assert_eq!(
        derived_tpl["content"]["experimental"]["clash_api"]["external_controller"],
        "0.0.0.0:9090"
    );
    assert_eq!(derived_tpl["content"]["ntp"]["enabled"], false);
    assert_eq!(derived_tpl["content"]["certificate"]["store"], "mozilla");
    assert_eq!(derived_tpl["content"]["services"], json!([]));
    assert_eq!(derived_tpl["content"]["route"]["final"], "默认策略");
    assert_eq!(derived_tpl["content"]["node_groups"][0]["tag"], "香港节点");

    // Check disk layout for derived template: ONLY meta.json & canto.overlay.json
    let derived_dir = dir.join("studio").join("templates").join(&derived_id);
    assert!(derived_dir.join("meta.json").is_file());
    assert!(derived_dir.join("canto.overlay.json").is_file());
    assert!(!derived_dir.join("canto.node_groups.json").exists());
    assert!(!derived_dir.join("inbounds.json").exists());
    assert!(!derived_dir.join("log.json").exists());

    // Base template directory remains standard modular layout without canto.overlay.json
    let base_dir = dir.join("studio").join("templates").join(&base_id);
    assert!(base_dir.join("meta.json").is_file());
    assert!(base_dir.join("canto.node_groups.json").is_file());
    assert!(!base_dir.join("canto.overlay.json").exists());

    // 4. Single-layer inheritance enforcement
    // 4a. Cannot derive from derived template
    let chain_body = json!({
        "name": "禁止二级派生",
        "baseTemplateId": derived_id,
        "overlay": { "modules": {} }
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(chain_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    // 4b. Cannot self-reference on PUT
    let self_ref = json!({ "baseTemplateId": derived_id });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{derived_id}"),
                Body::from(self_ref.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    // 4c. Cannot turn a base template with existing derived children into a derived template
    let convert_base = json!({ "baseTemplateId": other_id });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(convert_base.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    // 4d. Reject synthesized invalid content (e.g., invalid inbound)
    let bad_synthesized = json!({
        "overlay": {
            "modules": {
                "inbounds": [{ "type": "tun", "tag": "tun-in", "inet4_address": "172.19.0.1/30" }]
            }
        }
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{derived_id}"),
                Body::from(bad_synthesized.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    // 5. Restore inheritance on `log` & `ntp`, then update base template and observe derived tracking
    let restore_log = json!({
        "overlay": {
            "modules": {
                "inbounds": [],
                "endpoints": []
            }
        }
    });
    let (status, updated_derived) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{derived_id}"),
                Body::from(restore_log.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated_derived}");
    assert_eq!(updated_derived["content"]["log"]["level"], "warn");
    assert_eq!(updated_derived["content"]["ntp"]["enabled"], true);
    assert_eq!(updated_derived["content"]["inbounds"], json!([]));

    // Update base template log level -> derived must reflect new base log level immediately
    let mut updated_base_content = base_tpl["content"].clone();
    updated_base_content["log"] = json!({ "level": "error", "timestamp": false });
    let (status, _) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(json!({ "content": updated_base_content }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, fetched_derived) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/templates/{derived_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched_derived["content"]["log"]["level"], "error");
    assert_eq!(fetched_derived["content"]["inbounds"], json!([]));

    // 6. Preview with draft overlay (server-side synthesis + node expansion + optional check)
    let (status, src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(
                    json!({
                        "name": "手工节点",
                        "type": "manual",
                        "nodes": [
                            { "type": "vless", "tag": "HK-01", "server": "hk.example.com", "server_port": 443, "uuid": "11111111-1111-1111-1111-111111111111" }
                        ]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{src}");
    let src_id = src["id"].as_str().unwrap().to_string();

    let (status, preview_res) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{derived_id}/preview"),
                Body::from(
                    json!({
                        "overlay": {
                            "modules": {
                                "inbounds": [],
                                "endpoints": [],
                                "log": { "level": "trace" }
                            }
                        },
                        "sourceIds": [src_id],
                        "check": true
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview_res}");
    assert_eq!(preview_res["config"]["log"]["level"], "trace");
    assert_eq!(preview_res["config"]["inbounds"], json!([]));
    assert_eq!(preview_res["config"]["endpoints"], json!([]));
    assert_eq!(preview_res["matchedMap"]["香港节点"], json!(["HK-01"]));
    assert!(preview_res["singBoxCheck"].is_object());

    // 7. Profile seamless rebind preserving token & /sub/{token} serving synthesized config
    let (status, profile) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(
                    json!({
                        "name": "路由器订阅",
                        "templateId": base_id,
                        "sourceIds": [src_id]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{profile}");
    let prof_id = profile["id"].as_str().unwrap().to_string();
    let orig_token = profile["token"].as_str().unwrap().to_string();

    let (status, rebound) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/profiles/{prof_id}"),
                Body::from(json!({ "templateId": derived_id }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rebound}");
    assert_eq!(rebound["templateId"], derived_id);
    assert_eq!(rebound["token"], orig_token);

    let sub_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{orig_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sub_resp.status(), StatusCode::OK);
    let (_, sub_json) = json_body(sub_resp).await;
    assert_eq!(sub_json["inbounds"], json!([]));
    assert_eq!(sub_json["endpoints"], json!([]));
    assert_eq!(sub_json["log"]["level"], "error");
    assert!(sub_json["outbounds"].to_string().contains("HK-01"));

    // 8. Simulate reload with broken derived dirs on disk -> isolate & recover cleanly
    let bad_orphan = dir.join("studio").join("templates").join("tpl_orphan");
    std::fs::create_dir_all(&bad_orphan).unwrap();
    std::fs::write(
        bad_orphan.join("meta.json"),
        r#"{"id":"tpl_orphan","name":"Orphan","baseTemplateId":"tpl_deleted"}"#,
    )
    .unwrap();
    std::fs::write(bad_orphan.join("canto.overlay.json"), r#"{"modules":{}}"#).unwrap();

    let reloaded_app = create_app(WebState::new(test_settings(), dir.clone()));
    let (status, listed) = json_body(
        reloaded_app
            .clone()
            .oneshot(auth_req("GET", "/api/templates", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed.as_array().unwrap().len(), 3, "{listed}");
    let reloaded_derived = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == derived_id)
        .unwrap();
    assert_eq!(reloaded_derived["baseTemplateId"], base_id);
    assert_eq!(reloaded_derived["content"]["inbounds"], json!([]));
    assert_eq!(reloaded_derived["content"]["log"]["level"], "error");

    // 9. Detach inheritance -> materializes modular template & removes canto.overlay.json
    let (status, detached) = json_body(
        reloaded_app
            .clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{derived_id}/detach"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detached}");
    assert!(detached.get("baseTemplateId").is_none());
    assert!(detached.get("overlay").is_none());
    assert_eq!(detached["content"]["inbounds"], json!([]));
    assert_eq!(detached["content"]["endpoints"], json!([]));
    assert_eq!(detached["content"]["log"]["level"], "error");
    assert_eq!(detached["content"]["node_groups"][0]["tag"], "香港节点");

    assert!(!derived_dir.join("canto.overlay.json").exists());
    assert!(derived_dir.join("canto.node_groups.json").is_file());
    assert!(derived_dir.join("inbounds.json").is_file());
    let detached_meta: Value =
        serde_json::from_str(&std::fs::read_to_string(derived_dir.join("meta.json")).unwrap())
            .unwrap();
    assert!(detached_meta.get("baseTemplateId").is_none());

    // After detachment, reloading works as standalone AND another template can derive from it
    let final_app = create_app(WebState::new(test_settings(), dir.clone()));
    let (status, child_of_detached) = json_body(
        final_app
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(
                    json!({
                        "name": "基于已脱离模板的派生",
                        "baseTemplateId": derived_id
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{child_of_detached}");
    assert_eq!(child_of_detached["baseTemplateId"], derived_id);

    let _ = std::fs::remove_dir_all(dir);
}
