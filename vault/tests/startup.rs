mod common;

use common::{generated_config, GeneratedConfig};
use std::io::{BufRead, BufReader};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const EXIT_CONFIG: i32 = 2;

fn run_with_env(envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_opp-vault"));
    cmd.env_clear();
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.output().expect("failed to spawn opp-vault")
}

fn assert_bad_config(case: &str, envs: &[(&str, &str)], expected_stderr: &str, secrets: &[&str]) {
    let output = run_with_env(envs);
    assert_eq!(output.status.code(), Some(EXIT_CONFIG), "{case}");
    assert!(output.stdout.is_empty(), "{case}");
    let stderr = String::from_utf8(output.stderr).expect("stderr must be UTF-8");
    assert_eq!(stderr, format!("{expected_stderr}\n"), "{case}");
    for secret in secrets {
        assert!(!stderr.contains(secret), "{case}");
    }
}

fn valid_env(config: &GeneratedConfig) -> Vec<(&'static str, String)> {
    vec![
        ("OPP_VAULT_MASTER_KEYS", config.master_keys.clone()),
        ("OPP_VAULT_ACTIVE_KID", config.active_kid.clone()),
        ("OPP_VAULT_CALLERS", config.callers.clone()),
    ]
}

fn env_refs<'a>(envs: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    envs.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

fn secrets(config: &GeneratedConfig) -> Vec<&str> {
    let master_key_secret = config
        .master_keys
        .split(':')
        .nth(1)
        .expect("master key has colon");
    let caller_hash_secret = config.callers.split(':').nth(1).expect("caller has colon");
    vec![
        master_key_secret,
        caller_hash_secret,
        config.bearer_token.as_str(),
    ]
}

#[test]
fn missing_master_keys() {
    let config = generated_config();
    let envs = vec![
        ("OPP_VAULT_ACTIVE_KID", config.active_kid.as_str()),
        ("OPP_VAULT_CALLERS", config.callers.as_str()),
    ];
    assert_bad_config(
        "missing_master_keys",
        &envs,
        "opp-vault: missing OPP_VAULT_MASTER_KEYS",
        &secrets(&config),
    );
}

#[test]
fn missing_active_kid() {
    let config = generated_config();
    let envs = vec![
        ("OPP_VAULT_MASTER_KEYS", config.master_keys.as_str()),
        ("OPP_VAULT_CALLERS", config.callers.as_str()),
    ];
    assert_bad_config(
        "missing_active_kid",
        &envs,
        "opp-vault: missing OPP_VAULT_ACTIVE_KID",
        &secrets(&config),
    );
}

#[test]
fn missing_callers() {
    let config = generated_config();
    let envs = vec![
        ("OPP_VAULT_MASTER_KEYS", config.master_keys.as_str()),
        ("OPP_VAULT_ACTIVE_KID", config.active_kid.as_str()),
    ];
    assert_bad_config(
        "missing_callers",
        &envs,
        "opp-vault: missing OPP_VAULT_CALLERS",
        &secrets(&config),
    );
}

#[test]
fn empty_master_keys() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[0].1.clear();
    let envs = env_refs(&envs);
    assert_bad_config(
        "empty_master_keys",
        &envs,
        "opp-vault: missing OPP_VAULT_MASTER_KEYS",
        &secrets(&config),
    );
}

#[test]
fn empty_active_kid() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[1].1.clear();
    let envs = env_refs(&envs);
    assert_bad_config(
        "empty_active_kid",
        &envs,
        "opp-vault: missing OPP_VAULT_ACTIVE_KID",
        &secrets(&config),
    );
}

#[test]
fn empty_callers() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[2].1.clear();
    let envs = env_refs(&envs);
    assert_bad_config(
        "empty_callers",
        &envs,
        "opp-vault: missing OPP_VAULT_CALLERS",
        &secrets(&config),
    );
}

#[test]
fn master_key_no_colon() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[0].1 = "not-a-valid-entry".to_string();
    let envs = env_refs(&envs);
    assert_bad_config(
        "master_key_no_colon",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_MASTER_KEYS: must be comma-separated kid:base64 entries",
        &secrets(&config),
    );
}

#[test]
fn master_key_empty_entry() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[0].1 = format!("{},", config.master_keys);
    let envs = env_refs(&envs);
    assert_bad_config(
        "master_key_empty_entry",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_MASTER_KEYS: must be comma-separated kid:base64 entries",
        &secrets(&config),
    );
}

#[test]
fn master_key_bad_kid() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    let key_part = config
        .master_keys
        .split(':')
        .nth(1)
        .expect("master key has colon");
    envs[0].1 = format!("bad kid!:{}", key_part);
    let envs = env_refs(&envs);
    assert_bad_config(
        "master_key_bad_kid",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_MASTER_KEYS: kid must be 1 to 32 characters of [A-Za-z0-9_-]",
        &secrets(&config),
    );
}

