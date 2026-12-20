mod studio_common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use canto::web::create_app;
use serde_json::{Value, json};
use studio_common::{auth_req, json_body, spawn_feed_server, test_settings, test_state};
use tower::ServiceExt;

#[tokio::test]
async fn test_sources_crud_manual_and_persistence() {
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let unauthorized = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/sources")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let (status, listed) = json_body(
        app.clone()
            .oneshot(auth_req("GET", "/api/sources", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]));

    let create_body = json!({
        "name": "自建节点",
        "type": "manual",
        "content": "vless://11111111-1111-1111-1111-111111111111@hk.example.com:443?type=ws&security=tls&sni=hk.example.com&path=/ws#HK-VLESS"
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["name"], "自建节点");
    assert_eq!(created["type"], "manual");
    assert_eq!(created["status"], "active");
    assert_eq!(created["nodeCount"], 1);
    assert_eq!(created["nodes"][0]["type"], "vless");
    assert_eq!(created["nodes"][0]["tag"], "HK-VLESS");
    let id = created["id"].as_str().unwrap().to_string();

    let persisted = std::fs::read_to_string(dir.join("studio").join("sources.json")).unwrap();
    assert!(persisted.contains("HK-VLESS"));
    assert!(persisted.contains(&id));

    let update_body = json!({
        "name": "自建节点-改",
        "content": "trojan://secret@tw.example.com:443?security=tls&sni=tw.example.com#TW-Trojan"
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(update_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "自建节点-改");
    assert_eq!(updated["nodes"][0]["type"], "trojan");
    assert_eq!(updated["nodes"][0]["tag"], "TW-Trojan");

    let delete_res = app
        .clone()
        .oneshot(auth_req(
            "DELETE",
            &format!("/api/sources/{id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(delete_res.status(), StatusCode::NO_CONTENT);

    let (status, listed) = json_body(
        app.oneshot(auth_req("GET", "/api/sources", Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]));
}

#[tokio::test]
async fn test_sources_parse_mocked_subscription_and_keep_last_good() {
    let encoded = "dm1lc3M6Ly9leUoySWpvaU1pSXNJbkJ6SWpvaVZrMWxjM010TVNJc0ltRmtaQ0k2SW1ockxtVjRZVzF3YkdVdVkyOXRJaXdpY0c5eWRDSTZJalEwTXlJc0ltbGtJam9pTVRFeE1URXhNVEV0TVRFeE1TMHhNVEV4TFRFeE1URXRNVEV4TVRFeE1URXhNVEV4SWl3aVlXbGtJam9pTUNJc0ltNWxkQ0k2SW5keklpd2lkSGx3WlNJNkltNXZibVVpTENKMGJITWlPaUowYkhNaUxDSnpibWtpT2lKb2F5NWxlR0Z0Y0d4bExtTnZiU0o5CnNzOi8vWVdWekxUSTFOaTFuWTIwNmNHRnpjM2R2Y21RQDE5Mi4xNjguMTAwLjE6ODM4OCNTUy0xCnZsZXNzOi8vMTExMTExMTEtMTExMS0xMTExLTExMTEtMTExMTExMTExMTExQGhrLmV4YW1wbGUuY29tOjQ0Mz90eXBlPXRjcCZzZWN1cml0eT10bHMmc25pPWhrLmV4YW1wbGUuY29tI1ZMRVNTLTEKdHJvamFuOi8vc2VjcmV0QHR3LmV4YW1wbGUuY29tOjQ0Mz9zZWN1cml0eT10bHMmc25pPXR3LmV4YW1wbGUuY29tI1Ryb2phbi0xCmh5c3RlcmlhMjovL2h5MnBhc3NAanAuZXhhbXBsZS5jb206ODQ0Mz9zbmk9anAuZXhhbXBsZS5jb20jSFkyLTEK";
    let (url, feed) = spawn_feed_server(encoded).await;
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let create_body = json!({
        "name": "机场订阅",
        "type": "subscription",
        "url": url
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["status"], "active");
    assert_eq!(created["nodeCount"], 5);
    let types: Vec<&str> = created["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        ["vmess", "shadowsocks", "vless", "trojan", "hysteria2"]
    );
    let id = created["id"].as_str().unwrap().to_string();

    let persisted = std::fs::read_to_string(dir.join("studio").join("sources.json")).unwrap();
    assert!(persisted.contains("机场订阅"));
    assert!(persisted.contains("HY2-1"));

    let json_feed = json!([
        {"type":"vless","tag":"native-only","server":"a.example","server_port":443,"uuid":"u"},
        {"type":"direct","tag":"direct"}
    ])
    .to_string();
    *feed.inner.lock().unwrap() = (StatusCode::OK, json_feed);

    let (status, refreshed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(refreshed["nodeCount"], 1);
    assert_eq!(refreshed["nodes"][0]["tag"], "native-only");

    *feed.inner.lock().unwrap() = (StatusCode::BAD_GATEWAY, "upstream down".to_string());
    let (status, failed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(failed["status"], "error");
    assert_eq!(failed["nodeCount"], 1);
    assert_eq!(failed["nodes"][0]["tag"], "native-only");
    assert!(
        failed["lastError"].as_str().unwrap().contains("HTTP 502"),
        "{failed}"
    );

    let disk: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("studio").join("sources.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(disk["sources"][0]["nodes"][0]["tag"], "native-only");
    assert_eq!(disk["sources"][0]["status"], "error");
}

#[tokio::test]
async fn test_sources_parse_clash_yaml_subscription_and_persist() {
    let clash_yaml = r#"
port: 7890
proxies:
  - name: "Clash-SS"
    type: ss
    server: 192.168.1.1
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: "Clash-VMess"
    type: vmess
    server: hk.example.com
    port: 443
    uuid: 11111111-1111-1111-1111-111111111111
    network: ws
    tls: true
    servername: hk.example.com
    ws-opts:
      path: /ws
  - name: "Clash-VLESS"
    type: vless
    server: jp.example.com
    port: 443
    uuid: 22222222-2222-2222-2222-222222222222
    flow: xtls-rprx-vision
    servername: www.microsoft.com
    client-fingerprint: chrome
    reality-opts:
      public-key: PubReality
      short-id: ab
  - name: "Clash-Trojan"
    type: trojan
    server: tw.example.com
    port: 443
    password: pass
    sni: tw.example.com
  - name: "Clash-HY2"
    type: hysteria2
    server: jp.example.com
    port: 8443
    password: hy2pass
    ports: 10000-20000
    obfs: salamander
    obfs-password: obfs-secret
  - name: "Clash-Snell"
    type: snell
    server: 3.3.3.3
    port: 1234
    psk: secret
"#;
    let (url, feed) = spawn_feed_server(clash_yaml).await;
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    let create_body = json!({
        "name": "Clash机场订阅",
        "type": "subscription",
        "url": url
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["status"], "active");
    assert_eq!(created["nodeCount"], 5);

    let types: Vec<&str> = created["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        ["shadowsocks", "vmess", "vless", "trojan", "hysteria2"]
    );
    let id = created["id"].as_str().unwrap().to_string();

    let persisted = std::fs::read_to_string(dir.join("studio").join("sources.json")).unwrap();
    assert!(persisted.contains("Clash机场订阅"));
    assert!(persisted.contains("Clash-SS"));
    assert!(persisted.contains("PubReality"));
    assert!(!persisted.contains("Clash-Snell"));

    let updated_yaml = r#"
proxies:
  - name: "Clash-Only-One"
    type: trojan
    server: us.example.com
    port: 443
    password: singlepass
"#;
    *feed.inner.lock().unwrap() = (StatusCode::OK, updated_yaml.to_string());

    let (status, refreshed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(refreshed["nodeCount"], 1);
    assert_eq!(refreshed["nodes"][0]["tag"], "Clash-Only-One");

    *feed.inner.lock().unwrap() = (
        StatusCode::INTERNAL_SERVER_ERROR,
        "clash provider internal error".to_string(),
    );
    let (status, failed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(failed["status"], "error");
    assert_eq!(failed["nodeCount"], 1);
    assert_eq!(failed["nodes"][0]["tag"], "Clash-Only-One");

    let disk: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("studio").join("sources.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(disk["sources"][0]["nodes"][0]["tag"], "Clash-Only-One");
    assert_eq!(disk["sources"][0]["status"], "error");
}

#[tokio::test]
async fn test_update_source_subscription_only_refetches_when_url_changes() {
    let initial_feed = json!([
        { "type": "vless", "tag": "HK-Initial", "server": "hk.example.com", "server_port": 443, "uuid": "u1" }
    ])
    .to_string();
    let (url, feed) = spawn_feed_server(&initial_feed).await;
    let (state, _dir) = test_state(test_settings());
    let app = create_app(state);

    let create_body = json!({
        "name": "主力机场",
        "type": "subscription",
        "url": url,
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(feed.hit_count(), 1);
    assert_eq!(created["nodes"][0]["tag"], "HK-Initial");
    let id = created["id"].as_str().unwrap().to_string();

    let next_feed = json!([
        { "type": "vless", "tag": "HK-Upstream-Changed", "server": "hk2.example.com", "server_port": 443, "uuid": "u2" }
    ])
    .to_string();
    *feed.inner.lock().unwrap() = (StatusCode::OK, next_feed);

    // Updating metadata with the same normalized URL (padded with whitespace) must not refetch.
    let rename_same_url = json!({
        "name": "主力机场-改名",
        "type": "subscription",
        "url": format!("  {url}  "),
        "content": "",
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(rename_same_url.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(
        feed.hit_count(),
        1,
        "unchanged normalized url must not refetch"
    );
    assert_eq!(updated["name"], "主力机场-改名");
    assert_eq!(updated["url"], url);
    assert_eq!(updated["nodes"][0]["tag"], "HK-Initial");

    // Omitting url on metadata-only update must also skip refetch and keep raw nodes.
    let rename_only = json!({ "name": "主力机场-二次改名" });
    let (status, updated_again) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(rename_only.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated_again}");
    assert_eq!(feed.hit_count(), 1);
    assert_eq!(updated_again["name"], "主力机场-二次改名");
    assert_eq!(updated_again["nodes"][0]["tag"], "HK-Initial");

    // Changing the normalized URL must trigger a remote fetch and replace raw nodes.
    let changed_url = format!("{url}?v=2");
    let update_url_body = json!({
        "name": "主力机场-新地址",
        "type": "subscription",
        "url": changed_url,
    });
    let (status, refetched) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(update_url_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refetched}");
    assert_eq!(feed.hit_count(), 2);
    assert_eq!(refetched["url"], changed_url);
    assert_eq!(refetched["nodes"][0]["tag"], "HK-Upstream-Changed");

    // Explicit refresh endpoint always refetches even without URL changes.
    let refreshed_feed = json!([
        { "type": "trojan", "tag": "JP-Refreshed", "server": "jp.example.com", "server_port": 443, "password": "secret" }
    ])
    .to_string();
    *feed.inner.lock().unwrap() = (StatusCode::OK, refreshed_feed);
    let (status, explicit_refresh) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{explicit_refresh}");
    assert_eq!(feed.hit_count(), 3);
    assert_eq!(explicit_refresh["nodes"][0]["tag"], "JP-Refreshed");
}

#[tokio::test]
async fn test_update_source_manual_only_reparses_when_content_changes() {
    let (state, _dir) = test_state(test_settings());
    let app = create_app(state);

    let raw_uri = "vless://11111111-1111-1111-1111-111111111111@hk.example.com:443#HK-Parsed";
    let create_body = json!({
        "name": "自建专线",
        "type": "manual",
        "content": raw_uri,
        "nodes": [
            { "type": "vless", "tag": "HK-Seeded-Raw", "server": "hk.example.com", "server_port": 443 }
        ],
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["nodes"][0]["tag"], "HK-Seeded-Raw");
    let id = created["id"].as_str().unwrap().to_string();

    // Updating name while sending unchanged normalized content must preserve existing raw nodes.
    let rename_same_content = json!({
        "name": "自建专线-改名",
        "type": "manual",
        "url": "",
        "content": format!("  {raw_uri}  "),
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(rename_same_content.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "自建专线-改名");
    assert_eq!(
        updated["nodes"][0]["tag"], "HK-Seeded-Raw",
        "unchanged manual content must not reparse and overwrite raw nodes"
    );

    // Explicit refresh endpoint reparses manual content into raw nodes.
    let (status, refreshed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(refreshed["nodes"][0]["tag"], "HK-Parsed");

    // Changing manual content reparses and updates raw nodes.
    let changed_content = json!({
        "name": "自建专线-改内容",
        "type": "manual",
        "content": "trojan://secret@sg.example.com:443#SG-Trojan",
    });
    let (status, reparsed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(changed_content.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reparsed}");
    assert_eq!(reparsed["nodes"][0]["tag"], "SG-Trojan");

    // Clearing manual content or submitting invalid manual content returns 400 and preserves saved data.
    for bad_content in ["   ", "not-a-valid-node-definition"] {
        let bad_body = json!({
            "name": "不应落盘",
            "type": "manual",
            "content": bad_content,
        });
        let (status, err) = json_body(
            app.clone()
                .oneshot(auth_req(
                    "PUT",
                    &format!("/api/sources/{id}"),
                    Body::from(bad_body.to_string()),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    }

    let (status, fetched) = json_body(
        app.oneshot(auth_req(
            "GET",
            &format!("/api/sources/{id}"),
            Body::empty(),
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["name"], "自建专线-改内容");
    assert_eq!(fetched["nodes"][0]["tag"], "SG-Trojan");
}

#[tokio::test]
async fn test_source_filtering_rules_crud_and_remote_fetch_decoupling() {
    let raw_nodes_feed = json!([
        { "type": "vless", "tag": "HK-01", "server": "hk1.example.com", "server_port": 443, "uuid": "u1" },
        { "type": "vmess", "tag": "HK-02", "server": "hk2.example.com", "server_port": 443, "uuid": "u2" },
        { "type": "vless", "tag": "JP-01", "server": "jp.example.com", "server_port": 443, "uuid": "u3" },
    ])
    .to_string();
    let (url, feed) = spawn_feed_server(&raw_nodes_feed).await;
    let (state, _dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create source
    let create_body = json!({
        "name": "主力机场",
        "type": "subscription",
        "url": url,
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(feed.hit_count(), 1);
    let id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["nodes"].as_array().unwrap().len(), 3);

    // 2. Updating filter rules must not trigger remote fetch
    let update_rules = json!({
        "name": "主力机场",
        "type": "subscription",
        "url": url,
        "excludeProtocols": ["vmess"],
        "includePattern": "(?i)hk",
        "excludePattern": "(?i)01",
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(update_rules.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(
        feed.hit_count(),
        1,
        "saving filter rules must not refetch upstream URL"
    );
    assert_eq!(
        updated["nodes"].as_array().unwrap().len(),
        3,
        "raw nodes must remain intact"
    );
    assert_eq!(updated["excludeProtocols"], json!(["vmess"]));
    assert_eq!(updated["includePattern"], "hk");
    assert_eq!(updated["excludePattern"], "01");

    // 3. GET /api/sources/{id} returns complete raw nodes and filter fields
    let (status, fetched) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/sources/{id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["nodes"].as_array().unwrap().len(), 3);
    assert_eq!(fetched["excludeProtocols"], json!(["vmess"]));
    assert_eq!(fetched["includePattern"], "hk");

    // 4. Updating with invalid regex returns 400 and preserves existing saved rules
    let bad_regex = json!({
        "includePattern": "(?i)(hk",
    });
    let (status, err_resp) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(bad_regex.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        err_resp["error"]
            .as_str()
            .unwrap()
            .contains("invalid include regex")
    );

    // Unsupported lookahead regex also returns 400
    let lookahead_regex = json!({
        "excludePattern": "^(?!.*(官网)).*",
    });
    let (status, err_resp2) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(lookahead_regex.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        err_resp2["error"]
            .as_str()
            .unwrap()
            .contains("invalid exclude regex")
    );

    // Unsupported backreference regex also returns 400
    let backref_regex = json!({
        "includePattern": r"(a)\1",
    });
    let (status, err_resp3) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(backref_regex.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        err_resp3["error"]
            .as_str()
            .unwrap()
            .contains("invalid include regex")
    );

    // Verify saved data was not polluted
    let (status, unpolluted) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/sources/{id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unpolluted["includePattern"], "hk");

    // 5. Filtering all nodes (effective count = 0) is allowed to save
    let filter_all = json!({
        "excludeProtocols": ["vless", "vmess"],
    });
    let (status, saved_all_filtered) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{id}"),
                Body::from(filter_all.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved_all_filtered}");
    assert_eq!(
        saved_all_filtered["excludeProtocols"],
        json!(["vless", "vmess"])
    );
}

#[tokio::test]
async fn test_source_rename_rules_and_prefix_pipeline_crud_and_compilation() {
    let raw_nodes_feed = json!([
        { "type": "vmess", "tag": "HK-01 [官网]", "server": "1.1.1.1", "server_port": 443, "uuid": "u1" }, // filtered by protocol
        { "type": "vless", "tag": "HK-01", "server": "2.2.2.2", "server_port": 443, "uuid": "u2" },        // effective -> [主力] 香港 01
        { "type": "vless", "tag": "HK-02", "server": "3.3.3.3", "server_port": 443, "uuid": "u3" },        // effective -> [主力] 香港 01-2
        { "type": "vless", "tag": "HK-03", "server": "4.4.4.4", "server_port": 443, "uuid": "u4" },        // effective -> [主力] 香港 01-3
        { "type": "vless", "tag": "JP-01", "server": "5.5.5.5", "server_port": 443, "uuid": "u5" },        // filtered by include pattern
    ])
    .to_string();
    let (url, feed) = spawn_feed_server(&raw_nodes_feed).await;
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create subscription source
    let create_body = json!({
        "name": "主力机场",
        "type": "subscription",
        "url": url,
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(feed.hit_count(), 1);
    let src_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["nodes"].as_array().unwrap().len(), 5);

    // 2. Update with filtering, rename rules (sequence, $1, fallback), and prefix with trailing spaces
    let update_body = json!({
        "name": "主力机场",
        "type": "subscription",
        "url": url,
        "excludeProtocols": ["vmess"],
        "includePattern": "(?i)hk",
        "renameRules": [
            // Rule 1: capture group $1
            { "pattern": r"(?i)hk-(\d+)", "replacement": "香港 $1" },
            // Rule 2: rename 02 and 03 to 01 to induce duplicate collision
            { "pattern": "0[23]", "replacement": "01" },
            // Rule 3: blank replacement fallback check
            { "pattern": ".*", "replacement": "   " }
        ],
        "prefix": "[主力] ",
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{src_id}"),
                Body::from(update_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(
        feed.hit_count(),
        1,
        "saving rename rules and prefix must not refetch remote URL"
    );
    assert_eq!(
        updated["nodes"].as_array().unwrap().len(),
        5,
        "raw nodes must remain intact"
    );
    assert_eq!(updated["prefix"], "[主力] ");
    assert_eq!(updated["renameRules"].as_array().unwrap().len(), 3);

    // Verify GET persistence
    let (status, fetched) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/sources/{src_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["prefix"], "[主力] ");
    assert_eq!(fetched["renameRules"][0]["pattern"], r"hk-(\d+)");

    // 3. Test invalid regex syntax handling (400 Bad Request)
    for bad_pat in ["(?i)(hk", "^(?!.*(官网)).*", r"(a)\1", "", "   "] {
        let bad_req = json!({
            "renameRules": [{ "pattern": bad_pat, "replacement": "x" }]
        });
        let (status, err) = json_body(
            app.clone()
                .oneshot(auth_req(
                    "PUT",
                    &format!("/api/sources/{src_id}"),
                    Body::from(bad_req.to_string()),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "pattern {bad_pat} should be rejected with 400: {err}"
        );
    }

    // 4. Create Template & Profile to verify compilation uses final disambiguated tags
    let template_body = json!({
        "name": "清洗测试模板",
        "content": {
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港分组", "直连"] }
            ],
            "node_groups": [
                { "type": "urltest", "tag": "香港分组", "outbounds": ["{(?i)香港}"] }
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

    let profile_body = json!({
        "name": "测试订阅",
        "templateId": tpl_id,
        "sourceIds": [src_id.clone()],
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

    // Compile subscription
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

    // Outbound node group must contain the disambiguated final tags
    let hk_group = outbounds.iter().find(|o| o["tag"] == "香港分组").unwrap();
    assert_eq!(
        hk_group["outbounds"],
        json!(["[主力] 香港 01", "[主力] 香港 01-2", "[主力] 香港 01-3"])
    );

    // Concrete outbounds in compiled config must have the final disambiguated tags
    assert!(outbounds.iter().any(|o| o["tag"] == "[主力] 香港 01"));
    assert!(outbounds.iter().any(|o| o["tag"] == "[主力] 香港 01-2"));
    assert!(outbounds.iter().any(|o| o["tag"] == "[主力] 香港 01-3"));
    assert!(!outbounds.iter().any(|o| o["tag"] == "HK-01"));

    // 5. Test refresh: newly fetched nodes still undergo pipeline rules
    let refreshed_feed = json!([
        { "type": "vless", "tag": "HK-10", "server": "10.0.0.1", "server_port": 443, "uuid": "u10" },
        { "type": "vless", "tag": "HK-11", "server": "11.0.0.1", "server_port": 443, "uuid": "u11" },
    ])
    .to_string();
    *feed.inner.lock().unwrap() = (StatusCode::OK, refreshed_feed);

    let (status, refreshed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{src_id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(feed.hit_count(), 2);
    assert_eq!(refreshed["nodes"][0]["tag"], "HK-10");

    let resp_refreshed = app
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
    assert_eq!(resp_refreshed.status(), StatusCode::OK);
    let compiled_refreshed: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp_refreshed.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    let outbounds_refreshed = compiled_refreshed["outbounds"].as_array().unwrap();
    let hk_group_refreshed = outbounds_refreshed
        .iter()
        .find(|o| o["tag"] == "香港分组")
        .unwrap();
    assert_eq!(
        hk_group_refreshed["outbounds"],
        json!(["[主力] 香港 10", "[主力] 香港 11"])
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn test_source_single_node_custom_rename_crud_refresh_and_compilation() {
    let raw_nodes_feed = json!([
        { "type": "vless", "tag": "HK-01", "server": "1.1.1.1", "server_port": 443, "uuid": "u1" },
        { "type": "vless", "tag": "HK-02", "server": "2.2.2.2", "server_port": 443, "uuid": "u2" },
        { "type": "vless", "tag": "HK-03", "server": "3.3.3.3", "server_port": 443, "uuid": "u3" },
    ])
    .to_string();
    let (url, feed) = spawn_feed_server(&raw_nodes_feed).await;
    let (state, dir) = test_state(test_settings());
    let app = create_app(state);

    // 1. Create subscription source
    let create_body = json!({
        "name": "自定义改名测试源",
        "type": "subscription",
        "url": url,
    });
    let (status, created) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                "/api/sources",
                Body::from(create_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(feed.hit_count(), 1);
    let src_id = created["id"].as_str().unwrap().to_string();

    // 2. Update with renameRules, prefix, and customTags (including override, blank fallback, and stale tag)
    let update_body = json!({
        "name": "自定义改名测试源",
        "type": "subscription",
        "url": url,
        "renameRules": [
            { "pattern": r"(?i)hk-(\d+)", "replacement": "香港 $1" }
        ],
        "prefix": "[专线] ",
        "customTags": {
            "HK-01": "香港VIP 01",
            "HK-03": "   ", // blank -> should be pruned and fall back to batch regex
            "HK-Old-Missing": "已下线节点" // stale tag -> preserved in storage
        }
    });
    let (status, updated) = json_body(
        app.clone()
            .oneshot(auth_req(
                "PUT",
                &format!("/api/sources/{src_id}"),
                Body::from(update_body.to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    // Network was not hit during pure rule update
    assert_eq!(feed.hit_count(), 1);

    assert_eq!(updated["customTags"]["HK-01"], "香港VIP 01");
    assert_eq!(updated["customTags"]["HK-Old-Missing"], "已下线节点");
    assert!(updated["customTags"].get("HK-03").is_none());

    // 3. GET /api/sources/{src_id} roundtrip persistence check
    let (status, fetched) = json_body(
        app.clone()
            .oneshot(auth_req(
                "GET",
                &format!("/api/sources/{src_id}"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["customTags"]["HK-01"], "香港VIP 01");
    assert_eq!(fetched["customTags"]["HK-Old-Missing"], "已下线节点");

    // 4. Create template and profile to test compilation consuming the pipeline result
    let template_body = json!({
        "name": "Custom Tag Template",
        "content": {
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港分组", "直连"] }
            ],
            "node_groups": [
                { "type": "urltest", "tag": "香港分组", "outbounds": ["{(?i)香港}"] }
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
    let tpl_id = template["id"].as_str().unwrap().to_string();

    let profile_body = json!({
        "name": "Custom Tag Profile",
        "templateId": tpl_id,
        "sourceIds": [src_id]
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
    assert_eq!(status, StatusCode::CREATED, "{profile}");
    let token = profile["token"].as_str().unwrap().to_string();

    // 5. Compile profile and verify final tags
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
    let group = outbounds.iter().find(|o| o["tag"] == "香港分组").unwrap();
    assert_eq!(
        group["outbounds"],
        json!([
            "[专线] 香港 02",    // batch regex + prefix
            "[专线] 香港 03",    // blank custom fallback -> batch regex + prefix
            "[专线] 香港VIP 01"  // custom override + prefix (sorted alphabetically in node group)
        ])
    );

    // 6. Refresh source: verify customTags is preserved even with stale tag
    let (status, refreshed) = json_body(
        app.clone()
            .oneshot(auth_req(
                "POST",
                &format!("/api/sources/{src_id}/refresh"),
                Body::empty(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(feed.hit_count(), 2);
    assert_eq!(refreshed["customTags"]["HK-01"], "香港VIP 01");
    assert_eq!(refreshed["customTags"]["HK-Old-Missing"], "已下线节点");

    let _ = std::fs::remove_dir_all(dir);
}
