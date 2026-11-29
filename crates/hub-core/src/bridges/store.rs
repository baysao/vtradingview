//! Every bridge statement (07-ARCHITECTURE's route table), in one home. Same rules as the auth
//! store (D-14): one table per statement, no `RETURNING`, join, subquery, cast, function or
//! default; ids and times are written by Rust; UPDATE placeholders ascend in textual order
//! (DEBT-012). Every function scopes by `user_id`, so 07-03's 404-on-foreign-id rule is the
//! statement's own shape.

use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::ids::RevokeHash;
use crate::bridges::crypto;

/// B1.
const B1: &str = "INSERT INTO mt5_bridges (id, user_id, label, url, token_enc, symbols_json, last_ok_at, last_error, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";
/// B2: one user's bridges, oldest first (the Settings list).
const B2: &str = "SELECT id, label, url, symbols_json, last_ok_at, last_error, created_at FROM mt5_bridges WHERE user_id = $1 ORDER BY created_at, id";
/// B3: one bridge the user owns, with the sealed token (the caller opens it).
const B3: &str = "SELECT id, url, token_enc, symbols_json, last_ok_at, last_error FROM mt5_bridges WHERE id = $1 AND user_id = $2";
/// B4.
const B4: &str = "DELETE FROM mt5_bridges WHERE id = $1 AND user_id = $2";
/// B5: the result of a Test (placeholders ascend in text order, DEBT-012).
const B5: &str = "UPDATE mt5_bridges SET symbols_json = $1, last_ok_at = $2, last_error = $3 WHERE id = $4 AND user_id = $5";
/// B6: one bridge's standing revoke secret (0004's side table; shown once, stored hashed).
const B6: &str = "INSERT INTO mt5_bridge_secrets (bridge_id, revoke_hash) VALUES ($1, $2)";
/// B7: the revoke lookup. The owner check is a separate statement so this one stays single-table
/// (D-014): the caller reads B3 first and only then asks whether the secret matches. The secret
/// row needs no explicit delete: B4's `ON DELETE CASCADE` on `bridge_id` takes it.
const B7: &str =
    "SELECT bridge_id FROM mt5_bridge_secrets WHERE bridge_id = $1 AND revoke_hash = $2";
/// B8: does any bridge carry this id? The revoke path's 404-versus-401 split needs the fact, and
/// a join would break D-014 (09-01 deviation 2 records the disclosure this accepts).
const B8: &str = "SELECT id FROM mt5_bridges WHERE id = $1";
/// B9: delete by id alone. Only the revoke path issues this, and only after B7 proved the caller
/// holds that bridge's secret, so the secret IS the authority here — the row cannot be reached
/// without it.
const B9: &str = "DELETE FROM mt5_bridges WHERE id = $1";
/// B10: the announce route's 404-first read (10-01) — the stored URL (the replay check) and the
/// cached symbols_json (the 200 body's symbol_count). No token here: the unseal is B11's, and it
/// runs only after this row is known to exist (no unseal work on a guessed id).
const B10: &str = "SELECT url, symbols_json FROM mt5_bridges WHERE id = $1";
/// B11: the sealed bridge token, for the announce credential check. The helper opens the seal and
/// compares in constant time; the plaintext never leaves the process.
const B11: &str = "SELECT token_enc FROM mt5_bridges WHERE id = $1";
/// B12: the announce writeback (placeholders ascend in text order, DEBT-012). A successful
/// announce also stamps `last_ok_at` and clears `last_error` — the bridge just answered.
const B12: &str = "UPDATE mt5_bridges SET url = $1, symbols_json = $2, last_ok_at = $3, last_error = $4 WHERE id = $5";
/// B13: every row's sealed token and URL, for the boot re-arm (DEBT-042's Medium 1). No WHERE:
/// the ring's redaction set must know every bridge's secret before the first request can log
/// anything. Single-table, no function (D-014) — the re-arm opens the seals in Rust.
const B13: &str = "SELECT id, token_enc, url FROM mt5_bridges";

/// Every statement this file issues, for the shape test.
#[cfg(test)]
pub(crate) const STATEMENTS: &[&str] = &[B1, B2, B3, B4, B5, B6, B7, B8, B9, B10, B11, B12, B13];