#[test]
fn master_key_short() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[0].1 = format!("{}:AAAA", config.active_kid);
    let envs = env_refs(&envs);
    assert_bad_config(
        "master_key_short",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_MASTER_KEYS: each master key must be exactly 32 bytes of base64",
        &secrets(&config),
    );
}

#[test]
fn master_key_not_base64() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[0].1 = format!("{}:not-base64!", config.active_kid);
    let envs = env_refs(&envs);
    assert_bad_config(
        "master_key_not_base64",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_MASTER_KEYS: each master key must be exactly 32 bytes of base64",
        &secrets(&config),
    );
}

#[test]
fn master_key_repeated_kid() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[0].1 = format!("{},{}", config.master_keys, config.master_keys);
    let envs = env_refs(&envs);
    assert_bad_config(
        "master_key_repeated_kid",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_MASTER_KEYS: kids must be unique",
        &secrets(&config),
    );
}

#[test]
fn active_kid_not_loaded() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[1].1 = "not-the-active-kid".to_string();
    let envs = env_refs(&envs);
    assert_bad_config(
        "active_kid_not_loaded",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_ACTIVE_KID: must name a loaded master key",
        &secrets(&config),
    );
}

#[test]
fn caller_malformed_entry() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs[2].1 = "not-a-valid-entry".to_string();
    let envs = env_refs(&envs);
    assert_bad_config(
        "caller_malformed_entry",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_CALLERS: must be comma-separated name:sha256hex entries",
        &secrets(&config),
    );
}

#[test]
fn caller_bad_name() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    let hash_part = config.callers.split(':').nth(1).expect("caller has colon");
    envs[2].1 = format!("Bad_Name:{}", hash_part);
    let envs = env_refs(&envs);
    assert_bad_config(
        "caller_bad_name",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_CALLERS: caller name must be 1 to 32 characters of [a-z0-9-]",
        &secrets(&config),
    );
}

#[test]
fn caller_hash_wrong_length() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    let name_part = config.callers.split(':').next().expect("caller has colon");
    envs[2].1 = format!("{}:abcd", name_part);
    let envs = env_refs(&envs);
    assert_bad_config(
        "caller_hash_wrong_length",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_CALLERS: caller hash must be 64 lowercase hex characters",
        &secrets(&config),
    );
}

#[test]
fn caller_hash_uppercase() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    let name_part = config.callers.split(':').next().expect("caller has colon");
    let hash_part = config.callers.split(':').nth(1).expect("caller has colon");
    envs[2].1 = format!("{}:{}", name_part, hash_part.to_uppercase());
    let envs = env_refs(&envs);
    assert_bad_config(
        "caller_hash_uppercase",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_CALLERS: caller hash must be 64 lowercase hex characters",
        &secrets(&config),
    );
}

#[test]
fn caller_repeated_name() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    let name_part = config.callers.split(':').next().expect("caller has colon");
    let hash_part = config.callers.split(':').nth(1).expect("caller has colon");
    let second_hash = "a".repeat(64);
    envs[2].1 = format!("{name_part}:{hash_part},{name_part}:{second_hash}");
    let envs = env_refs(&envs);
    assert_bad_config(
        "caller_repeated_name",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_CALLERS: caller names must be unique",
        &secrets(&config),
    );
}

#[test]
fn caller_repeated_hash() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    let name_part = config.callers.split(':').next().expect("caller has colon");
    let hash_part = config.callers.split(':').nth(1).expect("caller has colon");
    envs[2].1 = format!("{name_part}:{hash_part},other-caller:{hash_part}");
    let envs = env_refs(&envs);
    assert_bad_config(
        "caller_repeated_hash",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_CALLERS: caller hashes must be unique",
        &secrets(&config),
    );
}

fn assert_bad_numeric(variable: &'static str, value: &str, case: &str, config: &GeneratedConfig) {
    let mut envs = valid_env(config);
    envs.push((variable, value.to_string()));
    let envs = env_refs(&envs);
    assert_bad_config(
        case,
        &envs,
        &format!("opp-vault: invalid value for {variable}: must be a positive integer"),
        &secrets(config),
    );
}

#[test]
fn max_items_zero() {
    let config = generated_config();
    assert_bad_numeric("OPP_VAULT_MAX_ITEMS", "0", "max_items_zero", &config);
}

#[test]
fn max_items_negative() {
    let config = generated_config();
    assert_bad_numeric("OPP_VAULT_MAX_ITEMS", "-1", "max_items_negative", &config);
}

