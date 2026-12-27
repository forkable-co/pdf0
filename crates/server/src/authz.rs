//! pdf0's ReBAC schema + the Postgres-backed tuple store.
//!
//! The schema (object types, which relations grant which permission, how
//! permissions inherit) is app policy, so it lives here, not in `0-libs`
//! (0-contrib core rules 8–9). The generic walk is `zero_authz::Engine`.
//!
//! Evaluation strategy: load the tenant's tuples (RLS-scoped by the transaction)
//! into an in-memory `MemStore`, then evaluate synchronously — the `TupleStore`
//! trait is synchronous, and a tenant's grant set is small. Build the engine once
//! per request and reuse it for every check in that request.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;
use zero_authz::{AttrLookup, Engine, MemStore, ObjectRef, Policy, Rule, Tuple};

use crate::error::Result;

/// The fully-built permission engine for one tenant: its tuple set plus pdf0's
/// policy, ready for synchronous `check`s.
pub type PdfEngine = Engine<MemStore, PdfPolicy>;

/// Object types in pdf0's authz graph.
pub const DOCUMENT: &str = "document";
pub const FOLDER: &str = "folder";
/// The per-tenant signing capability (ADR 0004). A singleton object per tenant,
/// identified by the tenant's id, gating who may manage/use the org signing key.
pub const SIGNING: &str = "signing";

/// Permissions.
pub const VIEW: &str = "view";
pub const EDIT: &str = "edit";
pub const MANAGE: &str = "manage";
/// May use a signing identity to sign a document (on the `signing` object).
pub const SIGN: &str = "sign";

/// The inheritance edge: a document/folder `parent@folder`.
pub const PARENT: &str = "parent";

/// Relations that may be granted directly to a user.
pub const GRANTABLE: [&str; 3] = ["viewer", "editor", "owner"];

/// pdf0's permission schema. A viewer can view; an editor can view+edit; an
/// owner can additionally manage (share). Documents and folders inherit from a
/// parent folder. Unknown `(type, perm)` pairs deny (fail-closed).
pub struct PdfPolicy;

impl Policy for PdfPolicy {
    fn rule(&self, typ: &str, perm: &str, _attrs: &dyn AttrLookup) -> Rule {
        match (typ, perm) {
            (DOCUMENT, VIEW) | (FOLDER, VIEW) => {
                Rule::new(&["owner", "editor", "viewer"], &[(PARENT, VIEW)])
            }
            (DOCUMENT, EDIT) | (FOLDER, EDIT) => Rule::new(&["owner", "editor"], &[(PARENT, EDIT)]),
            (DOCUMENT, MANAGE) | (FOLDER, MANAGE) => Rule::new(&["owner"], &[(PARENT, MANAGE)]),
            // The signing capability: a `signing-admin` enrols/replaces the org
            // signing identity and may also sign; a `signer` may only sign with it.
            (SIGNING, MANAGE) => Rule::new(&["signing-admin"], &[]),
            (SIGNING, SIGN) => Rule::new(&["signing-admin", "signer"], &[]),
            _ => Rule::deny(),
        }
    }
}

