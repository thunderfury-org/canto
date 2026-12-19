mod studio_common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use canto::web::{WebState, create_app};
use serde_json::{Value, json};
use std::path::PathBuf;
use studio_common::{auth_req, json_body, temp_work_dir, test_settings, test_state};
use tower::ServiceExt;

#[tokio::test]
async fn test_profiles_crud_preview_and_public_subscription() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let unauthorized = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/profiles")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let (status, listed) = json_body(
        app.clone()
            .oneshot(auth_req("GET", "/api/profiles", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]));

    let template_body = json!({
        "name": "网关模板",
        "content": {
            "log": { "level": "warn" },
            "policy_groups": [
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] },
                { "type": "direct", "tag": "直连" }
            ],
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|hk)}"] }
            ]
        }
    });
    let (status, template) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(template_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{template}");
    let template_id = template["id"].as_str().unwrap().to_string();

    let source_body = json!({
        "name": "自建节点",
        "type": "manual",
        "nodes": [
            { "type": "vless", "tag": "HK-01", "server": "hk.example.com", "server_port": 443 },
            { "type": "trojan", "tag": "JP-01", "server": "jp.example.com", "server_port": 443 }
        ]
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
    assert_eq!(status, StatusCode::CREATED, "{source}");
    let source_id = source["id"].as_str().unwrap().to_string();

    let missing_name = json!({
        "name": "  ",
        "templateId": template_id,
        "sourceIds": [source_id]
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(missing_name.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("name"), "{err}");

    let missing_template = json!({
        "name": "家庭网关",
        "templateId": "tpl_missing",
        "sourceIds": [source_id]
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(missing_template.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("template"), "{err}");

    let empty_sources = json!({
        "name": "家庭网关",
        "templateId": template_id,
        "sourceIds": []
    });
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(empty_sources.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("source"), "{err}");

    let create_body = json!({
        "name": "家庭网关",
        "description": "OpenWrt",
        "templateId": template_id,
        "sourceIds": [source_id]
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["name"], "家庭网关");
    assert_eq!(created["templateId"], template_id);
    assert_eq!(created["sourceIds"][0], source_id);
    let profile_id = created["id"].as_str().unwrap().to_string();
    assert!(profile_id.starts_with("prof_"), "{profile_id}");
    let token = created["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("tok_"), "{token}");
    assert_eq!(token.len(), 36);
    assert_eq!(
        created["publicUrl"],
        format!("http://127.0.0.1:5800/sub/{token}")
    );

    let persisted = std::fs::read_to_string(dir.join("studio").join("profiles.json")).unwrap();
    assert!(persisted.contains(&profile_id));
    assert!(persisted.contains(&token));
    assert!(!persisted.contains("publicUrl"));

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
    assert_eq!(public.status(), StatusCode::OK);
    let etag = public
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let content_type = public
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(content_type, "application/json; charset=utf-8");
    let raw_sub = String::from_utf8(
        axum::body::to_bytes(public.into_body(), 1024 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(raw_sub.contains("\n  \"outbounds\""), "{raw_sub}");
    assert!(raw_sub.ends_with('\n'));
    let compiled: Value = serde_json::from_str(&raw_sub).unwrap();
    assert_eq!(compiled["outbounds"][1]["outbounds"][0], "HK-01");
    assert_eq!(compiled["outbounds"][3]["server"], "hk.example.com");
    assert_eq!(compiled["log"]["level"], "warn");
    assert_eq!(compiled["outbounds"][0]["type"], "selector");
    assert!(
        !compiled["outbounds"][0]["outbounds"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let tags: Vec<&str> = compiled["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["tag"].as_str().unwrap())
        .collect();
    assert!(tags.contains(&"HK-01"));
    assert!(!tags.contains(&"JP-01"));
    for (i, tag) in tags.iter().enumerate() {
        assert!(!tags[..i].contains(tag), "duplicate outbound tag {tag}");
        let outbound = &compiled["outbounds"][i];
        assert!(outbound["type"].as_str().is_some(), "{outbound}");
    }

    let not_modified = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);

    let weak_not_modified = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .header(header::IF_NONE_MATCH, format!("W/{etag}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(weak_not_modified.status(), StatusCode::NOT_MODIFIED);

    let (status, fetched_profile) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/profiles/{profile_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fetched_profile}");
    assert_eq!(fetched_profile["id"], profile_id);

    let (status, compiled_preview) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/profiles/{profile_id}/compiled"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{compiled_preview}");
    assert_eq!(compiled_preview["totalNodes"], 2);
    assert_eq!(compiled_preview["usedCount"], 1);
    assert!(compiled_preview["config"]["outbounds"].is_array());

    let (status, tpl_preview) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{template_id}/preview"),
                Body::from(
                    json!({
                        "sourceIds": [source_id],
                        "check": true
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tpl_preview}");
    assert_eq!(tpl_preview["usedCount"], 1);
    assert!(tpl_preview["singBoxCheck"].is_object());

    let missing_sub = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sub/tok_does_not_exist")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_sub.status(), StatusCode::NOT_FOUND);

    let rotate = json!({ "rotateToken": true, "name": "家庭网关-改" });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/profiles/{profile_id}"),
                Body::from(rotate.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "家庭网关-改");
    let new_token = updated["token"].as_str().unwrap().to_string();
    assert_ne!(new_token, token);

    let old_sub = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(old_sub.status(), StatusCode::NOT_FOUND);

    let new_sub = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{new_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(new_sub.status(), StatusCode::OK);

    let delete_res = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/profiles/{profile_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(delete_res.status(), StatusCode::NO_CONTENT);

    let (status, listed) = json_body(
        app.oneshot(auth_req("GET", "/api/profiles", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]));
}

#[tokio::test]
async fn test_relational_guards_prevent_dangling_template_and_empty_profile_sources() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create template
    let tpl_payload = json!({
        "name": "基准模板",
        "content": {
            "inbounds": [{ "type": "tun", "tag": "tun-in" }],
            "policy_groups": [{ "type": "direct", "tag": "direct" }]
        }
    });
    let (status, tpl) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(tpl_payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let template_id = tpl["id"].as_str().unwrap().to_string();

    // 2. Create source 1 & source 2
    let src1_payload = json!({
        "name": "节点源1",
        "type": "manual",
        "nodes": [{ "type": "vless", "tag": "node-1", "server": "1.example.com", "server_port": 443 }]
    });
    let (status, src1) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(src1_payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let source1_id = src1["id"].as_str().unwrap().to_string();

    let src2_payload = json!({
        "name": "节点源2",
        "type": "manual",
        "nodes": [{ "type": "vless", "tag": "node-2", "server": "2.example.com", "server_port": 443 }]
    });
    let (status, src2) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(src2_payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let source2_id = src2["id"].as_str().unwrap().to_string();

    // 3. Create profile referencing template and both sources
    let prof_payload = json!({
        "name": "生产档案",
        "templateId": template_id,
        "sourceIds": [source1_id, source2_id]
    });
    let (status, prof) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(prof_payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let profile_id = prof["id"].as_str().unwrap().to_string();

    // 4. Deleting template must be rejected with 409 Conflict
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "DELETE",
                &format!("/api/templates/{template_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        err["error"]
            .as_str()
            .unwrap()
            .contains("currently in use by profile")
    );

    // 5. Deleting source 1 when 2 sources exist should succeed
    let delete_res = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/sources/{source1_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(delete_res.status(), StatusCode::NO_CONTENT);

    // Verify profile now only has source 2
    let (status, prof_after) = json_body(
        app.clone()
            .oneshot(auth_req("GET", "/api/profiles", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(prof_after[0]["sourceIds"].as_array().unwrap().len(), 1);

    // 6. Deleting source 2 (the only remaining source) must be rejected with 409 Conflict
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "DELETE",
                &format!("/api/sources/{source2_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        err["error"]
            .as_str()
            .unwrap()
            .contains("would leave profile(s) with no sources")
    );

    // 7. Delete profile
    let del_prof_res = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/profiles/{profile_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(del_prof_res.status(), StatusCode::NO_CONTENT);

    // 8. Now deleting template and source 2 succeeds
    let del_tpl_res = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/templates/{template_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(del_tpl_res.status(), StatusCode::NO_CONTENT);

    let del_src_res = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/sources/{source2_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(del_src_res.status(), StatusCode::NO_CONTENT);

    // 6. Test multi-provider template with tag prefixes
    let multi_provider_payload = json!({
        "name": "多规则源模板",
        "content": {
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "node_groups": [{ "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }],
            "rule_sets": [
                {
                    "name": "SagerNet GeoSite",
                    "type": "remote",
                    "tag_prefix": "geosite-",
                    "tag": ["geosite-cn", "geosite-openai"],
                    "format": "binary",
                    "url": "https://raw.githubusercontent.com/SagerNet/sing-geosite/rule-set/{tag}.srs",
                    "http_client": { "detour": "ALL" }
                },
                {
                    "name": "MetaCubeX GeoIP",
                    "type": "remote",
                    "tag_prefix": "geoip-",
                    "tag": ["geoip-cn", "geoip-telegram"],
                    "format": "binary",
                    "url": "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/sing/geo/geoip/{tag}.srs",
                    "http_client": { "detour": "直连" }
                }
            ],
            "route": {
                "rules": [
                    { "rule_set": ["geosite-cn"], "outbound": "直连" },
                    { "rule_set": ["geoip-cn"], "outbound": "直连" }
                ]
            }
        }
    });

    let (status, created_multi) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(multi_provider_payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created_multi}");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn test_sing_box_accepts_compiled_config_without_deprecated_warnings() {
    let sing_box = find_sing_box_in_path();
    let dir = temp_work_dir();
    let config_path = dir.join("compiled.json");
    let detour_path = dir.join("detour.json");
    let implicit_path = dir.join("implicit.json");
    let rule_set_path = dir.join("cn.json");
    std::fs::write(
        &rule_set_path,
        br#"{"version":4,"rules":[{"domain_suffix":["example.com"]}]}"#,
    )
    .unwrap();
    let template = json!({
        "log": { "level": "warn" },
        "dns": {
            "servers": [
                { "tag": "dns_direct", "type": "https", "server": "doh.pub", "domain_resolver": "dns_resolver" },
                { "tag": "dns_resolver", "type": "udp", "server": "223.5.5.5" }
            ],
            "final": "dns_direct",
            "strategy": "ipv4_only"
        },
        "inbounds": [{ "type": "mixed", "tag": "mixed-in", "listen": "127.0.0.1", "listen_port": 2080 }],
        "policy_groups": [
            { "type": "direct", "tag": "直连" },
            { "type": "selector", "tag": "默认策略", "outbounds": ["ALL", "直连"] }
        ],
        "node_groups": [
            { "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }
        ],
        "rule_sets": [{
            "type": "local",
            "tag": "cn",
            "format": "source",
            "path": rule_set_path
        }],
        "route": {
            "default_domain_resolver": "dns_resolver",
            "rules": [{ "rule_set": ["cn"], "outbound": "直连" }],
            "final": "默认策略"
        }
    });
    let compiled = canto::web::studio::expand::expand_profile(
        &template,
        &[json!({
            "type": "shadowsocks",
            "tag": "HK-01",
            "server": "127.0.0.1",
            "server_port": 8388,
            "method": "aes-256-gcm",
            "password": "secret"
        })],
    )
    .config;
    canto::web::studio::model::validate_template_content(&template).unwrap();
    let Some(sing_box) = sing_box else {
        let _ = std::fs::remove_dir_all(dir);
        return;
    };
    let remote_rule_set = json!({
        "type": "remote",
        "tag": ["cn"],
        "format": "binary",
        "url": "https://example.invalid/{tag}.srs"
    });
    let mut detour_rule_set = remote_rule_set.clone();
    detour_rule_set["download_detour"] = json!("直连");
    let base = json!({
        "dns": { "servers": [{ "tag": "dns_direct", "type": "local" }], "final": "dns_direct" },
        "inbounds": [{ "type": "mixed", "tag": "mixed-in", "listen": "127.0.0.1", "listen_port": 2080 }],
        "outbounds": [{ "type": "direct", "tag": "直连" }],
        "route": { "rules": [{ "rule_set": ["cn"], "outbound": "直连" }], "final": "直连" }
    });
    let mut detour = base.clone();
    let mut implicit = base;
    detour["route"]["rule_set"] = json!([detour_rule_set]);
    implicit["route"]["rule_set"] = json!([remote_rule_set]);
    std::fs::write(&config_path, serde_json::to_vec_pretty(&compiled).unwrap()).unwrap();
    std::fs::write(&detour_path, serde_json::to_vec_pretty(&detour).unwrap()).unwrap();
    std::fs::write(
        &implicit_path,
        serde_json::to_vec_pretty(&implicit).unwrap(),
    )
    .unwrap();

    let compiled_stderr = sing_box_startup_log(&sing_box, &config_path).await;
    assert!(
        !compiled_stderr.to_ascii_lowercase().contains("deprecated"),
        "{compiled_stderr}"
    );
    let detour_stderr = sing_box_startup_log(&sing_box, &detour_path).await;
    assert!(detour_stderr.contains("download_detour"), "{detour_stderr}");
    let implicit_stderr = sing_box_startup_log(&sing_box, &implicit_path).await;
    assert!(
        implicit_stderr.contains("implicit default HTTP client"),
        "{implicit_stderr}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

async fn sing_box_startup_log(sing_box: &std::path::Path, config: &std::path::Path) -> String {
    let mut child = tokio::process::Command::new(sing_box)
        .args(["run", "-c"])
        .arg(config)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = child.stderr.take().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    let mut output = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stderr, &mut output)
        .await
        .unwrap();
    String::from_utf8_lossy(&output).into_owned()
}

#[tokio::test]
async fn test_subscription_compilation_consumes_only_effective_nodes_and_falls_back() {
    let (state, _dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create template
    let template_body = json!({
        "name": "模板",
        "content": {
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] }
            ],
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)hk}"] }
            ]
        }
    });
    let (status, tpl) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(template_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let tpl_id = tpl["id"].as_str().unwrap().to_string();

    // 2. Create source with raw nodes and filtering rules
    let source_body = json!({
        "name": "节点源",
        "type": "manual",
        "nodes": [
            { "type": "vmess", "tag": "HK-01 [官网]", "server": "1.1.1.1", "server_port": 443 },
            { "type": "vless", "tag": "JP-01", "server": "2.2.2.2", "server_port": 443 },
            { "type": "vless", "tag": "HK-02 [官网]", "server": "3.3.3.3", "server_port": 443 },
            { "type": "vless", "tag": "HK-03 专线", "server": "4.4.4.4", "server_port": 443 }
        ],
        "excludeProtocols": ["vmess"],
        "includePattern": "(?i)hk",
        "excludePattern": "(?i)官网",
    });
    let (status, src) = json_body(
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
    let src_id = src["id"].as_str().unwrap().to_string();

    // 3. Create profile
    let profile_body = json!({
        "name": "订阅",
        "templateId": tpl_id,
        "sourceIds": [src_id],
    });
    let (status, prof) = json_body(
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
    let token = prof["token"].as_str().unwrap().to_string();

    // 4. Request /sub/:token
    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let compiled: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    let outbounds = compiled["outbounds"].as_array().unwrap();

    // Only HK-03 专线 is present among the nodes
    assert!(outbounds.iter().any(|o| o["tag"] == "HK-03 专线"));
    assert!(!outbounds.iter().any(|o| o["tag"] == "HK-01 [官网]"));
    assert!(!outbounds.iter().any(|o| o["tag"] == "JP-01"));
    assert!(!outbounds.iter().any(|o| o["tag"] == "HK-02 [官网]"));

    // 5. Update source to filter ALL nodes
    let filter_all = json!({
        "excludeProtocols": ["vless", "vmess"],
    });
    let (status, _) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{src_id}"),
                Body::from(filter_all.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 6. Request /sub/:token again -> falls back to direct
    let resp2 = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let compiled2: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp2.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    let outbounds2 = compiled2["outbounds"].as_array().unwrap();
    let hk_group = outbounds2.iter().find(|o| o["tag"] == "香港节点").unwrap();
    assert_eq!(hk_group["outbounds"], json!(["直连"]));
}

#[tokio::test]
async fn test_subscription_lazy_refresh_ttl_pretty_output_and_preview_isolation() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = temp_work_dir();
    let hits = Arc::new(AtomicUsize::new(0));
    let body = Arc::new(tokio::sync::RwLock::new(
        "vless://uuid@example.com:443#HK-V1".to_string(),
    ));
    let hits_clone = Arc::clone(&hits);
    let body_clone = Arc::clone(&body);

    let feed_app = axum::Router::new().route(
        "/feed",
        axum::routing::get(move || {
            let hits = Arc::clone(&hits_clone);
            let body = Arc::clone(&body_clone);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                body.read().await.clone()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, feed_app).await;
    });

    let app = create_app(WebState::new(test_settings(), dir.clone()));

    // Check /api/status exposes default sourceRefreshTtlSecs
    let (status, status_json) = json_body(
        app.clone()
            .oneshot(auth_req("GET", "/api/status", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(status_json["sourceRefreshTtlSecs"], 3600);

    // 1. Create subscription source with a generous 60s TTL so setup never races a 1s clock tick
    let (status, created_src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(
                    json!({
                        "name": "动态外部源",
                        "type": "subscription",
                        "url": format!("http://{addr}/feed"),
                        "refreshIntervalSecs": 60
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created_src}");
    assert_eq!(created_src["refreshIntervalSecs"], 60);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let src_id = created_src["id"].as_str().unwrap().to_string();

    // 2. Create template & profile
    let (status, tpl) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(
                    json!({
                        "name": "T",
                        "content": {
                            "policy_groups": [
                                { "type": "direct", "tag": "direct" },
                                { "type": "selector", "tag": "Proxy", "outbounds": ["All"] }
                            ],
                            "node_groups": [
                                { "type": "urltest", "tag": "All", "outbounds": ["{.*}"] }
                            ]
                        }
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{tpl}");
    let tpl_id = tpl["id"].as_str().unwrap().to_string();

    let (status, prof) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(
                    json!({
                        "name": "P",
                        "templateId": tpl_id,
                        "sourceIds": [src_id]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{prof}");
    let prof_id = prof["id"].as_str().unwrap().to_string();
    let token = prof["token"].as_str().unwrap().to_string();

    // 3. Immediate /sub/:token pull is within 1s TTL -> does NOT hit upstream
    let sub_resp_1 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sub_resp_1.status(), StatusCode::OK);
    assert_eq!(
        sub_resp_1
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap(),
        "application/json; charset=utf-8"
    );
    let raw_1 = String::from_utf8(
        axum::body::to_bytes(sub_resp_1.into_body(), 1024 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(raw_1.contains('\n') && raw_1.ends_with('\n'));
    let json_1: Value = serde_json::from_str(&raw_1).unwrap();
    assert!(json_1["outbounds"].to_string().contains("HK-V1"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 4. Lower TTL to 1s (without refetching), advance upstream content, and wait past Unix-second boundary
    let (status, ttl_src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{src_id}"),
                Body::from(json!({ "refreshIntervalSecs": 1 }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ttl_src["refreshIntervalSecs"], 1);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    *body.write().await = "vless://uuid@example.com:443#HK-V2".to_string();
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;

    // 4a. Console /api/profiles/:id/compiled stays pure local (does NOT hit upstream)
    let (status, preview_json) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/profiles/{prof_id}/compiled"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(preview_json["config"].to_string().contains("HK-V1"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 4b. /sub/:token triggers lazy refresh and returns fresh HK-V2
    let sub_resp_2 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sub_resp_2.status(), StatusCode::OK);
    let (_, json_2) = json_body(sub_resp_2).await;
    assert!(json_2["outbounds"].to_string().contains("HK-V2"));
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // 5. Disable per-source auto-refresh via PUT refreshIntervalSecs: 0
    let (status, updated_src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{src_id}"),
                Body::from(json!({ "refreshIntervalSecs": 0 }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated_src["refreshIntervalSecs"], 0);

    *body.write().await = "vless://uuid@example.com:443#HK-V3".to_string();
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let sub_resp_3 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sub_resp_3.status(), StatusCode::OK);
    let (_, json_3) = json_body(sub_resp_3).await;
    assert!(json_3["outbounds"].to_string().contains("HK-V2"));
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // 6. Reset to inherit global default via PUT refreshIntervalSecs: null
    let (status, reset_src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{src_id}"),
                Body::from(json!({ "refreshIntervalSecs": null }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(reset_src.get("refreshIntervalSecs").is_none());

    server.abort();
    let _ = std::fs::remove_dir_all(dir);
}

fn find_sing_box_in_path() -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join("sing-box"))
        .find(|candidate| candidate.is_file())
}