#[test]
fn max_items_text() {
    let config = generated_config();
    assert_bad_numeric("OPP_VAULT_MAX_ITEMS", "text", "max_items_text", &config);
}

#[test]
fn max_value_bytes_zero() {
    let config = generated_config();
    assert_bad_numeric(
        "OPP_VAULT_MAX_VALUE_BYTES",
        "0",
        "max_value_bytes_zero",
        &config,
    );
}

#[test]
fn max_value_bytes_negative() {
    let config = generated_config();
    assert_bad_numeric(
        "OPP_VAULT_MAX_VALUE_BYTES",
        "-1",
        "max_value_bytes_negative",
        &config,
    );
}

#[test]
fn max_value_bytes_text() {
    let config = generated_config();
    assert_bad_numeric(
        "OPP_VAULT_MAX_VALUE_BYTES",
        "text",
        "max_value_bytes_text",
        &config,
    );
}

#[test]
fn max_body_bytes_zero() {
    let config = generated_config();
    assert_bad_numeric(
        "OPP_VAULT_MAX_BODY_BYTES",
        "0",
        "max_body_bytes_zero",
        &config,
    );
}

#[test]
fn max_body_bytes_negative() {
    let config = generated_config();
    assert_bad_numeric(
        "OPP_VAULT_MAX_BODY_BYTES",
        "-1",
        "max_body_bytes_negative",
        &config,
    );
}

#[test]
fn max_body_bytes_text() {
    let config = generated_config();
    assert_bad_numeric(
        "OPP_VAULT_MAX_BODY_BYTES",
        "text",
        "max_body_bytes_text",
        &config,
    );
}

#[test]
fn bad_log_level() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs.push(("OPP_VAULT_LOG_LEVEL", "debug".to_string()));
    let envs = env_refs(&envs);
    assert_bad_config(
        "bad_log_level",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_LOG_LEVEL: must be error, warn or info",
        &secrets(&config),
    );
}

#[test]
fn bad_bind() {
    let config = generated_config();
    let mut envs = valid_env(&config);
    envs.push(("OPP_VAULT_BIND", "not-a-socket".to_string()));
    let envs = env_refs(&envs);
    assert_bad_config(
        "bad_bind",
        &envs,
        "opp-vault: invalid value for OPP_VAULT_BIND: must be a socket address",
        &secrets(&config),
    );
}

#[test]
fn non_loopback_warns_only() {
    let config = generated_config();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_opp-vault"));
    cmd.env_clear();
    cmd.env("OPP_VAULT_MASTER_KEYS", &config.master_keys);
    cmd.env("OPP_VAULT_ACTIVE_KID", &config.active_kid);
    cmd.env("OPP_VAULT_CALLERS", &config.callers);
    cmd.env("OPP_VAULT_BIND", "0.0.0.0:0");
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("failed to spawn opp-vault");
    let stdout = child.stdout.take().expect("stdout must be piped");
    let stderr = child.stderr.take().expect("stderr must be piped");

    let reader = thread::spawn(move || {
        let mut lines = Vec::new();
        for line in BufReader::new(stdout).lines() {
            let line = line.expect("stdout line must be UTF-8");
            lines.push(line);
            if lines.len() >= 2 {
                break;
            }
        }
        lines
    });

    let deadline = Instant::now() + Duration::from_secs(20);
    let lines = loop {
        if reader.is_finished() {
            break reader.join().expect("reader thread panicked");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("non_loopback_warns_only: timed out waiting for startup lines");
        }
        thread::sleep(Duration::from_millis(50));
    };

    assert_eq!(lines.len(), 2, "non_loopback_warns_only");
    let startup: serde_json::Value =
        serde_json::from_str(&lines[0]).expect("startup line must be JSON");
    assert_eq!(startup["event"], "startup", "non_loopback_warns_only");
    let warning: serde_json::Value =
        serde_json::from_str(&lines[1]).expect("warning line must be JSON");
    assert_eq!(
        warning["event"], "non_loopback_warning",
        "non_loopback_warns_only"
    );
    assert_eq!(
        warning["message"],
        "OPP vault is bound to a non-loopback address. The vault must not be exposed to the public internet: run it on a private network behind a reverse proxy that handles TLS and access control.",
        "non_loopback_warns_only"
    );

    let status = child.try_wait().expect("failed to check child status");
    assert!(
        status.is_none(),
        "non_loopback_warns_only: process exited early"
    );

    let _ = child.kill();
    let _ = child.wait();
    let mut stderr_text = String::new();
    BufReader::new(stderr)
        .read_line(&mut stderr_text)
        .expect("failed to read stderr");
    assert!(stderr_text.is_empty(), "non_loopback_warns_only");
}
