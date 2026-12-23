//! A4, A5, A9: separation by namespace, tenant and field; tampering and truncation;
//! byte-identical `cannot_open` bodies; fail-closed batches (spec 006, D6, D8, D10, D15).

mod common;

use common::{
    alter_payload, cannot_open_body, opened_values, start_vault, TestCaller, TestVault,
    CANNOT_OPEN_NO_ITEM, INVALID_REQUEST,
};
use serde_json::json;

const VALUE: &str = "V-00000000";

/// A vault, caller A's key for `acme`, and one ciphertext of `VALUE` in `national_id`.
async fn sealed() -> (TestVault, TestCaller, String, String) {
    let vault = start_vault().await;
    let caller = vault.callers[0].clone();
    let wrapped = vault.new_key(&caller, "acme").await;
    let ciphertext = vault
        .seal_values(&caller, "acme", &wrapped, &[("national_id", VALUE)])
        .await
        .remove(0);
    (vault, caller, wrapped, ciphertext)
}

fn assert_cannot_open(result: (u16, String), item: usize, case: &str) {
    assert_eq!(result.0, 422, "{case}: status");
    assert!(result.1 == cannot_open_body(item), "{case}: body");
}

#[tokio::test]
async fn wrong_tenant_field_namespace_other_tenant_key_fail() {
    let (vault, a, wrapped, ciphertext) = sealed().await;
    let b = vault.callers[1].clone();
    let item = [("national_id", ciphertext.as_str())];

    let ok = vault.open_raw(&a, "acme", &wrapped, &item).await;
    assert_eq!(ok.0, 200);
    assert!(opened_values(&ok.1) == [VALUE], "the right context opens");

    // Wrong tenant with the same wrapped key: the wrapped key no longer unwraps.
    assert_cannot_open(
        vault.open_raw(&a, "other", &wrapped, &item).await,
        1,
        "wrong tenant",
    );
    // Wrong field.
    assert_cannot_open(
        vault
            .open_raw(&a, "acme", &wrapped, &[("email", ciphertext.as_str())])
            .await,
        1,
        "wrong field",
    );
    // Another caller's valid credential with A's wrapped key (namespace).
    assert_cannot_open(
        vault.open_raw(&b, "acme", &wrapped, &item).await,
        1,
        "wrong namespace",
    );
    // Another caller's own key for the same tenant name.
    let b_wrapped = vault.new_key(&b, "acme").await;
    assert_cannot_open(
        vault.open_raw(&b, "acme", &b_wrapped, &item).await,
        1,
        "other namespace, own key",
    );
    // Another tenant's wrapped key, sent under the right tenant and under its own tenant.
    let other_wrapped = vault.new_key(&a, "other").await;
    assert_cannot_open(
        vault.open_raw(&a, "acme", &other_wrapped, &item).await,
        1,
        "other tenant's key under this tenant",
    );
    assert_cannot_open(
        vault.open_raw(&a, "other", &other_wrapped, &item).await,
        1,
        "other tenant's key under its own tenant",
    );
    // A second data key for the same namespace and tenant is still a different key.
    let second_wrapped = vault.new_key(&a, "acme").await;
    assert_cannot_open(
        vault.open_raw(&a, "acme", &second_wrapped, &item).await,
        1,
        "another data key of the same tenant",
    );
}

#[tokio::test]
async fn flipped_bit_and_truncated_fail() {
    let (vault, a, wrapped, ciphertext) = sealed().await;
    let length = alter_payload(&ciphertext, |_| {}).len();
    assert_eq!(length, ciphertext.len(), "re-encoding is the identity");

    let mut cases: Vec<(String, String)> = Vec::new();
    let payload_len = 24 + VALUE.len() + 16;
    for index in [
        0,
        23,
        24,
        payload_len - 17,
        payload_len - 16,
        payload_len - 1,
    ] {
        for bit in [0x01u8, 0x80] {
            cases.push((
                format!("flipped bit {bit:#x} at byte {index}"),
                alter_payload(&ciphertext, |payload| payload[index] ^= bit),
            ));
        }
    }
    for keep in [0, 1, 39, 40, payload_len - 1] {
        cases.push((
            format!("truncated to {keep} bytes"),
            alter_payload(&ciphertext, |payload| payload.truncate(keep)),
        ));
    }
    cases.push((
        "one byte appended".to_string(),
        alter_payload(&ciphertext, |payload| payload.push(0)),
    ));
    cases.push((
        "text truncated by one character".to_string(),
        ciphertext[..ciphertext.len() - 1].to_string(),
    ));
    for (case, tampered) in cases {
        assert_cannot_open(
            vault
                .open_raw(&a, "acme", &wrapped, &[("national_id", tampered.as_str())])
                .await,
            1,
            &case,
        );
    }

    // The wrapped key is protected the same way.
    for (case, tampered) in [
        (
            "wrapped key bit flipped",
            alter_payload(&wrapped, |payload| payload[30] ^= 0x01),
        ),
        (
            "wrapped key truncated",
            alter_payload(&wrapped, |payload| payload.truncate(71)),
        ),
        (
            "wrapped key extended",
            alter_payload(&wrapped, |payload| payload.push(0)),
        ),
    ] {
        assert_cannot_open(
            vault
                .open_raw(
                    &a,
                    "acme",
                    &tampered,
                    &[("national_id", ciphertext.as_str())],
                )
                .await,
            1,
            case,
        );
    }
}