/// The per-user bridge-row cap (DEBT-042's Medium 2). 8: the default layout is eight charts and
/// one bridge per host is the measured norm, so eight seats fit a host-heavy owner with room to
/// spare while a compromised session cannot fill the table. Deliberately a const, not a knob
/// (the plan's scope limits); the owner-visible rationale lives in 10-04-SUMMARY.md.
pub const MAX_BRIDGES_PER_USER: usize = 8;

/// What the Settings list shows for one bridge: never the token.
#[derive(Debug, Clone)]
pub struct BridgeListing {
    pub id: Uuid,
    pub label: String,
    pub url: String,
    pub symbols_json: Option<String>,
    pub last_ok_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_error: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// A full owned row, including the sealed token (`get_owned` only).
#[derive(Debug, Clone)]
pub struct BridgeRow {
    pub id: Uuid,
    pub url: String,
    pub token_enc: Vec<u8>,
    pub symbols_json: Option<String>,
    pub last_ok_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_error: Option<String>,
}

/// A new bridge to insert (`insert`).
#[derive(Debug, Clone)]
pub struct NewBridge {
    pub id: Uuid,
    pub user_id: Uuid,
    pub label: String,
    pub url: String,
    pub token_enc: Vec<u8>,
    pub symbols_json: Option<String>,
    pub last_ok_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_error: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// B1.
pub async fn insert(pool: &PgPool, b: &NewBridge) -> Result<(), sqlx::Error> {
    sqlx::query(B1)
        .bind(b.id)
        .bind(b.user_id)
        .bind(&b.label)
        .bind(&b.url)
        .bind(&b.token_enc)
        .bind(&b.symbols_json)
        .bind(b.last_ok_at)
        .bind(&b.last_error)
        .bind(b.created_at)
        .execute(pool)
        .await
        .map(|_| ())
}

/// B2.
pub async fn list_for(pool: &PgPool, user_id: Uuid) -> Result<Vec<BridgeListing>, sqlx::Error> {
    sqlx::query_as::<
        _,
        (
            Uuid,
            String,
            String,
            Option<String>,
            Option<chrono::DateTime<chrono::Utc>>,
            Option<String>,
            chrono::DateTime<chrono::Utc>,
        ),
    >(B2)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map(|rows| {
        rows.into_iter()
            .map(
                |(id, label, url, symbols_json, last_ok_at, last_error, created_at)| {
                    BridgeListing {
                        id,
                        label,
                        url,
                        symbols_json,
                        last_ok_at,
                        last_error,
                        created_at,
                    }
                },
            )
            .collect()
    })
}

/// B3. `None` when the bridge does not exist or belongs to another user: the caller answers
/// 404 to both (G5; the admin-gate convention), so the two are indistinguishable.
pub async fn get_owned(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
) -> Result<Option<BridgeRow>, sqlx::Error> {
    sqlx::query_as::<
        _,
        (
            Uuid,
            String,
            Vec<u8>,
            Option<String>,
            Option<chrono::DateTime<chrono::Utc>>,
            Option<String>,
        ),
    >(B3)
    .bind(id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map(|r| {
        r.map(
            |(id, url, token_enc, symbols_json, last_ok_at, last_error)| BridgeRow {
                id,
                url,
                token_enc,
                symbols_json,
                last_ok_at,
                last_error,
            },
        )
    })
}

/// B4. `Ok(true)` when this user's delete removed the row.
pub async fn delete_owned(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query(B4)
        .bind(id)
        .bind(user_id)
        .execute(pool)
        .await
        .map(|r| r.rows_affected() > 0)
}

/// B5: the Test route's writeback (cached symbols, when it last worked, or the exact error).
pub async fn set_test_result(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
    symbols_json: Option<&str>,
    ok_at: Option<chrono::DateTime<chrono::Utc>>,
    error: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(B5)
        .bind(symbols_json)
        .bind(ok_at)
        .bind(error)
        .bind(id)
        .bind(user_id)
        .execute(pool)
        .await
        .map(|_| ())
}

/// B6: attach the one standing revoke secret to a bridge just registered (the pairing path; the
/// session `POST /api/me/mt5` route mints none, so a browser-registered bridge revokes by
/// `DELETE`, which is what Settings offers).
pub async fn set_revoke_hash(
    pool: &PgPool,
    bridge_id: Uuid,
    revoke_hash: &RevokeHash,
) -> Result<(), sqlx::Error> {
    sqlx::query(B6)
        .bind(bridge_id)
        .bind(revoke_hash.as_bytes())
        .execute(pool)
        .await
        .map(|_| ())
}

/// B7. `Ok(true)` when this bridge carries that exact revoke secret. The caller has already
/// established ownership through B3, so a `false` here means a wrong secret, never a foreign
/// bridge: the two answers stay distinguishable (`404` vs `401`, AC-4).
pub async fn revoke_matches(
    pool: &PgPool,
    bridge_id: Uuid,
    revoke_hash: &RevokeHash,
) -> Result<bool, sqlx::Error> {
    sqlx::query_as::<_, (Uuid,)>(B7)
        .bind(bridge_id)
        .bind(revoke_hash.as_bytes())
        .fetch_optional(pool)
        .await
        .map(|r| r.is_some())
}

/// B8. `Ok(true)` when a bridge with this id exists at all, whatever its owner. The revoke path
/// uses it to answer 404 (no such bridge) separately from 401 (a real bridge, wrong secret).
pub async fn exists(pool: &PgPool, bridge_id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_as::<_, (Uuid,)>(B8)
        .bind(bridge_id)
        .fetch_optional(pool)
        .await
        .map(|r| r.is_some())
}

/// B9. `Ok(true)` when the row went. The revoke path only reaches this after B7 proved the caller
/// holds the bridge's own secret, which is what makes an owner-free delete safe here.
pub async fn delete_by_id(pool: &PgPool, bridge_id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query(B9)
        .bind(bridge_id)
        .execute(pool)
        .await
        .map(|r| r.rows_affected() > 0)
}

/// B10. The announce route's 404-first read: `None` means no bridge carries the id, and the
/// caller answers 404 before any unseal work (AC-2's ordering).
pub async fn announce_view(
    pool: &PgPool,
    bridge_id: Uuid,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    sqlx::query_as::<_, (String, Option<String>)>(B10)
        .bind(bridge_id)
        .fetch_optional(pool)
        .await
}

/// B11 + constant-time compare. `Ok(true)` when the presented token is exactly this bridge's
/// sealed one. An unopenable seal cannot authenticate anything, so it is `Ok(false)` and the
/// caller answers 401 — the announce surface has no 500 answer in its contract.
pub async fn announce_token_matches(
    pool: &PgPool,
    bridge_id: Uuid,
    key: &[u8; 32],
    presented: &str,
) -> Result<bool, sqlx::Error> {
    let Some((token_enc,)) = sqlx::query_as::<_, (Vec<u8>,)>(B11)
        .bind(bridge_id)
        .fetch_optional(pool)
        .await?
    else {
        return Ok(false);
    };
    let Ok(plain) = crypto::open(key, &token_enc) else {
        return Ok(false);
    };
    Ok(constant_time_eq(plain.as_bytes(), presented.as_bytes()))
}

/// Branch-free byte equality: one accumulator folds the lengths and every byte pair, so the
/// answer leaks no prefix-match position (the announce credential is the bridge's long-lived
/// token, and a wrong-token probe must not learn how much of it matched).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= *x as usize ^ *y as usize;
    }
    diff == 0
}

/// B12: the announce route's writeback. The vetted URL and the fresh symbols cache land with a
/// stamped `last_ok_at` and a cleared `last_error` (the bridge just answered), B5's success
/// shape, so the Settings list reads `connected` honestly.
pub async fn update_url(
    pool: &PgPool,
    bridge_id: Uuid,
    url: &str,
    symbols_json: Option<&str>,
    ok_at: chrono::DateTime<chrono::Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(B12)
        .bind(url)
        .bind(symbols_json)
        .bind(ok_at)
        .bind(Option::<String>::None)
        .bind(bridge_id)
        .execute(pool)
        .await
        .map(|_| ())
}

/// B13: every row's `(id, sealed token, url)`, for the boot re-arm. The seal opens in the
/// caller ([`crate::bridges::crypto::open`]); a row that will not open is that caller's
/// one-line warn, never a boot failure.
pub async fn list_all_sealed(pool: &PgPool) -> Result<Vec<(Uuid, Vec<u8>, String)>, sqlx::Error> {
    sqlx::query_as::<_, (Uuid, Vec<u8>, String)>(B13)
        .fetch_all(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::sql_shape_violations;

    #[test]
    fn every_store_statement_is_single_table() {
        assert_eq!(STATEMENTS.len(), 13);
        for s in STATEMENTS {
            let v = sql_shape_violations(s);
            assert!(v.is_empty(), "{s}\n  -> {v:?}");
        }
    }
}
