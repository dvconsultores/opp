mod common;

use std::time::{Duration, Instant};

use common::{start_vault, TestVault};
use serde_json::{json, Value};

const ITEM_COUNT: usize = 2_000;
const SAMPLES: usize = 50;
const P95_INDEX: usize = 47;
const P95_LIMIT_MS: f64 = 150.0;

fn seal_body(wrapped_key: &str) -> Vec<u8> {
    let items: Vec<Value> = (0..ITEM_COUNT)
        .map(|i| {
            json!({
                "field": "national_id",
                "value": format!("V-{i:08}"),
            })
        })
        .collect();
    let body = json!({
        "tenant": "acme",
        "wrapped_key": wrapped_key,
        "items": items,
    });
    serde_json::to_vec(&body).expect("seal body serializes")
}

fn open_body(wrapped_key: &str, sealed: &Value) -> Vec<u8> {
    let items: Vec<Value> = sealed["items"]
        .as_array()
        .expect("seal response has items")
        .iter()
        .map(|item| {
            json!({
                "field": "national_id",
                "ciphertext": item["ciphertext"],
            })
        })
        .collect();
    let body = json!({
        "tenant": "acme",
        "wrapped_key": wrapped_key,
        "items": items,
    });
    serde_json::to_vec(&body).expect("open body serializes")
}

fn p95_ms(samples: &mut [Duration]) -> f64 {
    samples.sort();
    samples[P95_INDEX].as_secs_f64() * 1000.0
}

async fn timed_call(vault: &TestVault, path: &str, token: &str, body: &[u8]) -> Duration {
    let start = Instant::now();
    let (status, _) = vault.call_in_process(path, token, body.to_vec()).await;
    let elapsed = start.elapsed();
    assert!(status == 200, "{path} returned status {status}");
    elapsed
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn perf_seal_open_2000() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let wrapped_key = vault.new_key(caller, "acme").await;

    let seal_request = seal_body(&wrapped_key);

    let mut seal_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        seal_samples.push(timed_call(&vault, "/v1/vault/seal", &caller.token, &seal_request).await);
    }

    let (status, sealed_bytes) = vault
        .call_in_process("/v1/vault/seal", &caller.token, seal_request.clone())
        .await;
    assert!(status == 200, "seal for open body returned status {status}");
    let sealed: Value = serde_json::from_slice(&sealed_bytes).expect("seal response is JSON");
    let open_request = open_body(&wrapped_key, &sealed);

    let mut open_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        open_samples.push(timed_call(&vault, "/v1/vault/open", &caller.token, &open_request).await);
    }

    let seal_p95 = p95_ms(&mut seal_samples);
    let open_p95 = p95_ms(&mut open_samples);

    println!("p95 seal = {seal_p95:.2} ms");
    println!("p95 open = {open_p95:.2} ms");

    assert!(seal_p95 < P95_LIMIT_MS, "p95 seal exceeded limit");
    assert!(open_p95 < P95_LIMIT_MS, "p95 open exceeded limit");
}