#[tokio::test]
async fn unknown_kid_and_bad_format_fail() {
    let (vault, a, wrapped, ciphertext) = sealed().await;
    let parts: Vec<&str> = wrapped.split('.').collect();
    let (kid, payload) = (parts[1], parts[2]);
    let encoded = ciphertext.strip_prefix("opp1.").expect("prefix");

    let bad_wrapped = [
        ("unknown kid", format!("oppk1.unknown-kid.{payload}")),
        ("unknown wrapped version", format!("oppk2.{kid}.{payload}")),
        (
            "ciphertext version on a wrapped key",
            format!("opp1.{kid}.{payload}"),
        ),
        ("padded wrapped payload", format!("oppk1.{kid}.{payload}=")),
        (
            "wrapped payload not base64url",
            format!("oppk1.{kid}.{}!", &payload[1..]),
        ),
        ("four parts", format!("oppk1.{kid}.{payload}.x")),
        ("two parts", format!("oppk1.{payload}")),
        ("invalid kid characters", format!("oppk1.k id.{payload}")),
        ("empty kid", format!("oppk1..{payload}")),
        ("empty wrapped key", String::new()),
        ("not a wrapped key", "not-a-wrapped-key".to_string()),
    ];
    for (case, bad) in &bad_wrapped {
        assert_cannot_open(
            vault
                .open_raw(&a, "acme", bad, &[("national_id", ciphertext.as_str())])
                .await,
            1,
            case,
        );
    }

    let bad_ciphertexts = [
        ("unknown ciphertext version", format!("opp2.{encoded}")),
        ("no version", encoded.to_string()),
        (
            "wrapped-key version on a ciphertext",
            format!("oppk1.{encoded}"),
        ),
        ("token version on a ciphertext", format!("oppt1.{encoded}")),
        ("padded ciphertext", format!("opp1.{encoded}=")),
        (
            "ciphertext not base64url",
            format!("opp1.{}*", &encoded[1..]),
        ),
        ("standard alphabet", "opp1.++++////++++////".to_string()),
        ("empty payload", "opp1.".to_string()),
        ("empty ciphertext", String::new()),
        ("extra part", format!("opp1.{encoded}.x")),
    ];
    for (case, bad) in &bad_ciphertexts {
        assert_cannot_open(
            vault
                .open_raw(&a, "acme", &wrapped, &[("national_id", bad.as_str())])
                .await,
            1,
            case,
        );
    }
}

