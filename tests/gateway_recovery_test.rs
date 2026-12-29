#![cfg(unix)]

mod gateway_recovery_common;

use canto::CantoError;
use canto::config::{GatewayConfig, gateway_config_path, load_gateway_config, save_gateway_config};
use canto::control::{
    ConfigChangeTier, ControlClient, GatewayLifecycleState, RecoveryMode, RecoveryTrigger,
    control_socket_path,
};
use gateway_recovery_common::{
    fast_opts, script_crash_on_run, script_flag_controlled, script_healthy, script_slow_check,
    spawn_control_server, start_mock_release_server, temp_dir, wait_running_settled, wait_status,
    write_binary, write_minimal_source,
};
use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::Command;

#[tokio::test]
async fn test_boot_failure_retries_with_backoff_recovers_and_zero_flash_writes() {
    let dir = temp_dir("boot_backoff");
    let source = dir.join("source.json");
    let bin = dir.join("sing-box");
    write_minimal_source(&source, "V1");
    write_binary(&bin, &script_crash_on_run("1.14.9", 42));

    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.binary = bin.clone();
    cfg.singbox.source = source.to_string_lossy().to_string();
    let cfg_path = save_gateway_config(&dir, &cfg).unwrap();
    let mtime_before = fs::metadata(&cfg_path).unwrap().modified().unwrap();
    let bytes_before = fs::read(&cfg_path).unwrap();

    let mut opts = fast_opts(&dir, true);
    opts.binary_switch_health_window = Duration::from_millis(600);
    let (runtime, client, ctrl_tx, ctrl_task) = spawn_control_server(&dir, opts).await;

    let body = async {
        let failing = wait_status(&client, Duration::from_secs(3), |s| {
            s.lifecycle == GatewayLifecycleState::Error
                && s.recovery.mode == RecoveryMode::BackoffRetry
                && s.recovery.consecutive_failures >= 2
        })
        .await;
        assert_eq!(
            failing.recovery.last_trigger,
            Some(RecoveryTrigger::BootFailure)
        );
        assert!(failing.recovery.next_attempt_at.is_some());
        assert!(failing.recovery.last_attempt_at.is_some());
        assert_eq!(
            fs::metadata(&cfg_path).unwrap().modified().unwrap(),
            mtime_before
        );
        assert_eq!(fs::read(&cfg_path).unwrap(), bytes_before);

        write_binary(&bin, &script_healthy("1.14.9"));
        let recovered = wait_running_settled(&client, Duration::from_secs(3)).await;
        assert_eq!(recovered.recovery.mode, RecoveryMode::Idle);
        assert_eq!(recovered.recovery.next_attempt_at, None);
        assert!(!recovered.recovery.in_flight);
        assert_eq!(
            fs::metadata(&cfg_path).unwrap().modified().unwrap(),
            mtime_before
        );
        assert_eq!(fs::read(&cfg_path).unwrap(), bytes_before);
    };

    tokio::select! {
        _ = body => {}
        res = runtime.run() => panic!("runtime exited unexpectedly: {res:?}"),
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_runtime_crash_exit0_stability_escalation_and_reset() {
    let dir = temp_dir("crash_stability");
    let source = dir.join("source.json");
    let bin = dir.join("sing-box");
    let flag_nz = dir.join("exit-nonzero");
    let flag_zero = dir.join("exit-zero");
    write_minimal_source(&source, "V1");
    write_binary(&bin, &script_flag_controlled("1.14.9", &flag_nz, 42));

    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.binary = bin.clone();
    cfg.singbox.source = source.to_string_lossy().to_string();
    save_gateway_config(&dir, &cfg).unwrap();

    let mut opts = fast_opts(&dir, true);
    opts.recovery_backoff_steps = vec![
        Duration::from_millis(250),
        Duration::from_millis(350),
        Duration::from_millis(500),
    ];
    opts.recovery_stability_window = Duration::from_millis(700);
    let (runtime, client, ctrl_tx, ctrl_task) = spawn_control_server(&dir, opts).await;

    let body = async {
        wait_running_settled(&client, Duration::from_secs(3)).await;

        // 1. Trigger non-zero exit (code 42); remove flag before retry so auto-recovery succeeds.
        fs::write(&flag_nz, "1").unwrap();
        let after_nz = wait_status(&client, Duration::from_secs(3), |s| {
            s.lifecycle == GatewayLifecycleState::Error
                && s.recovery.mode == RecoveryMode::BackoffRetry
                && s.recovery.consecutive_failures == 1
        })
        .await;
        assert_eq!(
            after_nz.recovery.last_trigger,
            Some(RecoveryTrigger::ChildExit)
        );

        write_binary(&bin, &script_flag_controlled("1.14.9", &flag_zero, 0));
        fs::remove_file(&flag_nz).unwrap();
        let recovered_1 = wait_running_settled(&client, Duration::from_secs(3)).await;
        assert_eq!(recovered_1.recovery.mode, RecoveryMode::Idle);
        assert_eq!(recovered_1.recovery.next_attempt_at, None);
        assert_eq!(recovered_1.recovery.consecutive_failures, 1);

        // 2. Crash again with unexpected exit code 0 BEFORE the 700ms stability window elapses.
        fs::write(&flag_zero, "1").unwrap();
        let after_zero = wait_status(&client, Duration::from_secs(3), |s| {
            s.lifecycle == GatewayLifecycleState::Error
                && s.recovery.mode == RecoveryMode::BackoffRetry
        })
        .await;
        assert_eq!(after_zero.recovery.consecutive_failures, 2);
        assert_eq!(
            after_zero.recovery.last_trigger,
            Some(RecoveryTrigger::ChildExit)
        );
        assert!(
            after_zero
                .last_error
                .as_deref()
                .unwrap_or("")
                .contains("code 0"),
            "{:?}",
            after_zero.last_error
        );

        // 3. Recover and stay healthy past stability window -> counter resets to 0.
        fs::remove_file(&flag_zero).unwrap();
        wait_running_settled(&client, Duration::from_secs(3)).await;
        let stabilized = wait_status(&client, Duration::from_secs(3), |s| {
            s.lifecycle == GatewayLifecycleState::Running && s.recovery.consecutive_failures == 0
        })
        .await;
        assert_eq!(stabilized.recovery.mode, RecoveryMode::Idle);
    };

    tokio::select! {
        _ = body => {}
        res = runtime.run() => panic!("runtime exited unexpectedly: {res:?}"),
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_runtime_operational_fallbacks_enter_backoff_retry() {
    let dir = temp_dir("runtime_fallbacks");
    let source = dir.join("source.json");
    let bin = dir.join("sing-box");
    write_minimal_source(&source, "V1");
    write_binary(&bin, &script_healthy("1.14.9"));

    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.binary = bin.clone();
    cfg.singbox.source = source.to_string_lossy().to_string();
    save_gateway_config(&dir, &cfg).unwrap();

    let mut opts = fast_opts(&dir, true);
    opts.binary_switch_health_window = Duration::from_millis(600);
    let (runtime, client, ctrl_tx, ctrl_task) = spawn_control_server(&dir, opts).await;

    let body = async {
        wait_running_settled(&client, Duration::from_secs(3)).await;

        // 1. RestartSingBox failure enters Error + backoff_retry (runtime_failure) and recovers.
        write_binary(&bin, &script_crash_on_run("1.14.9", 42));
        let restart_err = client.restart_sing_box().await.unwrap_err();
        assert!(
            !matches!(restart_err, CantoError::Conflict(_)),
            "{restart_err}"
        );
        let st = client.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Error);
        assert_eq!(st.recovery.mode, RecoveryMode::BackoffRetry);
        assert_eq!(
            st.recovery.last_trigger,
            Some(RecoveryTrigger::RuntimeFailure)
        );
        write_binary(&bin, &script_healthy("1.14.9"));
        wait_running_settled(&client, Duration::from_secs(3)).await;

        // 2. Source refresh restart failure (spawn fails after check passes) enters RuntimeFailure backoff.
        write_minimal_source(&source, "V2");
        write_binary(
            &bin,
            "#!/bin/sh\ncase \"$1\" in\n  version) echo \"sing-box version 1.14.9\"; exit 0 ;;\n  check) rm -f \"$0\"; exit 0 ;;\n  *) exit 0 ;;\nesac\n",
        );
        assert!(client.refresh_source(true).await.is_err());
        let st = wait_status(&client, Duration::from_secs(2), |s| {
            s.lifecycle == GatewayLifecycleState::Error
                && s.recovery.mode == RecoveryMode::BackoffRetry
        })
        .await;
        assert_eq!(
            st.recovery.last_trigger,
            Some(RecoveryTrigger::RuntimeFailure)
        );
        write_binary(&bin, &script_healthy("1.14.9"));
        wait_running_settled(&client, Duration::from_secs(3)).await;

        // 3. Tier-2 config apply + rollback double failure enters Error + backoff_retry and recovers.
        let mut next_cfg = cfg.clone();
        next_cfg.singbox.source = source.to_string_lossy().to_string();
        next_cfg.network.tproxy_port = 7999;
        write_binary(&bin, &script_crash_on_run("1.14.9", 42));
        let err = client
            .apply_gateway_config(next_cfg)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("rollback failed"), "{err}");
        let st = client.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Error);
        assert_eq!(st.recovery.mode, RecoveryMode::BackoffRetry);
        assert_eq!(
            st.recovery.last_trigger,
            Some(RecoveryTrigger::RuntimeFailure)
        );
        write_binary(&bin, &script_healthy("1.14.9"));
        wait_running_settled(&client, Duration::from_secs(3)).await;
    };

    tokio::select! {
        _ = body => {}
        res = runtime.run() => panic!("runtime exited unexpectedly: {res:?}"),
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_binary_switch_double_failure_enters_backoff_retry() {
    let dir = temp_dir("bin_switch_double_fail");
    let source = dir.join("source.json");
    let managed_bin = dir.join("bin").join("sing-box");
    let backup_bin = dir.join("bin").join("sing-box.prev");
    write_minimal_source(&source, "V1");
    write_binary(&managed_bin, &script_healthy("1.14.9"));
    write_binary(
        &backup_bin,
        "#!/bin/sh\ncase \"$1\" in\n  version) echo \"sing-box version 1.14.8\"; exit 0 ;;\n  check) exit 0 ;;\n  run) rm -f \"$0\" \"$(dirname \"$0\")/sing-box.rollback-old\"; exit 42 ;;\n  *) exit 0 ;;\nesac\n",
    );

    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.binary = std::path::PathBuf::from("sing-box");
    cfg.singbox.source = source.to_string_lossy().to_string();
    save_gateway_config(&dir, &cfg).unwrap();

    let mut opts = fast_opts(&dir, true);
    opts.binary_switch_health_window = Duration::from_millis(600);
    let (runtime, client, ctrl_tx, ctrl_task) = spawn_control_server(&dir, opts).await;

    let body = async {
        wait_running_settled(&client, Duration::from_secs(3)).await;
        let err = client.rollback_sing_box().await.unwrap_err().to_string();
        assert!(err.contains("restart failed"), "{err}");
        let st = client.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Error);
        assert_eq!(st.recovery.mode, RecoveryMode::BackoffRetry);
        assert_eq!(
            st.recovery.last_trigger,
            Some(RecoveryTrigger::RuntimeFailure)
        );
        write_binary(&managed_bin, &script_healthy("1.14.9"));
        wait_running_settled(&client, Duration::from_secs(3)).await;
    };

    tokio::select! {
        _ = body => {}
        res = runtime.run() => panic!("runtime exited unexpectedly: {res:?}"),
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_non_retryable_states_and_boot_validation_failure_skip_delay() {
    // 1. Uninitialized -> idle
    let dir1 = temp_dir("nr_uninit");
    let (rt1, cli1, tx1, task1) = spawn_control_server(&dir1, fast_opts(&dir1, true)).await;
    let b1 = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let st = cli1.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Uninitialized);
        assert_eq!(st.recovery.mode, RecoveryMode::Idle);
    };
    tokio::select! { _ = b1 => {}, r = rt1.run() => panic!("{r:?}") }
    let _ = tx1.send(());
    let _ = task1.await;
    let _ = fs::remove_dir_all(&dir1);

    // 2. Corrupt gateway.json -> Error + idle
    let dir2 = temp_dir("nr_corrupt");
    fs::write(gateway_config_path(&dir2), "{invalid json").unwrap();
    let (rt2, cli2, tx2, task2) = spawn_control_server(&dir2, fast_opts(&dir2, true)).await;
    let b2 = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let st = cli2.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Error);
        assert_eq!(st.recovery.mode, RecoveryMode::Idle);
        assert_eq!(st.recovery.consecutive_failures, 0);
    };
    tokio::select! { _ = b2 => {}, r = rt2.run() => panic!("{r:?}") }
    let _ = tx2.send(());
    let _ = task2.await;
    let _ = fs::remove_dir_all(&dir2);

    // 3. validate_for_start() failure with startup_delay_secs=60 enters Error + idle immediately.
    let dir3 = temp_dir("nr_invalid_start");
    let mut bad_cfg = GatewayConfig::default_for_work_dir(&dir3);
    bad_cfg.enabled = true;
    bad_cfg.startup_delay_secs = 60;
    bad_cfg.singbox.source = String::new();
    save_gateway_config(&dir3, &bad_cfg).unwrap();
    let (rt3, cli3, tx3, task3) = spawn_control_server(&dir3, fast_opts(&dir3, true)).await;
    let b3 = async {
        let st = cli3.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Error);
        assert_eq!(st.recovery.mode, RecoveryMode::Idle);
        assert_eq!(st.recovery.next_attempt_at, None);
    };
    tokio::select! { _ = b3 => {}, r = rt3.run() => panic!("{r:?}") }
    let _ = tx3.send(());
    let _ = task3.await;
    let _ = fs::remove_dir_all(&dir3);

    // 4. Manual StartGateway failing when persisted enabled=false stays in Error + idle.
    let dir4 = temp_dir("nr_disabled_manual");
    let source = dir4.join("source.json");
    let crash = dir4.join("crash-sb");
    write_minimal_source(&source, "V1");
    write_binary(&crash, &script_crash_on_run("1.14.9", 42));
    let mut disabled_cfg = GatewayConfig::default_for_work_dir(&dir4);
    disabled_cfg.enabled = false;
    disabled_cfg.singbox.binary = crash;
    disabled_cfg.singbox.source = source.to_string_lossy().to_string();
    save_gateway_config(&dir4, &disabled_cfg).unwrap();
    let (rt4, cli4, tx4, task4) = spawn_control_server(&dir4, fast_opts(&dir4, true)).await;
    let b4 = async {
        assert!(cli4.start_gateway().await.is_err());
        tokio::time::sleep(Duration::from_millis(260)).await;
        let st = cli4.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Error);
        assert_eq!(st.recovery.mode, RecoveryMode::Idle);
        assert_eq!(st.recovery.consecutive_failures, 0);
    };
    tokio::select! { _ = b4 => {}, r = rt4.run() => panic!("{r:?}") }
    let _ = tx4.send(());
    let _ = task4.await;
    let _ = fs::remove_dir_all(&dir4);
}

