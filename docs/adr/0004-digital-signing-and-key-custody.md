# ADR 0004 — Digital signing & tenant key custody

## Status
Proposed. Design-only; no code. Supersedes the "deferred" note on cryptographic
signing in issue #10. Signature *verification* already ships (`sign_list`, the
Signatures panel); *visual* fill-&-sign (`fill_sign_add`) is unaffected. This ADR
covers **applying a cryptographic (PKI) signature** to a document.

## Context

A cryptographic signature needs a **private key**. pdf0 has nowhere to put one.

**What the engine gives us.** `sign_document` signs a document with a *digital ID*
and writes the signed bytes out: `id` (a `.p12`/`.pfx` file or an OS-keychain
reference), `password`, `out` (path), and optional `field`/`page`/`rect`,
`reason`/`location`, and `certify` (certification level). `sign_id_create`
generates a self-signed `.p12`. `sign_list` validates existing signatures (shipped,
#12). `sign_trust` manages the trust store. The engine also supports RFC 3161
timestamping (`TimestampAuthority`) for long-term validity. Crucially, the engine
signs from a **local key file** and **writes to a local path** — it has no
"sign with a key held in an external KMS" mode.

**What pdf0/the platform give us — the gap.**
- `0-libs` has **no reversible-secret / KMS / envelope-encryption** facility.
  `zero-auth` only *hashes* (argon2 passwords, SHA-256 token hashes) — one-way, no
  use for a key we must get back to sign with.
- pdf0's only secrets today are an app-level k8s `Secret` (`DATABASE_URL` etc.),
  not per-tenant data.
- The suite runs no vault/HSM, and **must stay self-hostable by a small NGO**
  (`core.md` #5): a design that *requires* a cloud KMS or an HSM is a non-starter
  as the default.

So the central problem is **custody**: where a tenant's signing key lives such that
it is (a) tenant-isolated, (b) never stored in the clear, (c) usable by the engine
(which wants a local file), and (d) deployable with no hosted-only dependency.

The OS-keychain `id` forms (`keychain:` / `windows:`) are irrelevant — a headless
multi-tenant Linux server has no per-tenant OS keychain.

## Decision

### 1. Custody — envelope encryption in the database (self-host default)

Store each tenant's signing identity (the `.p12` bytes + its password) in a new
tenant-scoped, RLS-protected table, **encrypted** with a per-identity random data
key; the data key is **wrapped** (encrypted) by a deployment **master key**. The
plaintext key never touches the database or a log.

- **Master key source is pluggable** behind a `KeyWrapper` trait:
  - default: an operator-provided 32-byte master key from a secret (env/k8s
    `Secret`) — zero extra infrastructure, so an NGO can self-host;
  - optional: a cloud KMS (AWS KMS / Azure Key Vault / GCP KMS) as the wrapper for
    operators who have one — same table, stronger root-of-trust.
- Tenant isolation is **defence in depth**: RLS scopes rows to the tenant *and*
  each row is independently encrypted; a cross-tenant read returns ciphertext.
- This custody mechanism is **app-agnostic** and belongs in `0-libs` as a new
  `zero-secrets` (envelope encryption + pluggable `KeyWrapper`) once proven in
  pdf0 — the same split ADR 0001 anticipates for the document store.

### 2. Enrolment

A `manage`-gated flow to give a tenant a signing identity:
- **Bring your own**: upload a CA-issued `.p12`/`.pfx` + password over TLS to a
  one-time enrol endpoint; pdf0 re-encrypts it under the envelope and discards the
  plaintext. (Use the credential-request/password-manager path where available;
  never log or echo the password.)
- **Generate**: `sign_id_create` mints a self-signed identity server-side (good for
  internal/testing; not publicly trusted).

Enrolment is the one place a raw key crosses the boundary; it is explicit,
`manage`-gated, and the only such place.

### 3. Signing flow — a new `document.sign` command

Mirror the confinement pattern proven by `document.compare` (#11): the fenced
client never names a filesystem path; the server materialises what the engine needs
*inside the per-request confinement root*.

1. `require_user`; authz `edit` on the document **and** `manage` (or a dedicated
   `sign`) permission on the tenant's signing identity.
2. Load + unwrap the tenant's key in memory (via `KeyWrapper`).
3. Spill the `.p12` into the per-request confinement root (as `compare` spills the
   other document); open the stored PDF there.
4. `sign_document { id: <confined .p12>, password, out: <confined>, field/page/rect,
   reason, location, certify }`; optionally add an RFC 3161 timestamp.
5. Read the signed bytes back, persist as a new version (or a new document), zeroise
   the key material and let the confinement root (ideally tmpfs) drop with the
   request.

Signing runs on the render pool (CPU-bound), like compare/export.

### 4. Verification & trust

Verification already ships (`sign_list`). Add trust configuration (`sign_trust`:
which roots to trust, CRL/OCSP handling) as deployment config, and surface validity
(incl. "trusted vs intact-but-untrusted", already modelled in the Signatures panel)
honestly.

## Consequences

- Operators get working signing with **no external dependency** (DB + a master-key
  secret); those who run a KMS can plug it in without schema change.
- Keys are encrypted at rest and tenant-isolated twice over (RLS + per-row
  encryption); a DB dump without the master key yields nothing usable.
- A raw key exists in process memory only during a sign, and on disk only inside the
  ephemeral confinement root — never at the fenced client boundary.
- New surface to get right: `zero-secrets` (or app-local first), the enrol flow, the
  `document.sign` command, trust config, and migrations with RLS. Each is testable
  through the command layer + the RLS harness.
- Until built, signing stays **absent** from the UI (honest state); verification and
  visual fill-&-sign remain available.

## Alternatives considered

- **KMS/HSM-only (keys never leave the KMS).** Strongest, but the engine cannot sign
  via a remote key (no callback signer), and it breaks self-host for a small NGO.
  Rejected as the default; retained as an optional `KeyWrapper` for the *master*
  key.
- **One org-wide signing identity mounted as a file/secret.** Simple, but not
  per-tenant — wrong for a multi-tenant deployment, and co-mingles trust across
  tenants. Could be a degenerate single-tenant case of the design above.
- **Store keys as plaintext `bytea` under RLS only.** Rejected: a DB compromise or a
  mis-scoped query leaks private keys; defence in depth requires encryption too.

## Open decisions (need the operator/team)

1. Master-key source for v1: ship the env/secret `KeyWrapper` only, or include a KMS
   wrapper from the start? (Recommend: env/secret first, KMS as a fast follow.)
2. `zero-secrets` in `0-libs` now, or prove it app-local in pdf0 first? (Recommend:
   app-local first, promote once stable — as ADR 0001 did for the store.)
3. Enrolment: support upload *and* generate in v1, or upload only?
4. Result model: sign in place (new version) or produce a new signed document (as
   `document.compare` does)? (Recommend: new version, with the pre-sign version
   retained.)
5. Timestamping (RFC 3161) in v1 or later, and which TSA by default?
