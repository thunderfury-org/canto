use super::*;
use crate::web::studio::model::{SourceKind, SourceStatus};
use serde_json::json;

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "canto_sources_{name}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn sample_source(id: &str) -> NodeSource {
    let mut source = NodeSource {
        id: id.to_string(),
        name: "manual".to_string(),
        kind: SourceKind::Manual,
        url: None,
        content: Some("vless://uuid@example.com:443#n".to_string()),
        status: SourceStatus::Active,
        last_updated: Some("2026-01-01T00:00:00Z".to_string()),
        last_error: None,
        node_count: 0,
        nodes: vec![json!({"type":"vless","tag":"n","server":"example.com","server_port":443})],
        exclude_protocols: Vec::new(),
        include_pattern: None,
        exclude_pattern: None,
        rename_rules: Vec::new(),
        prefix: None,
        custom_tags: Default::default(),
        refresh_interval_secs: None,
    };
    source.sync_counts();
    source
}

#[tokio::test]
async fn test_atomic_roundtrip() {
    let dir = temp_dir("roundtrip");
    let store = SourceStore::load(&dir).unwrap();
    assert!(store.list().await.is_empty());

    store.insert(sample_source("src_a")).await.unwrap();
    let path = dir.join("studio").join("sources.json");
    assert!(path.exists());
    let persisted = fs::read_to_string(&path).unwrap();
    assert!(persisted.contains("\"sources\""));
    assert!(persisted.contains("src_a"));

    let reloaded = SourceStore::load(&dir).unwrap();
    let listed = reloaded.list().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "src_a");
    assert_eq!(listed[0].node_count, 1);
    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_corrupt_file_is_backed_up() {
    let dir = temp_dir("corrupt");
    let path = dir.join("studio");
    fs::create_dir_all(&path).unwrap();
    let file = path.join("sources.json");
    fs::write(&file, "not-json").unwrap();
    let store = SourceStore::load(&dir).unwrap();
    assert!(store.list().await.is_empty());
    assert!(path.join("sources.json.bak").exists());
    fs::remove_dir_all(&dir).ok();
}

fn sample_template(id: &str) -> Template {
    Template {
        id: id.to_string(),
        name: "网关模板".to_string(),
        description: "tproxy".to_string(),
        updated_at: Some("2026-01-01T00:00:00Z".to_string()),
        base_template_id: None,
        overlay: None,
        content: json!({
            "node_groups": [{
                "type": "urltest",
                "tag": "香港节点",
                "outbounds": ["{(?i)(港|hk)}"]
            }],
            "policy_groups": [
                { "type": "direct", "tag": "direct" },
                {
                    "type": "selector",
                    "tag": "默认策略",
                    "outbounds": ["香港节点", "direct"]
                }
            ]
        }),
    }
}