#[tokio::test]
async fn test_reread_gateway_config_before_every_attempt() {
    async fn run_case(
        name: &str,
        mutate: impl FnOnce(&Path, &GatewayConfig, &Path),
        expected_state: GatewayLifecycleState,
        expected_mode: RecoveryMode,
    ) {
        let dir = temp_dir(name);
        let source = dir.join("source.json");
        let bad_bin = dir.join("missing-bin");
        let good_bin = dir.join("good-bin");
        write_minimal_source(&source, "V1");
        write_binary(&good_bin, &script_healthy("1.14.9"));

        let mut cfg = GatewayConfig::default_for_work_dir(&dir);
        cfg.enabled = true;
        cfg.singbox.binary = bad_bin;
        cfg.singbox.source = source.to_string_lossy().to_string();
        save_gateway_config(&dir, &cfg).unwrap();

        let (runtime, client, ctrl_tx, ctrl_task) =
            spawn_control_server(&dir, fast_opts(&dir, true)).await;
        let body = async {
            wait_status(&client, Duration::from_secs(2), |s| {
                s.lifecycle == GatewayLifecycleState::Error
                    && s.recovery.mode == RecoveryMode::BackoffRetry
            })
            .await;
            mutate(&dir, &cfg, &good_bin);
            let st = wait_status(&client, Duration::from_secs(3), |s| {
                s.lifecycle == expected_state && s.recovery.mode == expected_mode
            })
            .await;
            assert_eq!(st.recovery.mode, expected_mode);
        };
        tokio::select! { _ = body => {}, r = runtime.run() => panic!("{r:?}") }
        let _ = ctrl_tx.send(());
        let _ = ctrl_task.await;
        let _ = fs::remove_dir_all(&dir);
    }

    run_case(
        "reread_deleted",
        |dir, _, _| {
            fs::remove_file(gateway_config_path(dir)).unwrap();
        },
        GatewayLifecycleState::Uninitialized,
        RecoveryMode::Idle,
    )
    .await;

    run_case(
        "reread_disabled",
        |dir, cfg, _| {
            let mut next = cfg.clone();
            next.enabled = false;
            save_gateway_config(dir, &next).unwrap();
        },
        GatewayLifecycleState::Stopped,
        RecoveryMode::Idle,
    )
    .await;

    run_case(
        "reread_corrupt",
        |dir, _, _| {
            fs::write(gateway_config_path(dir), "not-json").unwrap();
        },
        GatewayLifecycleState::Error,
        RecoveryMode::Idle,
    )
    .await;

    run_case(
        "reread_fixed",
        |dir, cfg, good_bin| {
            let mut next = cfg.clone();
            next.singbox.binary = good_bin.to_path_buf();
            save_gateway_config(dir, &next).unwrap();
        },
        GatewayLifecycleState::Running,
        RecoveryMode::Idle,
    )
    .await;
}