/// Load the tenant's relationship tuples (RLS-scoped by `tx`) into an engine for
/// synchronous permission checks.
pub async fn load_engine(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
) -> Result<Engine<MemStore, PdfPolicy>> {
    let rows = sqlx::query(
        "select object_type, object_id, relation, subject_type, subject_id from relationships",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut tuples = Vec::with_capacity(rows.len());
    for r in &rows {
        let object = ObjectRef::new(
            r.get::<String, _>("object_type"),
            r.get::<Uuid, _>("object_id"),
        );
        let relation: String = r.get("relation");
        let subject_type: String = r.get("subject_type");
        let subject_id: Uuid = r.get("subject_id");
        if subject_type == "user" {
            tuples.push(Tuple::user(tenant, object, &relation, subject_id));
        } else {
            tuples.push(Tuple::object(
                tenant,
                object,
                &relation,
                ObjectRef::new(subject_type, subject_id),
            ));
        }
    }
    Ok(Engine::new(MemStore::with(tuples), PdfPolicy))
}

/// A short-lived, per-tenant cache of built permission engines.
///
/// `load_engine` reads a tenant's whole relationship set from Postgres on every
/// call. On the interactive editing path that was once per keystroke — a DB
/// round-trip just to re-confirm a permission that cannot have changed between
/// two characters. This cache keeps the built engine for a short TTL so repeated
/// checks for the same tenant are in-memory. It is invalidated explicitly when a
/// grant changes (so a share takes effect at once), with the TTL as a backstop.
///
/// Keyed strictly by `tenant_id`, and only ever populated from a tuple set loaded
/// inside that tenant's RLS-scoped transaction, so it never crosses tenants.
#[derive(Clone)]
pub struct AuthzCache {
    inner: Arc<Mutex<HashMap<Uuid, Cached>>>,
    ttl: Duration,
}

struct Cached {
    engine: Arc<PdfEngine>,
    at: Instant,
}

impl AuthzCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            ttl,
        }
    }

    /// The cached engine for `tenant`, if one was loaded within the TTL.
    pub fn get(&self, tenant: Uuid) -> Option<Arc<PdfEngine>> {
        let map = self.lock();
        map.get(&tenant)
            .filter(|c| c.at.elapsed() < self.ttl)
            .map(|c| c.engine.clone())
    }

    fn put(&self, tenant: Uuid, engine: Arc<PdfEngine>) {
        self.lock().insert(
            tenant,
            Cached {
                engine,
                at: Instant::now(),
            },
        );
    }

    /// Drop a tenant's cached engine, so the next check reloads it. Called when a
    /// grant is added or revoked so sharing takes effect immediately.
    pub fn invalidate(&self, tenant: Uuid) {
        self.lock().remove(&tenant);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Cached>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The tenant's permission engine, from the cache if fresh, otherwise loaded
/// (RLS-scoped by `tx`) and cached. Use this instead of `load_engine` on request
/// paths so a tenant's grant set is read from Postgres at most once per TTL rather
/// than once per request.
pub async fn engine_for(
    cache: &AuthzCache,
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
) -> Result<Arc<PdfEngine>> {
    if let Some(engine) = cache.get(tenant) {
        return Ok(engine);
    }
    let engine = Arc::new(load_engine(tx, tenant).await?);
    cache.put(tenant, engine.clone());
    Ok(engine)
}

/// Grant a direct user relation on an object (idempotent).
pub async fn grant_user(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    object_type: &str,
    object_id: Uuid,
    relation: &str,
    user: Uuid,
) -> Result<()> {
    sqlx::query(
        "insert into relationships \
         (tenant_id, object_type, object_id, relation, subject_type, subject_id) \
         values ($1, $2, $3, $4, 'user', $5) on conflict do nothing",
    )
    .bind(tenant)
    .bind(object_type)
    .bind(object_id)
    .bind(relation)
    .bind(user)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Revoke a direct user relation from an object.
pub async fn revoke_user(
    tx: &mut Transaction<'_, Postgres>,
    object_type: &str,
    object_id: Uuid,
    relation: &str,
    user: Uuid,
) -> Result<()> {
    sqlx::query(
        "delete from relationships where object_type = $1 and object_id = $2 \
         and relation = $3 and subject_type = 'user' and subject_id = $4",
    )
    .bind(object_type)
    .bind(object_id)
    .bind(relation)
    .bind(user)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zero_authz::{Engine, MemStore, ObjectRef, Tuple};

    // A document inherits `view` from the folder it hangs under: granting a user
    // `viewer` on the folder lets them view the document, but not edit it, and a
    // stranger gets nothing. Exercises the `via` inheritance edge, not a constant.
    #[test]
    fn viewer_on_folder_can_view_child_document_only() {
        let tenant = Uuid::new_v4();
        let alice = Uuid::new_v4();
        let stranger = Uuid::new_v4();
        let folder = ObjectRef::new(FOLDER, Uuid::new_v4());
        let doc = ObjectRef::new(DOCUMENT, Uuid::new_v4());

        let store = MemStore::with(vec![
            Tuple::object(tenant, doc.clone(), PARENT, folder.clone()),
            Tuple::user(tenant, folder, "viewer", alice),
        ]);
        let engine = Engine::new(store, PdfPolicy);

        assert!(
            engine.check(tenant, alice, VIEW, &doc),
            "viewer inherits view"
        );
        assert!(
            !engine.check(tenant, alice, EDIT, &doc),
            "viewer cannot edit"
        );
        assert!(
            !engine.check(tenant, stranger, VIEW, &doc),
            "stranger sees nothing"
        );
    }

    // An owner can manage (share); an editor cannot.
    #[test]
    fn only_owner_manages() {
        let tenant = Uuid::new_v4();
        let owner = Uuid::new_v4();
        let editor = Uuid::new_v4();
        let doc = ObjectRef::new(DOCUMENT, Uuid::new_v4());
        let store = MemStore::with(vec![
            Tuple::user(tenant, doc.clone(), "owner", owner),
            Tuple::user(tenant, doc.clone(), "editor", editor),
        ]);
        let engine = Engine::new(store, PdfPolicy);

        assert!(engine.check(tenant, owner, MANAGE, &doc));
        assert!(engine.check(tenant, editor, EDIT, &doc));
        assert!(
            !engine.check(tenant, editor, MANAGE, &doc),
            "editor cannot share"
        );
    }

    // The signing gate: a signing-admin may manage and sign; a signer may only
    // sign; a stranger can do neither. (ADR 0004.)
    #[test]
    fn signing_admin_manages_signer_only_signs() {
        let tenant = Uuid::new_v4();
        let admin = Uuid::new_v4();
        let signer = Uuid::new_v4();
        let stranger = Uuid::new_v4();
        let signing = ObjectRef::new(SIGNING, tenant); // per-tenant singleton (id = tenant)
        let store = MemStore::with(vec![
            Tuple::user(tenant, signing.clone(), "signing-admin", admin),
            Tuple::user(tenant, signing.clone(), "signer", signer),
        ]);
        let engine = Engine::new(store, PdfPolicy);

        assert!(engine.check(tenant, admin, MANAGE, &signing), "admin manages");
        assert!(engine.check(tenant, admin, SIGN, &signing), "admin may sign");
        assert!(engine.check(tenant, signer, SIGN, &signing), "signer may sign");
        assert!(!engine.check(tenant, signer, MANAGE, &signing), "signer cannot manage");
        assert!(!engine.check(tenant, stranger, SIGN, &signing), "stranger cannot sign");
    }

    fn empty_engine() -> Arc<PdfEngine> {
        Arc::new(Engine::new(MemStore::with(Vec::new()), PdfPolicy))
    }

    #[test]
    fn authz_cache_returns_a_put_engine_within_ttl() {
        let cache = AuthzCache::new(Duration::from_secs(60));
        let tenant = Uuid::new_v4();
        assert!(cache.get(tenant).is_none(), "nothing cached yet");
        let e = empty_engine();
        cache.put(tenant, e.clone());
        let got = cache.get(tenant).expect("cached within ttl");
        assert!(Arc::ptr_eq(&got, &e), "same engine returned");
    }

    #[test]
    fn authz_cache_invalidate_drops_the_entry() {
        // A grant change invalidates the tenant so the new permission is seen at
        // once rather than after the TTL.
        let cache = AuthzCache::new(Duration::from_secs(60));
        let tenant = Uuid::new_v4();
        cache.put(tenant, empty_engine());
        cache.invalidate(tenant);
        assert!(cache.get(tenant).is_none(), "invalidated entry is gone");
    }

    #[test]
    fn authz_cache_expires_past_ttl() {
        // A zero TTL means every entry is already stale: the freshness filter must
        // reject it, so a check always reloads rather than trusting a cached grant
        // set indefinitely.
        let cache = AuthzCache::new(Duration::ZERO);
        let tenant = Uuid::new_v4();
        cache.put(tenant, empty_engine());
        assert!(cache.get(tenant).is_none(), "a zero-TTL entry never hits");
    }

    #[test]
    fn authz_cache_keys_strictly_by_tenant() {
        // One tenant's cached engine is never served for another tenant.
        let cache = AuthzCache::new(Duration::from_secs(60));
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        cache.put(a, empty_engine());
        assert!(cache.get(a).is_some());
        assert!(cache.get(b).is_none(), "a different tenant does not hit");
    }
}
