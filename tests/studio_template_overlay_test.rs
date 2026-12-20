mod studio_common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use canto::web::{WebState, create_app};
use serde_json::{Value, json};
use studio_common::{auth_req, json_body, test_settings, test_state};
use tower::ServiceExt;

#[tokio::test]
async fn test_derived_template_route_and_dns_overlay_canonical_suppress_preview_and_compile() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create base template with route scalars, route rules (including nested logical), and dns rules
    let base_body = json!({
        "name": "基础网关",
        "content": {
            "log": { "level": "warn" },
            "inbounds": [{ "type": "tun", "tag": "tun-in", "address": ["172.19.0.1/30"], "auto_route": true }],
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|hk)}"] }
            ],
            "policy_groups": [
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] },
                { "type": "direct", "tag": "直连" }
            ],
            "rule_sets": [
                { "tag": "cn", "type": "remote", "format": "binary", "url": "https://example.com/{tag}.srs" },
                { "tag": "ai", "type": "remote", "format": "binary", "url": "https://example.com/{tag}.srs" }
            ],
            "dns": {
                "servers": [
                    { "tag": "dns_direct", "type": "local" },
                    { "tag": "dns_proxy", "type": "https", "server": "1.1.1.1" }
                ],
                "final": "dns_direct",
                "rules": [
                    { "domain_keyword": ["stun."], "server": "dns_direct" },
                    { "rule_set": ["cn"], "server": "dns_direct" }
                ]
            },
            "route": {
                "final": "默认策略",
                "default_domain_resolver": { "server": "dns_direct", "client_subnet": "114.114.114.114" },
                "auto_detect_interface": true,
                "rules": [
                    { "action": "sniff" },
                    { "protocol": "dns", "action": "hijack-dns" },
                    {
                        "type": "logical",
                        "mode": "and",
                        "rules": [
                            { "network": "udp", "port": 443 }
                        ],
                        "action": "reject"
                    },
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

    // 2. Reject invalid route scalars, non-object rule items, and synthesized 1.14 reference violations
    for bad_overlay in [
        json!({ "route": { "scalars": { "rules": [] } } }),
        json!({ "route": { "scalars": { "auto_detect_interface": "yes" } } }),
        json!({ "dns": { "rules": { "prepend": ["not-an-object"] } } }),
        json!({ "route": { "scalars": { "final": "不存在的策略组" } } }),
        json!({ "route": { "rules": { "prepend": [{ "rule_set": ["missing_rs"], "outbound": "直连" }] } } }),
        json!({ "dns": { "rules": { "append": [{ "domain": ["example.com"], "server": "missing_dns" }] } } }),
    ] {
        let (status, err) = json_body(
            app.clone()
                .oneshot(auth_req(
                    "POST",
                    "/api/templates",
                    Body::from(
                        json!({
                            "name": "非法派生",
                            "baseTemplateId": base_id,
                            "overlay": bad_overlay
                        })
                        .to_string(),
                    ),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    }

    // 3. Create derived template using reordered keys in canonical suppress objects + route scalars
    let derived_body = json!({
        "name": "分支分流派生",
        "baseTemplateId": base_id,
        "overlay": {
            "modules": {},
            "route": {
                "scalars": {
                    "final": "直连",
                    "default_domain_resolver": "dns_proxy",
                    "auto_detect_interface": false
                },
                "rules": {
                    "prepend": [
                        { "wifi_ssid": ["OfficeWiFi"], "outbound": "默认策略" }
                    ],
                    "append": [
                        { "ip_is_private": true, "outbound": "直连" }
                    ],
                    "suppress": [
                        { "action": "hijack-dns", "protocol": "dns" },
                        {
                            "action": "reject",
                            "rules": [
                                { "port": 443, "network": "udp" }
                            ],
                            "mode": "and",
                            "type": "logical"
                        }
                    ]
                }
            },
            "dns": {
                "rules": {
                    "prepend": [
                        { "rule_set": ["ai"], "server": "dns_proxy" }
                    ],
                    "append": [
                        { "domain_suffix": ["internal.lan"], "server": "dns_direct" }
                    ],
                    "suppress": [
                        { "server": "dns_direct", "domain_keyword": ["stun."] }
                    ]
                }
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

    assert_eq!(derived_tpl["content"]["route"]["final"], "直连");
    assert_eq!(
        derived_tpl["content"]["route"]["default_domain_resolver"],
        "dns_proxy"
    );
    assert_eq!(
        derived_tpl["content"]["route"]["auto_detect_interface"],
        false
    );
    let route_rules = derived_tpl["content"]["route"]["rules"].as_array().unwrap();
    assert_eq!(route_rules.len(), 4);
    assert_eq!(route_rules[0]["wifi_ssid"], json!(["OfficeWiFi"]));
    assert_eq!(route_rules[1]["action"], "sniff");
    assert_eq!(route_rules[2]["rule_set"], json!(["cn"]));
    assert_eq!(route_rules[3]["ip_is_private"], true);

    let dns_rules = derived_tpl["content"]["dns"]["rules"].as_array().unwrap();
    assert_eq!(dns_rules.len(), 3);
    assert_eq!(dns_rules[0]["rule_set"], json!(["ai"]));
    assert_eq!(dns_rules[1]["rule_set"], json!(["cn"]));
    assert_eq!(dns_rules[2]["domain_suffix"], json!(["internal.lan"]));

    // Check disk persistence: only canto.overlay.json + meta.json
    let derived_dir = dir.join("studio").join("templates").join(&derived_id);
    assert!(derived_dir.join("canto.overlay.json").is_file());
    assert!(!derived_dir.join("route.json").exists());
    assert!(!derived_dir.join("dns.json").exists());
    let persisted_overlay: Value = serde_json::from_str(
        &std::fs::read_to_string(derived_dir.join("canto.overlay.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        persisted_overlay["route"]["rules"]["suppress"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // 4. Reorder/insert in base route.rules & modify stun rule in base dns.rules ->
    //    matched suppressions stay stable (no index shift), stale stun suppress safely ignored
    let mut updated_base = base_tpl["content"].clone();
    updated_base["route"]["rules"] = json!([
        { "clash_mode": "direct", "outbound": "直连" },
        { "rule_set": ["cn"], "outbound": "直连" },
        { "protocol": "dns", "action": "hijack-dns" },
        { "action": "sniff" },
        {
            "type": "logical",
            "mode": "and",
            "rules": [{ "network": "udp", "port": 443 }],
            "action": "reject"
        }
    ]);
    updated_base["dns"]["rules"] = json!([
        { "domain": ["extra.example"], "server": "dns_direct" },
        { "domain_keyword": ["stun."], "server": "dns_proxy" },
        { "rule_set": ["cn"], "server": "dns_direct" }
    ]);

    let (status, _) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(json!({ "content": updated_base }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, refreshed_derived) = json_body(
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
    let r_rules = refreshed_derived["content"]["route"]["rules"]
        .as_array()
        .unwrap();
    assert_eq!(r_rules.len(), 5);
    assert_eq!(r_rules[0]["wifi_ssid"], json!(["OfficeWiFi"]));
    assert_eq!(r_rules[1]["clash_mode"], "direct");
    assert_eq!(r_rules[2]["rule_set"], json!(["cn"]));
    assert_eq!(r_rules[3]["action"], "sniff");
    assert_eq!(r_rules[4]["ip_is_private"], true);

    let d_rules = refreshed_derived["content"]["dns"]["rules"]
        .as_array()
        .unwrap();
    assert_eq!(d_rules.len(), 5);
    assert_eq!(d_rules[0]["rule_set"], json!(["ai"]));
    assert_eq!(d_rules[1]["domain"], json!(["extra.example"]));
    assert_eq!(d_rules[2]["domain_keyword"], json!(["stun."]));
    assert_eq!(d_rules[2]["server"], "dns_proxy");
    assert_eq!(d_rules[3]["rule_set"], json!(["cn"]));
    assert_eq!(d_rules[4]["domain_suffix"], json!(["internal.lan"]));

    // 5. Profile compilation serves exact prepend + unsuppressed base + append & overridden scalars
    let (status, src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(
                    json!({
                        "name": "测试节点源",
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

    let (status, profile) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(
                    json!({
                        "name": "派生订阅",
                        "templateId": derived_id,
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
    let token = profile["token"].as_str().unwrap().to_string();

    let sub_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sub_resp.status(), StatusCode::OK);
    let (_, sub_json) = json_body(sub_resp).await;
    assert_eq!(sub_json["route"]["final"], "直连");
    assert_eq!(sub_json["route"]["default_domain_resolver"], "dns_proxy");
    assert_eq!(sub_json["route"]["auto_detect_interface"], false);
    assert_eq!(
        sub_json["route"]["rules"][0]["wifi_ssid"],
        json!(["OfficeWiFi"])
    );
    assert_eq!(sub_json["route"]["rules"][4]["ip_is_private"], true);
    assert_eq!(sub_json["dns"]["rules"][0]["rule_set"], json!(["ai"]));
    assert_eq!(
        sub_json["dns"]["rules"][4]["domain_suffix"],
        json!(["internal.lan"])
    );

    // 6. Draft overlay preview (clearing scalar via null + cleaning stale suppress)
    let (status, preview_res) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{derived_id}/preview"),
                Body::from(
                    json!({
                        "overlay": {
                            "route": {
                                "scalars": {
                                    "default_domain_resolver": null
                                }
                            },
                            "dns": {
                                "rules": {
                                    "prepend": [{ "rule_set": ["ai"], "server": "dns_proxy" }]
                                }
                            }
                        },
                        "sourceIds": [src_id]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview_res}");
    assert!(
        preview_res["config"]["route"]
            .get("default_domain_resolver")
            .is_none()
    );
    assert_eq!(preview_res["config"]["route"]["final"], "默认策略");
    assert_eq!(
        preview_res["config"]["dns"]["rules"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    // 7. Reload store from disk and detach -> materializes route.json & dns.json cleanly
    let reloaded_app = create_app(WebState::new(test_settings(), dir.clone()));
    let (status, detached) = json_body(
        reloaded_app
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
    assert!(!derived_dir.join("canto.overlay.json").exists());
    assert!(derived_dir.join("route.json").is_file());
    assert!(derived_dir.join("dns.json").is_file());
    assert_eq!(detached["content"]["route"]["final"], "直连");
    assert_eq!(
        detached["content"]["route"]["rules"]
            .as_array()
            .unwrap()
            .len(),
        5
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn test_derived_template_dns_servers_tag_merge_scalars_preview_and_compile() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create base template with DNS scalars and servers
    let base_body = json!({
        "name": "基础 DNS 网关",
        "content": {
            "policy_groups": [
                { "type": "selector", "tag": "默认策略", "outbounds": ["直连"] },
                { "type": "direct", "tag": "直连" }
            ],
            "dns": {
                "strategy": "prefer_ipv4",
                "disable_cache": false,
                "disable_expire": false,
                "reverse_mapping": true,
                "client_subnet": "114.114.114.114",
                "cache_capacity": 4096,
                "final": "dns_direct",
                "servers": [
                    { "tag": "dns_direct", "type": "local" },
                    { "tag": "dns_proxy", "type": "https", "server": "1.1.1.1", "detour": "默认策略", "domain_resolver": "dns_direct" },
                    { "tag": "dns_fakeip", "type": "fakeip", "inet4_range": "198.18.0.0/15", "inet6_range": "fc00::/18" },
                    { "tag": "dns_legacy", "type": "udp", "server": "8.8.8.8" }
                ],
                "rules": [
                    { "domain_suffix": ["cn"], "server": "dns_direct" }
                ]
            },
            "route": { "final": "默认策略" }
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

    // 2. Reject invalid dns scalars, invalid patch/add, duplicate tag with unsuppressed base, and broken 1.14 refs
    for bad_overlay in [
        json!({ "dns": { "scalars": { "servers": [] } } }),
        json!({ "dns": { "scalars": { "disable_cache": "yes" } } }),
        json!({ "dns": { "scalars": { "cache_capacity": -10 } } }),
        json!({ "dns": { "scalars": { "final": "dns_missing" } } }),
        json!({ "dns": { "servers": { "patch": { "dns_proxy": { "tag": "renamed" } } } } }),
        json!({ "dns": { "servers": { "add": [{ "tag": "dns_proxy", "type": "local" }] } } }),
        json!({ "dns": { "servers": { "add": [{ "tag": "dns_bad_detour", "type": "https", "server": "8.8.4.4", "detour": "不存在" }] } } }),
    ] {
        let (status, err) = json_body(
            app.clone()
                .oneshot(auth_req(
                    "POST",
                    "/api/templates",
                    Body::from(
                        json!({
                            "name": "非法 DNS 派生",
                            "baseTemplateId": base_id,
                            "overlay": bad_overlay
                        })
                        .to_string(),
                    ),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    }

    // 3. Create derived template with dns scalar overrides, patch (with null removal), suppress, and add
    let derived_body = json!({
        "name": "终端 DNS 派生",
        "baseTemplateId": base_id,
        "overlay": {
            "dns": {
                "scalars": {
                    "strategy": "ipv4_only",
                    "final": "dns_local",
                    "disable_cache": true,
                    "client_subnet": null,
                    "cache_capacity": 8192
                },
                "servers": {
                    "suppress": ["dns_legacy"],
                    "patch": {
                        "dns_fakeip": {
                            "inet4_range": "198.19.0.0/16",
                            "inet6_range": null
                        },
                        "dns_proxy": {
                            "server": "9.9.9.9"
                        }
                    },
                    "add": [
                        { "tag": "dns_local", "type": "dhcp", "interface": "eth0" }
                    ]
                }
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

    assert_eq!(derived_tpl["content"]["dns"]["strategy"], "ipv4_only");
    assert_eq!(derived_tpl["content"]["dns"]["final"], "dns_local");
    assert_eq!(derived_tpl["content"]["dns"]["disable_cache"], true);
    assert_eq!(derived_tpl["content"]["dns"]["reverse_mapping"], true);
    assert!(derived_tpl["content"]["dns"].get("client_subnet").is_none());
    assert_eq!(derived_tpl["content"]["dns"]["cache_capacity"], 8192);

    let servers = derived_tpl["content"]["dns"]["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 4);
    assert_eq!(servers[0]["tag"], "dns_direct");
    assert_eq!(servers[1]["tag"], "dns_proxy");
    assert_eq!(servers[1]["server"], "9.9.9.9");
    assert_eq!(servers[1]["detour"], "默认策略");
    assert_eq!(servers[1]["domain_resolver"], "dns_direct");
    assert_eq!(servers[2]["tag"], "dns_fakeip");
    assert_eq!(servers[2]["inet4_range"], "198.19.0.0/16");
    assert!(servers[2].get("inet6_range").is_none());
    assert_eq!(servers[3]["tag"], "dns_local");

    // 4. Updating unpatched fields in base server flows automatically to derived template
    let mut updated_base = base_tpl["content"].clone();
    updated_base["dns"]["servers"][1]["path"] = json!("/dns-query-v2");
    updated_base["dns"]["reverse_mapping"] = json!(false);
    let (status, _) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/templates/{base_id}"),
                Body::from(json!({ "content": updated_base }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, refreshed_derived) = json_body(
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
    assert_eq!(
        refreshed_derived["content"]["dns"]["reverse_mapping"],
        false
    );
    assert_eq!(
        refreshed_derived["content"]["dns"]["servers"][1]["path"],
        "/dns-query-v2"
    );
    assert_eq!(
        refreshed_derived["content"]["dns"]["servers"][1]["server"],
        "9.9.9.9"
    );

    // 5. Draft preview & subscription compilation reflect merged dns servers and scalars
    let (status, src) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(
                    json!({
                        "name": "DNS 编译源",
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
    assert_eq!(status, StatusCode::CREATED);
    let src_id = src["id"].as_str().unwrap().to_string();

    let (status, preview_res) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{derived_id}/preview"),
                Body::from(
                    json!({
                        "overlay": {
                            "dns": {
                                "scalars": { "strategy": "prefer_ipv6" },
                                "servers": {
                                    "suppress": ["dns_legacy"],
                                    "add": [{ "tag": "dns_legacy", "type": "local" }]
                                }
                            }
                        },
                        "sourceIds": [src_id]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview_res}");
    assert_eq!(preview_res["config"]["dns"]["strategy"], "prefer_ipv6");
    let preview_servers = preview_res["config"]["dns"]["servers"].as_array().unwrap();
    assert!(
        preview_servers
            .iter()
            .any(|s| s["tag"] == "dns_legacy" && s["type"] == "local")
    );

    let (status, profile) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/profiles",
                Body::from(
                    json!({
                        "name": "DNS 派生订阅",
                        "templateId": derived_id,
                        "sourceIds": [src_id]
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let token = profile["token"].as_str().unwrap().to_string();

    let sub_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sub_resp.status(), StatusCode::OK);
    let (_, sub_json) = json_body(sub_resp).await;
    assert_eq!(sub_json["dns"]["strategy"], "ipv4_only");
    assert_eq!(sub_json["dns"]["final"], "dns_local");
    assert_eq!(sub_json["dns"]["servers"].as_array().unwrap().len(), 4);
    assert_eq!(
        sub_json["dns"]["servers"][2]["inet4_range"],
        "198.19.0.0/16"
    );
    assert!(sub_json["dns"]["servers"][2].get("inet6_range").is_none());

    // 6. Reload from disk and detach -> materializes dns.json cleanly
    let derived_dir = dir.join("studio").join("templates").join(&derived_id);
    let reloaded_app = create_app(WebState::new(test_settings(), dir.clone()));
    let (status, detached) = json_body(
        reloaded_app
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
    assert!(!derived_dir.join("canto.overlay.json").exists());
    assert!(derived_dir.join("dns.json").is_file());
    assert_eq!(detached["content"]["dns"]["strategy"], "ipv4_only");
    assert_eq!(detached["content"]["dns"]["final"], "dns_local");
    assert_eq!(
        detached["content"]["dns"]["servers"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn test_preview_derived_template_with_unsaved_base_content() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let (status, base) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(
                    json!({
                        "name": "基础模板",
                        "content": {
                            "log": { "level": "warn" },
                            "policy_groups": [
                                { "type": "direct", "tag": "直连" },
                                { "type": "selector", "tag": "默认策略", "outbounds": ["直连"] }
                            ],
                            "dns": { "servers": [{ "tag": "dns_direct", "type": "local" }], "final": "dns_direct" },
                            "route": { "final": "默认策略", "rules": [{ "action": "sniff" }] }
                        }
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{base}");
    let base_id = base["id"].as_str().unwrap().to_string();

    let (status, child) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/templates",
                Body::from(
                    json!({
                        "name": "派生模板",
                        "baseTemplateId": base_id,
                        "overlay": {
                            "modules": {},
                            "route": {
                                "rules": {
                                    "append": [{ "ip_is_private": true, "outbound": "直连" }]
                                }
                            }
                        }
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{child}");
    let child_id = child["id"].as_str().unwrap().to_string();

    // Unsaved base draft adds "备用直连" and routes to it
    let mut unsaved_base = base["content"].clone();
    unsaved_base["log"] = json!({ "level": "debug" });
    unsaved_base["policy_groups"] = json!([
        { "type": "direct", "tag": "直连" },
        { "type": "direct", "tag": "备用直连" },
        { "type": "selector", "tag": "默认策略", "outbounds": ["直连", "备用直连"] }
    ]);

    let (status, preview) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{child_id}/preview"),
                Body::from(
                    json!({
                        "overlay": {
                            "route": {
                                "scalars": { "final": "备用直连" },
                                "rules": {
                                    "append": [{ "ip_is_private": true, "outbound": "备用直连" }]
                                }
                            }
                        },
                        "baseContent": unsaved_base,
                        "check": false
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["config"]["log"]["level"], "debug");
    assert_eq!(preview["config"]["route"]["final"], "备用直连");

    // Passing baseContent without overlay must be rejected with 400
    let (status, err_no_overlay) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{base_id}/preview"),
                Body::from(json!({ "baseContent": base["content"], "check": false }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err_no_overlay}");

    // Passing invalid baseContent with overlay must be rejected with 400
    let mut invalid_base = base["content"].clone();
    invalid_base["route"]["final"] = json!("不存在出站");
    let (status, err_bad_base) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/templates/{child_id}/preview"),
                Body::from(
                    json!({
                        "overlay": { "modules": {} },
                        "baseContent": invalid_base,
                        "check": false
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err_bad_base}");

    let _ = std::fs::remove_dir_all(dir);
}