#[tokio::test]
async fn cannot_open_bodies_differ_only_in_item() {
    let (vault, a, wrapped, ciphertext) = sealed().await;
    let b = vault.callers[1].clone();
    let other_wrapped = vault.new_key(&a, "other").await;
    let good = ("national_id", ciphertext.as_str());
    let flipped = alter_payload(&ciphertext, |payload| payload[30] ^= 0x01);
    let truncated = alter_payload(&ciphertext, |payload| payload.truncate(39));

    // Every cause, failing at item 1: one byte-identical body.
    let at_one = [
        vault.open_raw(&a, "other", &wrapped, &[good]).await,
        vault
            .open_raw(&a, "acme", &wrapped, &[("email", ciphertext.as_str())])
            .await,
        vault.open_raw(&b, "acme", &wrapped, &[good]).await,
        vault.open_raw(&a, "acme", &other_wrapped, &[good]).await,
        vault
            .open_raw(&a, "acme", &wrapped, &[("national_id", flipped.as_str())])
            .await,
        vault
            .open_raw(&a, "acme", &wrapped, &[("national_id", truncated.as_str())])
            .await,
        vault
            .open_raw(&a, "acme", "oppk1.unknown-kid.AAAA", &[good])
            .await,
        vault
            .open_raw(&a, "acme", &wrapped, &[("national_id", "opp9.AAAA")])
            .await,
        vault
            .open_raw(&a, "acme", &wrapped, &[("national_id", "")])
            .await,
        // seal and token fail the same way when the wrapped key cannot be unwrapped.
        vault
            .post(
                "/v1/vault/seal",
                Some(&a.token),
                &json!({"tenant": "other", "wrapped_key": wrapped,
                    "items": [{"field": "national_id", "value": VALUE}]}),
            )
            .await,
        vault
            .token_raw(&a, "other", &wrapped, "national_id", VALUE)
            .await,
        vault
            .token_raw(&b, "acme", &wrapped, "national_id", VALUE)
            .await,
    ];
    for (index, result) in at_one.iter().enumerate() {
        assert_eq!(result.0, 422, "cause {index}: status");
        assert!(result.1 == at_one[0].1, "cause {index}: body differs");
    }
    assert!(at_one[0].1 == cannot_open_body(1));

    // Different causes at item 3: identical to each other, and to item 1 apart from `item`.
    let at_three = [
        vault
            .open_raw(
                &a,
                "acme",
                &wrapped,
                &[good, good, ("email", ciphertext.as_str())],
            )
            .await,
        vault
            .open_raw(
                &a,
                "acme",
                &wrapped,
                &[good, good, ("national_id", flipped.as_str())],
            )
            .await,
        vault
            .open_raw(
                &a,
                "acme",
                &wrapped,
                &[good, good, ("national_id", "opp9.AAAA")],
            )
            .await,
    ];
    for (index, result) in at_three.iter().enumerate() {
        assert_eq!(result.0, 422, "item 3 cause {index}: status");
        assert!(
            result.1 == cannot_open_body(3),
            "item 3 cause {index}: body"
        );
    }
    assert!(at_three[0].1.replace("\"item\":3", "\"item\":1") == at_one[0].1);

    // rewrap is not a batch: every cause gives one identical body with no `item`.
    let rewrap = |caller: TestCaller, tenant: &'static str, key: String| {
        let vault = &vault;
        async move {
            vault
                .post(
                    "/v1/vault/keys/rewrap",
                    Some(&caller.token),
                    &json!({"tenant": tenant, "wrapped_key": key}),
                )
                .await
        }
    };
    let rewraps = [
        rewrap(a.clone(), "other", wrapped.clone()).await,
        rewrap(b.clone(), "acme", wrapped.clone()).await,
        rewrap(a.clone(), "acme", other_wrapped.clone()).await,
        rewrap(
            a.clone(),
            "acme",
            alter_payload(&wrapped, |p| p[40] ^= 0x01),
        )
        .await,
        rewrap(
            a.clone(),
            "acme",
            alter_payload(&wrapped, |p| p.truncate(10)),
        )
        .await,
        rewrap(a.clone(), "acme", "oppk1.unknown-kid.AAAA".to_string()).await,
        rewrap(a.clone(), "acme", "oppk9.x.AAAA".to_string()).await,
        rewrap(a.clone(), "acme", String::new()).await,
    ];
    for (index, result) in rewraps.iter().enumerate() {
        assert_eq!(result.0, 422, "rewrap cause {index}: status");
        assert!(
            result.1 == CANNOT_OPEN_NO_ITEM,
            "rewrap cause {index}: body"
        );
    }
}

#[tokio::test]
async fn batch_with_one_bad_item_returns_no_items() {
    let (vault, a, wrapped, ciphertext) = sealed().await;
    let good = ("national_id", ciphertext.as_str());
    let flipped = alter_payload(&ciphertext, |payload| payload[30] ^= 0x01);

    // open: one bad item anywhere discards every result.
    for position in 0..4 {
        let mut items = vec![good; 4];
        items[position] = ("national_id", flipped.as_str());
        let (status, body) = vault.open_raw(&a, "acme", &wrapped, &items).await;
        assert_eq!(status, 422);
        assert!(
            body == cannot_open_body(position + 1),
            "open: first failing item"
        );
        assert!(!body.contains("items"), "open: no item results");
        assert!(!body.contains(VALUE), "open: no partial value");
    }
    // The first failing item is reported when several fail.
    let items = [
        good,
        ("email", ciphertext.as_str()),
        ("national_id", flipped.as_str()),
    ];
    let (_, body) = vault.open_raw(&a, "acme", &wrapped, &items).await;
    assert!(body == cannot_open_body(2));

    // seal and token: a structurally bad item rejects the whole batch before any work...
    for path in ["/v1/vault/seal", "/v1/vault/token"] {
        let (status, body) = vault
            .post(
                path,
                Some(&a.token),
                &json!({"tenant": "acme", "wrapped_key": wrapped, "items": [
                    {"field": "national_id", "value": VALUE},
                    {"field": "not a field", "value": VALUE},
                    {"field": "email", "value": "user@example.com"}
                ]}),
            )
            .await;
        assert_eq!(status, 400, "{path}");
        assert!(body == INVALID_REQUEST, "{path}: fixed body, no items");
        // ...and a wrapped key that cannot be unwrapped fails every item: item 1, no results.
        let (status, body) = vault
            .post(
                path,
                Some(&a.token),
                &json!({"tenant": "other", "wrapped_key": wrapped, "items": [
                    {"field": "national_id", "value": VALUE},
                    {"field": "email", "value": "user@example.com"}
                ]}),
            )
            .await;
        assert_eq!(status, 422, "{path}");
        assert!(body == cannot_open_body(1), "{path}: fixed body, no items");
        assert!(
            !body.contains("ciphertext") && !body.contains("oppt1."),
            "{path}"
        );
    }
}
