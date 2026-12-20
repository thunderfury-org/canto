mod studio_common;

use axum::body::Body;
use axum::http::StatusCode;
use canto::web::create_app;
use serde_json::{Value, json};
use studio_common::{auth_req, json_body, test_settings, test_state};
use tower::ServiceExt;

fn sample_base_content() -> Value {
    json!({
        "log": { "level": "warn" },
        "experimental": {
            "clash_api": {
                "external_controller": "127.0.0.1:9090",
                "external_ui_download_detour": "AI"
            }
        },
        "ntp": {
            "enabled": true,
            "server": "time.apple.com",
            "detour": "直连",
            "domain_resolver": "dns_direct"
        },
        "services": [
            {
                "type": "resolved",
                "tag": "dns-svc",
                "detour": "直连",
                "domain_resolver": "dns_direct"
            }
        ],
        "inbounds": [
            {
                "type": "tun",
                "tag": "tun-in",
                "address": ["172.19.0.1/30"],
                "auto_route": true
            }
        ],
        "endpoints": [
            {
                "type": "wireguard",
                "tag": "wg-ep",
                "detour": "直连",
                "domain_resolver": "dns_direct"
            }
        ],
        "node_groups": [
            { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|hk)}"] }
        ],
        "policy_groups": [
            { "type": "direct", "tag": "直连" },
            { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] },
            { "type": "selector", "tag": "AI", "outbounds": ["香港节点", "直连"] }
        ],
        "rule_sets": [
            { "tag": "cn", "type": "remote", "format": "binary", "url": "https://example.com/{tag}.srs" },
            { "tag": "ai", "type": "remote", "format": "binary", "url": "https://example.com/{tag}.srs" }
        ],
        "dns": {
            "servers": [
                { "tag": "dns_direct", "type": "local" },
                { "tag": "dns_proxy", "type": "https", "server": "1.1.1.1", "detour": "AI", "domain_resolver": "dns_direct" }
            ],
            "final": "dns_direct",
            "rules": [
                { "rule_set": ["cn"], "server": "dns_direct" }
            ]
        },
        "route": {
            "final": "默认策略",
            "default_domain_resolver": "dns_direct",
            "rules": [
                { "rule_set": ["ai"], "outbound": "AI" },
                { "rule_set": ["cn"], "outbound": "直连" }
            ]
        }
    })
}