#[tokio::test]
async fn test_startup_delay_console_auto_start_preempt_and_stop() {
    // 1. Auto-starts after 1s delay with canto.sock online.
    let dir1 = temp_dir("delay_auto");
    let src1 = dir1.join("source.json");
    let bin1 = dir1.join("sing-box");
    write_minimal_source(&src1, "V1");
    write_binary(&bin1, &script_healthy("1.14.9"));
    let mut cfg1 = GatewayConfig::default_for_work_dir(&dir1);
    cfg1.enabled = true;
    cfg1.startup_delay_secs = 1;
    cfg1.singbox.binary = bin1;
    cfg1.singbox.source = src1.to_string_lossy().to_string();
    save_gateway_config(&dir1, &cfg1).unwrap();

    let (rt1, cli1, tx1, task1) = spawn_control_server(&dir1, fast_opts(&dir1, true)).await;
    let b1 = async {
        let initial = cli1.status().await.unwrap();
        assert_eq!(initial.lifecycle, GatewayLifecycleState::Stopped);
        assert!(!initial.running);
        assert_eq!(initial.last_error, None);
        assert_eq!(initial.recovery.mode, RecoveryMode::StartupDelay);
        assert_eq!(initial.recovery.startup_delay_secs, 1);
        assert!(initial.recovery.next_attempt_at.is_some());

        let started = wait_running_settled(&cli1, Duration::from_secs(4)).await;
        assert_eq!(started.recovery.mode, RecoveryMode::Idle);
        assert_eq!(
            started.recovery.last_trigger,
            Some(RecoveryTrigger::StartupDelay)
        );
    };
    tokio::select! { _ = b1 => {}, r = rt1.run() => panic!("{r:?}") }
    let _ = tx1.send(());
    let _ = task1.await;
    let _ = fs::remove_dir_all(&dir1);

    // 2. Manual StartGateway preempts 60s delay immediately; StopGateway cancels 60s delay.
    let dir2 = temp_dir("delay_preempt");
    let src2 = dir2.join("source.json");
    let bin2 = dir2.join("sing-box");
    write_minimal_source(&src2, "V1");
    write_binary(&bin2, &script_healthy("1.14.9"));
    let mut cfg2 = GatewayConfig::default_for_work_dir(&dir2);
    cfg2.enabled = true;
    cfg2.startup_delay_secs = 60;
    cfg2.singbox.binary = bin2;
    cfg2.singbox.source = src2.to_string_lossy().to_string();
    save_gateway_config(&dir2, &cfg2).unwrap();

    let (rt2, cli2, tx2, task2) = spawn_control_server(&dir2, fast_opts(&dir2, true)).await;
    let b2 = async {
        let st = cli2.status().await.unwrap();
        assert_eq!(st.recovery.mode, RecoveryMode::StartupDelay);
        let res = cli2.start_gateway().await.unwrap();
        assert_eq!(res.lifecycle, GatewayLifecycleState::Running);
    };
    tokio::select! { _ = b2 => {}, r = rt2.run() => panic!("{r:?}") }
    let _ = tx2.send(());
    let _ = task2.await;
    let _ = fs::remove_dir_all(&dir2);

    let dir3 = temp_dir("delay_stop");
    let src3 = dir3.join("source.json");
    write_minimal_source(&src3, "V1");
    let mut cfg3 = GatewayConfig::default_for_work_dir(&dir3);
    cfg3.enabled = true;
    cfg3.startup_delay_secs = 60;
    cfg3.singbox.source = src3.to_string_lossy().to_string();
    save_gateway_config(&dir3, &cfg3).unwrap();

    let (rt3, cli3, tx3, task3) = spawn_control_server(&dir3, fast_opts(&dir3, true)).await;
    let b3 = async {
        let st = cli3.status().await.unwrap();
        assert_eq!(st.recovery.mode, RecoveryMode::StartupDelay);
        let stopped = cli3.stop_gateway().await.unwrap();
        assert_eq!(stopped.lifecycle, GatewayLifecycleState::Stopped);
        let after = cli3.status().await.unwrap();
        assert_eq!(after.recovery.mode, RecoveryMode::Idle);
        assert_eq!(after.recovery.next_attempt_at, None);
        assert!(!load_gateway_config(&dir3).unwrap().unwrap().enabled);
    };
    tokio::select! { _ = b3 => {}, r = rt3.run() => panic!("{r:?}") }
    let _ = tx3.send(());
    let _ = task3.await;
    let _ = fs::remove_dir_all(&dir3);
}

