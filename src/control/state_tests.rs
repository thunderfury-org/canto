use super::*;
use crate::control::protocol::{RefreshTrigger, ScheduleMode};

fn make_handle() -> (GatewayControlHandle, mpsc::Receiver<GatewayCommand>) {
    GatewayControlHandle::new(InitialStatusConfig {
        locator: SourceLocator::parse("https://example.com/sub").unwrap(),
        startup_source: StartupLoadSource::Live,
        startup_fallback_error: None,
        source_interval: Some(Duration::from_secs(3600)),
        cn_ip: InitialCnIpStatusConfig {
            enabled: true,
            disabled_reason: None,
            configured_sources: vec!["https://mirror1.example/cn.txt".to_string()],
            active_source_url: Some("https://mirror1.example/cn.txt".to_string()),
            cidr_count: 10,
            updated_at_unix: Some(1_767_225_600),
            downloaded_on_startup: true,
            startup_note: None,
            interval: Some(Duration::from_secs(7 * 86_400)),
        },
    })
}

async fn wait_for_subscribers<R: RefreshSlotResponse>(
    handle: &GatewayControlHandle,
    expected: usize,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while handle.inflight_subscriber_count::<R>() < expected {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {expected} inflight subscribers"
        );
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn test_singleflight_coalesces_manual_and_auto_refreshes() {
    let (handle, mut cmd_rx) = make_handle();
    let h1 = handle.clone();
    let h2 = handle.clone();

    let t1 = tokio::spawn(async move { h1.refresh_source(false).await });
    let GatewayCommand::RefreshSource { guard, .. } = cmd_rx.recv().await.unwrap() else {
        panic!("expected RefreshSource");
    };
    assert!(handle.snapshot().source.in_flight);
    assert!(handle.next_source_deadline().is_none());

    let t2 = tokio::spawn(async move { h2.refresh_source(false).await });
    wait_for_subscribers::<RefreshTriggerResponse>(&handle, 2).await;
    assert!(cmd_rx.try_recv().is_err());

    guard.complete(Ok(RefreshTriggerResponse {
        status: RefreshStatus::NotModified,
        message: "HTTP 304".to_string(),
        restarted_sing_box: false,
        sing_box_pid: Some(1234),
        source: "https://example.com/sub".to_string(),
    }));

    let r1 = t1.await.unwrap().unwrap();
    let r2 = t2.await.unwrap().unwrap();
    assert_eq!(r1.status, RefreshStatus::NotModified);
    assert_eq!(r2.status, RefreshStatus::NotModified);
    assert!(!handle.snapshot().source.in_flight);
    assert!(handle.next_source_deadline().is_some());
}

#[tokio::test]
async fn test_dropped_guard_wakes_waiters_as_process_error_and_clears_inflight() {
    let (handle, _cmd_rx) = make_handle();
    let guard = handle.begin_auto_refresh().unwrap();
    assert!(handle.snapshot().source.in_flight);

    let waiter = {
        let h = handle.clone();
        tokio::spawn(async move { h.refresh_source(false).await })
    };
    wait_for_subscribers::<RefreshTriggerResponse>(&handle, 1).await;
    drop(guard);

    let err = waiter.await.unwrap().unwrap_err();
    assert!(matches!(err, CantoError::Process(_)), "{err:?}");
    assert!(err.to_string().contains("interrupted"));
    assert!(!handle.snapshot().source.in_flight);
}

#[tokio::test]
async fn test_force_waits_for_non_force_then_dispatches() {
    let (handle, mut cmd_rx) = make_handle();
    let guard = handle.begin_auto_refresh().unwrap();

    let h = handle.clone();
    let waiter = tokio::spawn(async move { h.refresh_source(true).await });
    wait_for_subscribers::<RefreshTriggerResponse>(&handle, 1).await;
    assert!(cmd_rx.try_recv().is_err());

    guard.complete(Ok(RefreshTriggerResponse {
        status: RefreshStatus::NotModified,
        message: "304".to_string(),
        restarted_sing_box: false,
        sing_box_pid: Some(10),
        source: "https://example.com/sub".to_string(),
    }));

    let GatewayCommand::RefreshSource {
        force,
        guard: forced_guard,
    } = cmd_rx.recv().await.unwrap()
    else {
        panic!("expected RefreshSource");
    };
    assert!(force);
    forced_guard.complete(Ok(RefreshTriggerResponse {
        status: RefreshStatus::Applied,
        message: "applied".to_string(),
        restarted_sing_box: true,
        sing_box_pid: Some(20),
        source: "https://example.com/sub".to_string(),
    }));

    let res = waiter.await.unwrap().unwrap();
    assert_eq!(res.status, RefreshStatus::Applied);
    assert_eq!(res.sing_box_pid, Some(20));

    handle.record_refresh_outcome(
        RefreshTrigger::Manual,
        RefreshStatus::Applied,
        "applied",
        Instant::now(),
        1_767_225_600,
    );
    let snap = handle.snapshot();
    assert_eq!(snap.source.schedule_mode, ScheduleMode::Periodic);
    assert_eq!(snap.source.last_outcome, Some(RefreshStatus::Applied));
    assert_eq!(
        snap.source.last_applied_at.as_deref(),
        Some("2026-01-01T00:00:00Z")
    );
}

#[tokio::test]
async fn test_cn_ip_singleflight_is_independent_and_supports_force() {
    let (handle, mut cmd_rx) = make_handle();
    let source_guard = handle.begin_auto_refresh().unwrap();
    assert!(handle.next_source_deadline().is_none());
    assert!(handle.next_cn_ip_deadline().is_some());

    // Source in-flight must NOT block cn_ip refresh dispatch.
    let h1 = handle.clone();
    let h2 = handle.clone();
    let h_force = handle.clone();
    let t1 = tokio::spawn(async move { h1.refresh_cn_ip(false).await });
    let GatewayCommand::RefreshCnIp {
        force: f1,
        guard: cn_guard,
    } = cmd_rx.recv().await.unwrap()
    else {
        panic!("expected RefreshCnIp");
    };
    assert!(!f1);
    assert!(handle.snapshot().cn_ip.in_flight);
    assert!(handle.next_cn_ip_deadline().is_none());

    let t2 = tokio::spawn(async move { h2.refresh_cn_ip(false).await });
    wait_for_subscribers::<CnIpRefreshTriggerResponse>(&handle, 2).await;
    let tf = tokio::spawn(async move { h_force.refresh_cn_ip(true).await });
    wait_for_subscribers::<CnIpRefreshTriggerResponse>(&handle, 3).await;
    assert!(cmd_rx.try_recv().is_err());

    cn_guard.complete(Ok(CnIpRefreshTriggerResponse {
        status: RefreshStatus::NotModified,
        message: "304".to_string(),
        updated_nft: false,
        cidr_count: 10,
        active_source_url: Some("https://mirror1.example/cn.txt".to_string()),
    }));
    assert_eq!(
        t1.await.unwrap().unwrap().status,
        RefreshStatus::NotModified
    );
    assert_eq!(
        t2.await.unwrap().unwrap().status,
        RefreshStatus::NotModified
    );

    // Forced call re-dispatches after non-force finishes.
    let GatewayCommand::RefreshCnIp {
        force: f2,
        guard: cn_guard_force,
    } = cmd_rx.recv().await.unwrap()
    else {
        panic!("expected forced RefreshCnIp");
    };
    assert!(f2);
    drop(cn_guard_force);
    let err = tf.await.unwrap().unwrap_err();
    assert!(matches!(err, CantoError::Process(_)), "{err:?}");
    assert!(!handle.snapshot().cn_ip.in_flight);
    assert!(handle.snapshot().source.in_flight);

    drop(source_guard);
    assert!(!handle.snapshot().source.in_flight);
}

#[tokio::test]
async fn test_cn_ip_disabled_snapshot_and_rejected_refresh() {
    let (handle, mut cmd_rx) = GatewayControlHandle::new(InitialStatusConfig {
        locator: SourceLocator::parse("https://example.com/sub").unwrap(),
        startup_source: StartupLoadSource::Live,
        startup_fallback_error: None,
        source_interval: None,
        cn_ip: InitialCnIpStatusConfig::disabled(
            vec!["https://mirror1.example/cn.txt".to_string()],
            "network.bypass_cn is false",
        ),
    });
    let snap = handle.snapshot();
    assert!(!snap.cn_ip.enabled);
    assert_eq!(snap.cn_ip.cidr_count, 0);
    assert_eq!(snap.cn_ip.schedule_mode, ScheduleMode::Disabled);
    assert!(handle.next_cn_ip_deadline().is_none());
    assert!(handle.begin_auto_cn_ip_refresh().is_none());

    let err = handle.refresh_cn_ip(false).await.unwrap_err().to_string();
    assert!(err.contains("bypass_cn"), "{err}");
    assert!(cmd_rx.try_recv().is_err());
}

#[test]
fn test_sighup_outcome_updates_observability_without_touching_schedule() {
    let (handle, _cmd_rx) = make_handle();
    let t0 = Instant::now();
    // Put cn_ip schedule into BackoffRetry first.
    handle.record_cn_ip_outcome(
        RefreshTrigger::Periodic,
        &CnIpRefreshOutcomeRecord {
            status: RefreshStatus::Failed,
            reason: "mirror down".to_string(),
            cidr_count: 10,
            active_source_url: None,
            update_active_source: false,
        },
        t0,
        1_767_225_600,
    );
    let before = handle.snapshot().cn_ip;
    assert_eq!(before.schedule_mode, ScheduleMode::BackoffRetry);
    assert_eq!(before.consecutive_failures, 1);
    let deadline_before = handle.next_cn_ip_deadline();

    // SIGHUP Applied updates trigger, outcome, applied timestamp, cidr_count, and active_source_url,
    // without touching schedule_mode, consecutive_failures, next_refresh_at, or deadline.
    handle.record_cn_ip_outcome(
        RefreshTrigger::Sighup,
        &CnIpRefreshOutcomeRecord {
            status: RefreshStatus::Applied,
            reason: "reloaded from disk".to_string(),
            cidr_count: 42,
            active_source_url: None,
            update_active_source: true,
        },
        t0 + Duration::from_secs(10),
        1_767_225_610,
    );
    let after = handle.snapshot().cn_ip;
    assert_eq!(after.last_trigger, Some(RefreshTrigger::Sighup));
    assert_eq!(after.last_outcome, Some(RefreshStatus::Applied));
    assert_eq!(after.cidr_count, 42);
    assert!(after.active_source_url.is_none());
    assert_eq!(
        after.last_applied_at.as_deref(),
        Some("2026-01-01T00:00:10Z")
    );
    assert_eq!(after.schedule_mode, ScheduleMode::BackoffRetry);
    assert_eq!(after.consecutive_failures, 1);
    assert_eq!(after.next_refresh_at, before.next_refresh_at);
    assert_eq!(handle.next_cn_ip_deadline(), deadline_before);
}