async fn create_tpl(app: &axum::Router, payload: Value) -> (StatusCode, Value) {
    json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(payload.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn test_delete_base_template_blocked_by_derived_children_and_profiles() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let (status, base) = create_tpl(
        &app,
        json!({
            "name": "主路由基础模板",
            "content": sample_base_content()
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{base}");
    let base_id = base["id"].as_str().unwrap().to_string();

    let (status, child) = create_tpl(
        &app,
        json!({
            "name": "OpenWrt 派生变体",
            "baseTemplateId": base_id,
            "overlay": { "modules": { "inbounds": [] } }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{child}");
    let child_id = child["id"].as_str().unwrap().to_string();

    // 1. Delete base template while derived template inherits it -> 409 naming derived template
    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "DELETE",
                &format!("/api/templates/{base_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    let err_msg = err["error"].as_str().unwrap();
    assert!(
        err_msg.contains("OpenWrt 派生变体"),
        "unexpected error: {err_msg}"
    );

    // 2. Also bind base template to a profile -> 409 names both derived template and profile
    let (status, src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(
                    json!({
                        "name": "测试节点",
                        "type": "manual",
                        "nodes": [{ "type": "vless", "tag": "HK-1", "server": "hk.example.com", "server_port": 443, "uuid": "11111111-1111-1111-1111-111111111111" }]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{src}");

    let (status, profile) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(
                    json!({
                        "name": "客厅订阅",
                        "templateId": base_id,
                        "sourceIds": [src["id"]]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{profile}");
    let profile_id = profile["id"].as_str().unwrap().to_string();

    let (status, err_both) = json_body(
        app.clone()
            .oneshot(auth_req(
                "DELETE",
                &format!("/api/templates/{base_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err_both}");
    let msg_both = err_both["error"].as_str().unwrap();
    assert!(
        msg_both.contains("OpenWrt 派生变体"),
        "unexpected error: {msg_both}"
    );
    assert!(
        msg_both.contains("客厅订阅"),
        "unexpected error: {msg_both}"
    );
    assert!(
        msg_both.contains("currently in use by profile"),
        "unexpected error: {msg_both}"
    );

    // 3. Detach derived template & remove profile binding -> base deletion now succeeds
    let (status, _) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{child_id}/detach"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let del_profile_resp = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/profiles/{profile_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(del_profile_resp.status(), StatusCode::NO_CONTENT);

    let del_base_resp = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/templates/{base_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(del_base_resp.status(), StatusCode::NO_CONTENT);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn test_updating_base_template_blocks_when_any_derived_synthesized_content_fails_114_validation()
 {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let base_content = sample_base_content();
    let (status, base) = create_tpl(
        &app,
        json!({
            "name": "公司主路由",
            "content": base_content
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{base}");
    let base_id = base["id"].as_str().unwrap().to_string();

    // Child 1 references AI via whole-module override (endpoints + experimental + ntp + services) & route/dns overlay
    let (status, child_modules) = create_tpl(
        &app,
        json!({
            "name": "全端模块派生",
            "baseTemplateId": base_id,
            "overlay": {
                "modules": {
                    "endpoints": [
                        { "type": "tailscale", "tag": "ts-derived", "detour": "AI", "domain_resolver": "dns_proxy" }
                    ],
                    "ntp": { "enabled": true, "server": "time.apple.com", "detour": "AI", "domain_resolver": "dns_proxy" }
                },
                "route": {
                    "scalars": { "final": "AI" },
                    "rules": {
                        "prepend": [{ "rule_set": ["ai"], "outbound": "AI" }]
                    }
                },
                "dns": {
                    "servers": {
                        "patch": { "dns_proxy": { "detour": "AI" } },
                        "add": [{ "tag": "dns_child", "type": "https", "server": "9.9.9.9", "detour": "AI" }]
                    }
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{child_modules}");
    let child_id = child_modules["id"].as_str().unwrap().to_string();

    // 1. Removing policy group 'AI' from base (and cleaning base's own references to 'AI')
    //    must STILL be blocked because derived template references 'AI'!
    let mut broken_base = base_content.clone();
    broken_base["policy_groups"] = json!([
        { "type": "direct", "tag": "直连" },
        { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] }
    ]);
    broken_base["experimental"]["clash_api"]["external_ui_download_detour"] = json!("默认策略");
    broken_base["dns"]["servers"][1]["detour"] = json!("默认策略");
    broken_base["route"]["rules"] = json!([
        { "rule_set": ["cn"], "outbound": "直连" }
    ]);

    let (status, err) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(json!({ "content": broken_base }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    let err_msg = err["error"].as_str().unwrap();
    assert!(
        err_msg.contains("全端模块派生"),
        "unexpected error: {err_msg}"
    );
    assert!(err_msg.contains("AI"), "unexpected error: {err_msg}");

    // Original saved base template on disk and in API must NOT be overwritten
    let (status, persisted_base) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/templates/{base_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        persisted_base["content"]["policy_groups"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    // 2. Adding a DNS server in base with same tag as derived's `dns.servers.add` ('dns_child')
    //    creates a duplicate tag collision in synthesized derived template -> must block save
    let mut colliding_base = base_content.clone();
    colliding_base["dns"]["servers"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "tag": "dns_child", "type": "local" }));
    let (status, err_dupe) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(json!({ "content": colliding_base }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err_dupe}");
    let dupe_msg = err_dupe["error"].as_str().unwrap();
    assert!(
        dupe_msg.contains("全端模块派生"),
        "unexpected error: {dupe_msg}"
    );
    assert!(
        dupe_msg.contains("dns_child"),
        "unexpected error: {dupe_msg}"
    );

    // 3. Simultaneous base + derivedUpdates saves a cross-template cascade rename atomically
    let mut renamed_base = base_content.clone();
    renamed_base["policy_groups"][2]["tag"] = json!("OpenAI");
    renamed_base["experimental"]["clash_api"]["external_ui_download_detour"] = json!("OpenAI");
    renamed_base["dns"]["servers"][1]["detour"] = json!("OpenAI");
    renamed_base["route"]["rules"][0]["outbound"] = json!("OpenAI");

    let child_updated_at = child_modules["updatedAt"].as_str().unwrap().to_string();
    let updated_overlay = json!({
        "modules": {
            "endpoints": [
                { "type": "tailscale", "tag": "ts-derived", "detour": "OpenAI", "domain_resolver": "dns_proxy" }
            ],
            "ntp": { "enabled": true, "server": "time.apple.com", "detour": "OpenAI", "domain_resolver": "dns_proxy" }
        },
        "route": {
            "scalars": { "final": "OpenAI" },
            "rules": {
                "prepend": [{ "rule_set": ["ai"], "outbound": "OpenAI" }]
            }
        },
        "dns": {
            "servers": {
                "patch": { "dns_proxy": { "detour": "OpenAI" } },
                "add": [{ "tag": "dns_child", "type": "https", "server": "9.9.9.9", "detour": "OpenAI" }]
            }
        }
    });

    // Wrong child baseline must fail with 409 Conflict without persisting base
    let (status, _) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(
                    json!({
                        "content": renamed_base,
                        "derivedUpdates": [{
                            "id": child_id,
                            "overlay": updated_overlay,
                            "baseUpdatedAt": "stale-timestamp"
                        }]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Matching baseline persists both base and child overlay atomically & emits x-derived-updated-at
    let save_resp = app
        .clone()
        .oneshot(auth_req(
            "PUT",
            &format!("/api/templates/{base_id}"),
            Body::from(
                json!({
                    "content": renamed_base,
                    "derivedUpdates": [{
                        "id": child_id,
                        "overlay": updated_overlay,
                        "baseUpdatedAt": child_updated_at
                    }]
                })
                .to_string(),
            ),
        ))
        .await
        .unwrap();
    let derived_header = save_resp
        .headers()
        .get("x-derived-updated-at")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .expect("expected x-derived-updated-at header");
    let (status, saved_base) = json_body(save_resp).await;
    assert_eq!(status, StatusCode::OK, "{saved_base}");
    assert_eq!(saved_base["content"]["policy_groups"][2]["tag"], "OpenAI");

    let (status, saved_child) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/templates/{child_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved_child}");
    let header_stamps: Value = serde_json::from_str(&derived_header).unwrap();
    assert_eq!(
        header_stamps,
        json!([{ "id": child_id, "updatedAt": saved_child["updatedAt"] }])
    );
    assert_eq!(saved_child["content"]["route"]["final"], "OpenAI");
    assert_eq!(saved_child["content"]["endpoints"][0]["detour"], "OpenAI");
    assert_eq!(
        saved_child["content"]["dns"]["servers"][2]["detour"],
        "OpenAI"
    );

    // 4. Parent `force: true` cascades force save to stale derived child baseline
    let (status, force_saved) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(
                    json!({
                        "content": renamed_base,
                        "baseUpdatedAt": "stale-base-ts",
                        "force": true,
                        "derivedUpdates": [{
                            "id": child_id,
                            "overlay": updated_overlay,
                            "baseUpdatedAt": "stale-child-ts"
                        }]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{force_saved}");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn test_validates_experimental_services_and_preferred_by_references() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    for mut bad_content in [
        {
            let mut c = sample_base_content();
            c["experimental"]["clash_api"]["external_ui_download_detour"] = json!("不存在出站");
            c
        },
        {
            let mut c = sample_base_content();
            c["services"][0]["domain_resolver"] = json!("不存在DNS");
            c
        },
        {
            let mut c = sample_base_content();
            c["route"]["rules"][0]["preferred_by"] = json!(["不存在节点组"]);
            c
        },
    ] {
        let _ = &mut bad_content;
        let (status, err) = create_tpl(
            &app,
            json!({
                "name": "非法全模块引用",
                "content": bad_content
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    }

    let _ = std::fs::remove_dir_all(dir);
}