#[tokio::test]
async fn test_template_directory_roundtrip() {
    let dir = temp_dir("templates");
    let store = TemplateStore::load(&dir).unwrap();
    assert!(store.list().await.is_empty());

    store.insert(sample_template("tpl_a")).await.unwrap();
    let target_dir = dir.join("studio").join("templates").join("tpl_a");
    assert!(target_dir.is_dir());
    assert!(target_dir.join("meta.json").is_file());
    assert!(target_dir.join("canto.node_groups.json").is_file());
    assert!(target_dir.join("canto.policy_groups.json").is_file());
    assert!(!target_dir.join("outbounds.json").exists());

    let persisted = fs::read_to_string(target_dir.join("canto.node_groups.json")).unwrap();
    assert!(persisted.contains("{(?i)(港|hk)}"));

    let reloaded = TemplateStore::load(&dir).unwrap();
    let listed = reloaded.list().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "tpl_a");
    assert_eq!(listed[0].name, "网关模板");
    assert_eq!(
        listed[0].content["node_groups"][0]["outbounds"][0],
        "{(?i)(港|hk)}"
    );

    assert!(reloaded.delete("tpl_a").await.unwrap());
    assert!(!target_dir.exists());
    assert!(reloaded.list().await.is_empty());

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_derived_template_persistence_reload_and_isolation() {
    let dir = temp_dir("derived_templates");
    let store = TemplateStore::load(&dir).unwrap();
    let base = sample_template("tpl_base");
    store.insert(base).await.unwrap();

    let mut modules = std::collections::BTreeMap::new();
    modules.insert("inbounds".to_string(), json!([]));
    modules.insert("endpoints".to_string(), json!([]));
    modules.insert("log".to_string(), json!({ "level": "debug" }));
    let derived = store
        .create_checked(
            "tpl_derived".to_string(),
            "OpenWrt 变体".to_string(),
            "shellcrash".to_string(),
            "2026-01-02T00:00:00Z".to_string(),
            Some("tpl_base".to_string()),
            Some(TemplateOverlay {
                modules,
                ..Default::default()
            }),
            None,
        )
        .await
        .unwrap();
    assert_eq!(derived.base_template_id.as_deref(), Some("tpl_base"));
    assert_eq!(derived.content["inbounds"], json!([]));
    assert_eq!(derived.content["log"]["level"], "debug");

    let derived_dir = dir.join("studio").join("templates").join("tpl_derived");
    assert!(derived_dir.join("meta.json").is_file());
    assert!(derived_dir.join("canto.overlay.json").is_file());
    assert!(!derived_dir.join("canto.node_groups.json").exists());
    assert!(!derived_dir.join("canto.policy_groups.json").exists());

    // Add corrupt/orphaned/depth>1 derived directories manually on disk:
    let tpl_root = dir.join("studio").join("templates");
    // 1. Missing base
    let orphan_dir = tpl_root.join("tpl_orphan");
    fs::create_dir_all(&orphan_dir).unwrap();
    fs::write(
        orphan_dir.join("meta.json"),
        r#"{"id":"tpl_orphan","name":"Orphan","baseTemplateId":"tpl_nonexistent"}"#,
    )
    .unwrap();
    fs::write(orphan_dir.join("canto.overlay.json"), r#"{"modules":{}}"#).unwrap();

    // 2. Depth > 1 (deriving from tpl_derived)
    let chain_dir = tpl_root.join("tpl_chain");
    fs::create_dir_all(&chain_dir).unwrap();
    fs::write(
        chain_dir.join("meta.json"),
        r#"{"id":"tpl_chain","name":"Chain","baseTemplateId":"tpl_derived"}"#,
    )
    .unwrap();
    fs::write(chain_dir.join("canto.overlay.json"), r#"{"modules":{}}"#).unwrap();

    // 3. Invalid overlay json
    let bad_overlay_dir = tpl_root.join("tpl_bad_overlay");
    fs::create_dir_all(&bad_overlay_dir).unwrap();
    fs::write(
        bad_overlay_dir.join("meta.json"),
        r#"{"id":"tpl_bad_overlay","name":"BadOverlay","baseTemplateId":"tpl_base"}"#,
    )
    .unwrap();
    fs::write(
        bad_overlay_dir.join("canto.overlay.json"),
        r#"{"unknown":1}"#,
    )
    .unwrap();

    // 4. Self-referential derived template
    let self_ref_dir = tpl_root.join("tpl_self_ref");
    fs::create_dir_all(&self_ref_dir).unwrap();
    fs::write(
        self_ref_dir.join("meta.json"),
        r#"{"id":"tpl_self_ref","name":"SelfRef","baseTemplateId":"tpl_self_ref"}"#,
    )
    .unwrap();
    fs::write(self_ref_dir.join("canto.overlay.json"), r#"{"modules":{}}"#).unwrap();

    // 5. Orphan canto.overlay.json without baseTemplateId
    let orphan_dir = tpl_root.join("tpl_orphan");
    fs::create_dir_all(&orphan_dir).unwrap();
    fs::write(
        orphan_dir.join("meta.json"),
        r#"{"id":"tpl_orphan","name":"Orphan"}"#,
    )
    .unwrap();
    fs::write(orphan_dir.join("canto.overlay.json"), r#"{"modules":{}}"#).unwrap();

    // Reload must succeed, isolate all 5 broken derived dirs, and restore base + valid derived
    let reloaded = TemplateStore::load(&dir).unwrap();
    let listed = reloaded.list().await;
    let ids: Vec<&str> = listed.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(listed.len(), 2, "got {ids:?}");
    assert!(reloaded.get("tpl_self_ref").await.is_none());
    assert!(reloaded.get("tpl_orphan").await.is_none());
    assert!(ids.contains(&"tpl_base"));
    assert!(ids.contains(&"tpl_derived"));
    let reloaded_derived = reloaded.get("tpl_derived").await.unwrap();
    assert_eq!(reloaded_derived.content["inbounds"], json!([]));
    assert_eq!(reloaded_derived.content["log"]["level"], "debug");
    assert_eq!(
        reloaded_derived.content["node_groups"][0]["tag"],
        "香港节点"
    );

    fs::remove_dir_all(&dir).ok();
}

fn sample_profile(id: &str) -> Profile {
    Profile {
        id: id.to_string(),
        name: "家庭网关".to_string(),
        description: "tproxy".to_string(),
        template_id: "tpl_a".to_string(),
        source_ids: vec!["src_a".to_string()],
        token: "tok_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        updated_at: Some("2026-01-01T00:00:00Z".to_string()),
        public_url: Some("http://example/sub/tok_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()),
    }
}

#[tokio::test]
async fn test_corrupt_profile_file_is_backed_up() {
    let dir = temp_dir("corrupt_profile");
    let path = dir.join("studio");
    fs::create_dir_all(&path).unwrap();
    let file = path.join("profiles.json");
    fs::write(&file, "not-json").unwrap();
    let store = ProfileStore::load(&dir).unwrap();
    assert!(store.list().await.is_empty());
    assert!(path.join("profiles.json.bak").exists());
    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_profile_file_roundtrip_strips_public_url() {
    let dir = temp_dir("profiles");
    let store = ProfileStore::load(&dir).unwrap();
    assert!(store.list().await.is_empty());

    store.insert(sample_profile("prof_a")).await.unwrap();
    let path = dir.join("studio").join("profiles.json");
    let persisted = fs::read_to_string(&path).unwrap();
    assert!(persisted.contains("profiles"));
    assert!(persisted.contains("prof_a"));
    assert!(persisted.contains("tok_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
    assert!(!persisted.contains("publicUrl"));

    let reloaded = ProfileStore::load(&dir).unwrap();
    let listed = reloaded.list().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "prof_a");
    assert_eq!(listed[0].template_id, "tpl_a");
    assert_eq!(listed[0].source_ids, vec!["src_a".to_string()]);
    assert_eq!(listed[0].public_url, None);

    // unbind_source refreshes updated_at when a source is removed
    let mut multi = sample_profile("prof_b");
    multi.token = "tok_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string();
    multi.source_ids = vec!["src_a".to_string(), "src_b".to_string()];
    multi.updated_at = Some("2020-01-01T00:00:00Z".to_string());
    store.insert(multi).await.unwrap();
    store.unbind_source("src_b").await.unwrap();
    let updated = store.get("prof_b").await.unwrap();
    assert_eq!(updated.source_ids, vec!["src_a".to_string()]);
    assert_ne!(updated.updated_at.as_deref(), Some("2020-01-01T00:00:00Z"));

    fs::remove_dir_all(&dir).ok();
}