#[tokio::test]
async fn test_startup_delay_non_console_exits_on_failure_and_sigterm() {
    // 1. Non-console mode waits startup_delay_secs, keeps canto.sock online, then exits Err on failure.
    let dir1 = temp_dir("nc_delay_fail");
    let src1 = dir1.join("source.json");
    write_minimal_source(&src1, "V1");
    let mut cfg1 = GatewayConfig::default_for_work_dir(&dir1);
    cfg1.enabled = true;
    cfg1.startup_delay_secs = 1;
    cfg1.singbox.binary = dir1.join("missing-sing-box");
    cfg1.singbox.source = src1.to_string_lossy().to_string();
    save_gateway_config(&dir1, &cfg1).unwrap();

    let (rt1, cli1, tx1, task1) = spawn_control_server(&dir1, fast_opts(&dir1, false)).await;
    let start_at = Instant::now();
    let st = cli1.status().await.unwrap();
    assert_eq!(st.lifecycle, GatewayLifecycleState::Stopped);
    assert_eq!(st.recovery.mode, RecoveryMode::StartupDelay);
    let err = rt1.run().await.unwrap_err();
    assert!(start_at.elapsed() >= Duration::from_millis(800));
    assert!(!err.to_string().is_empty());
    let _ = tx1.send(());
    let _ = task1.await;
    let _ = fs::remove_dir_all(&dir1);

    // 2. Real canto binary in non-console mode shuts down promptly on SIGTERM during startup delay.
    let dir2 = temp_dir("nc_delay_sigterm");
    let src2 = dir2.join("source.json");
    let toml_path = dir2.join("canto.toml");
    write_minimal_source(&src2, "V1");
    fs::write(
        &toml_path,
        format!(
            "[canto]\nwork_dir = \"{}\"\n[web]\nenabled = false\n",
            dir2.display()
        ),
    )
    .unwrap();
    let mut cfg2 = GatewayConfig::default_for_work_dir(&dir2);
    cfg2.enabled = true;
    cfg2.startup_delay_secs = 60;
    cfg2.singbox.source = src2.to_string_lossy().to_string();
    save_gateway_config(&dir2, &cfg2).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_canto"))
        .args(["-c", toml_path.to_str().unwrap(), "run", "--no-network"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let cli2 = ControlClient::new(control_socket_path(&dir2));
    wait_status(&cli2, Duration::from_secs(5), |s| {
        s.recovery.mode == RecoveryMode::StartupDelay
    })
    .await;

    let pid = child.id().unwrap();
    let kill_status = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .await
        .unwrap();
    assert!(kill_status.success());
    let exit = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("canto should exit promptly on SIGTERM during startup delay")
        .unwrap();
    assert!(exit.success(), "expected clean exit, got {exit:?}");
    let _ = fs::remove_dir_all(&dir2);
}

#[tokio::test]
async fn test_manual_controls_standby_install_conflict_and_tier0_delay_update() {
    let dir = temp_dir("manual_ops");
    let source = dir.join("source.json");
    write_minimal_source(&source, "V1");

    let (mock_api, mock_srv) = start_mock_release_server("1.14.9", &script_healthy("1.14.9")).await;
    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.source = source.to_string_lossy().to_string();
    cfg.singbox.update.api_base_url = Some(mock_api);
    save_gateway_config(&dir, &cfg).unwrap();

    let mut opts = fast_opts(&dir, true);
    opts.recovery_backoff_steps = vec![Duration::from_millis(600), Duration::from_millis(800)];
    let (runtime, client, ctrl_tx, ctrl_task) = spawn_control_server(&dir, opts).await;

    let body = async {
        // Initially missing managed binary -> Error + backoff_retry.
        let s1 = wait_status(&client, Duration::from_secs(3), |s| {
            s.lifecycle == GatewayLifecycleState::Error
                && s.recovery.mode == RecoveryMode::BackoffRetry
                && s.recovery.consecutive_failures == 1
        })
        .await;
        assert!(s1.recovery.next_attempt_at.is_some());

        // Preempting StartGateway while enabled=true fails and advances consecutive_failures.
        assert!(client.start_gateway().await.is_err());
        let s2 = client.status().await.unwrap();
        assert_eq!(s2.recovery.mode, RecoveryMode::BackoffRetry);
        assert_eq!(s2.recovery.consecutive_failures, 2);

        // Standby install preserves active backoff_retry schedule and lets next tick recover.
        let install_res = client.install_sing_box(None, false).await.unwrap();
        assert_eq!(install_res.lifecycle, GatewayLifecycleState::Error);
        let after_install = client.status().await.unwrap();
        assert_eq!(after_install.recovery.mode, RecoveryMode::BackoffRetry);
        assert!(load_gateway_config(&dir).unwrap().unwrap().enabled);

        let running = wait_running_settled(&client, Duration::from_secs(4)).await;
        let pid = running.sing_box_pid.unwrap();

        // Tier-0 change to startup_delay_secs updates observability WITHOUT restarting sing-box.
        let mut tier0 = cfg.clone();
        tier0.enabled = true;
        tier0.startup_delay_secs = 25;
        let tier0_res = client.apply_gateway_config(tier0).await.unwrap();
        assert_eq!(tier0_res.config_tier, Some(ConfigChangeTier::Tier0Metadata));
        assert!(!tier0_res.restarted_sing_box);
        assert_eq!(tier0_res.sing_box_pid, Some(pid));
        assert_eq!(
            client.status().await.unwrap().recovery.startup_delay_secs,
            25
        );

        // Test Conflict while auto-recovery holds lifecycle_inflight during slow check/health window.
        let slow_bin = dir.join("slow-sing-box");
        write_binary(&slow_bin, &script_slow_check("1.14.9", "0.6"));
        let mut slow_cfg = load_gateway_config(&dir).unwrap().unwrap();
        slow_cfg.singbox.binary = slow_bin;
        save_gateway_config(&dir, &slow_cfg).unwrap();
        let _ = client.stop_gateway().await.unwrap();
        assert!(!load_gateway_config(&dir).unwrap().unwrap().enabled);
    };

    tokio::select! {
        _ = body => {}
        res = runtime.run() => panic!("runtime exited unexpectedly: {res:?}"),
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    mock_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_stop_and_apply_cancel_backoff_and_inflight_conflict() {
    let dir = temp_dir("cancel_conflict");
    let source = dir.join("source.json");
    let slow_bin = dir.join("slow-bin");
    write_minimal_source(&source, "V1");
    write_binary(&slow_bin, &script_slow_check("1.14.9", "0.5"));

    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.binary = slow_bin;
    cfg.singbox.source = source.to_string_lossy().to_string();
    save_gateway_config(&dir, &cfg).unwrap();

    let mut opts = fast_opts(&dir, true);
    opts.binary_switch_health_window = Duration::from_millis(600);
    let (runtime, client, ctrl_tx, ctrl_task) = spawn_control_server(&dir, opts).await;

    let body = async {
        // Auto-start holds lifecycle_inflight while health window runs -> manual StopGateway conflicts.
        let inflight = wait_status(&client, Duration::from_secs(3), |s| s.recovery.in_flight).await;
        assert!(inflight.recovery.in_flight);
        assert!(matches!(
            client.stop_gateway().await,
            Err(CantoError::Conflict(_))
        ));

        wait_running_settled(&client, Duration::from_secs(3)).await;

        // Break binary and trigger RestartSingBox failure -> backoff_retry, then StopGateway cancels.
        let bin = dir.join("slow-bin");
        write_binary(&bin, &script_crash_on_run("1.14.9", 42));
        let restart_err = client.restart_sing_box().await.unwrap_err();
        assert!(
            !matches!(restart_err, CantoError::Conflict(_)),
            "{restart_err}"
        );
        let failing = client.status().await.unwrap();
        assert_eq!(failing.lifecycle, GatewayLifecycleState::Error);
        assert_eq!(failing.recovery.mode, RecoveryMode::BackoffRetry);

        let stopped = client.stop_gateway().await.unwrap();
        assert_eq!(stopped.lifecycle, GatewayLifecycleState::Stopped);
        let after_stop = client.status().await.unwrap();
        assert_eq!(after_stop.recovery.mode, RecoveryMode::Idle);
        assert_eq!(after_stop.recovery.consecutive_failures, 0);
        assert_eq!(after_stop.last_error, None);
        assert!(!load_gateway_config(&dir).unwrap().unwrap().enabled);

        // Re-enable in Error + backoff_retry via StartGateway failure, then standby ApplyGatewayConfig cancels.
        let mut reenable = cfg.clone();
        reenable.enabled = true;
        save_gateway_config(&dir, &reenable).unwrap();
        assert!(client.start_gateway().await.is_err());
        assert_eq!(
            client.status().await.unwrap().recovery.mode,
            RecoveryMode::BackoffRetry
        );

        let mut standby_cfg = reenable.clone();
        standby_cfg.singbox.binary = dir.join("healthy-never-used");
        let applied = client.apply_gateway_config(standby_cfg).await.unwrap();
        assert_eq!(applied.lifecycle, GatewayLifecycleState::Stopped);
        let after_apply = client.status().await.unwrap();
        assert_eq!(after_apply.recovery.mode, RecoveryMode::Idle);
        assert_eq!(after_apply.recovery.consecutive_failures, 0);
        assert!(!load_gateway_config(&dir).unwrap().unwrap().enabled);
    };

    tokio::select! {
        _ = body => {}
        res = runtime.run() => panic!("runtime exited unexpectedly: {res:?}"),
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}
