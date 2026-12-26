# ADR 0004 — Authoritative digital signing & tenant key custody

## Status
Accepted (v0 target: **Advanced** signatures, PAdES B-LT). Resolves the "deferred"
note on cryptographic signing in issue #10. Implementation follows in slices.

**Decisions taken** (the "open decisions" below, resolved):
1. v1 assurance floor: **B-T first, then B-LT** (B-T is the hard part; LTV follows).
2. A configured RFC 3161 **TSA is required** for authoritative signing; without one,
   only a B-B signature is offered, labelled as such.
3. Custody lives **app-local in pdf0 first**, promoted to `0-libs` `zero-secrets`
   once stable.
4. Master-key wrapper: **env/secret by default**; KMS wrapper is a fast follow.
5. Ship with the **EU Trusted Lists loaded**, plus operator-added org roots.
6. **QES is out of scope for v0** (no target org requires it yet; "contracts" is the
   request-signatures workflow — issue #16 — not qualified self-signing). The
   `ExternalKey` path keeps QES reachable later without re-architecting.

This ADR is the org's *own-seal* signing. The DocuSign-style **request-signatures
workflow** (collecting others' signatures) is issue #16 and *reuses* this seal. Verification already ships (`sign_list`, the Signatures
panel, #12); visual fill-&-sign (`fill_sign_add`) is unaffected. This ADR covers
applying a cryptographic signature that an **external** party — a funder, auditor,
government body — can verify as **authoritative**, i.e. trusted and durable, not
just "a signature is present."

## Goal

An org signs a PDF in pdf0, shares it outside the org, and the recipient's own
viewer (Adobe Reader, an EU validator, etc.) shows **"Signed by <Org>, valid"**
with no trust warning, and still verifies **years later** after the signing
certificate has expired. That is the bar. It has three parts the design must meet:

1. **Trust anchoring** — the signing certificate chains to something the recipient
   already trusts.
2. **Trusted time** — a verifier can prove *when* it was signed (so it stays valid
   past certificate expiry).
3. **Long-term verifiability (LTV)** — the proof travels *in the file* (chain +
   revocation evidence), so verification needs no live network and survives CA
   infrastructure going away.

In standards terms: target **PAdES B-LT** (ETSI EN 319 142), not bare B-B.

## What the engine actually provides (verified, rev 3901956)

- `pdfcraft-sign` implements **PAdES** (ISO 32000-2 §12.8; ETSI EN 319 142):
  `sign` (B-B), **`sign_with_timestamp`** (B-T), `timestamp_document` (a standalone
  `/ETSI.RFC3161` document timestamp), and a **DSS** store (`dss::embed`) that
  embeds certificates + OCSP/CRL evidence for **B-LT**. `TimestampAuthority` is a
  **trait** (the app provides the RFC 3161 client); signing functions take a
  `Document` + a `DigitalId` built from key **bytes** (`pkcs12::open`).
- **An `ExternalKey` signer seam.** `PrivateKey` can be `External(Arc<dyn
  ExternalKey>)` — "a key held elsewhere (the macOS Keychain, a token) that signs on
  request"; `sign()` dispatches the private-key operation to it (`fn sign(alg, msg)
  -> signature`). So the engine can produce a signature **without ever holding the
  key** — the hook for an HSM (PKCS#11), a smartcard, or a **remote QTSP** (Cloud
  Signature Consortium API). This is an exercised path (OS keychains use it), not
  vestigial.
- **Broad, standards-grade crypto**: RSA PKCS#1 v1.5 and **RSA-PSS**, ECDSA
  **P-256/P-384 and Brainpool**, Ed25519; SHA-2 family; constant-time RSA via
  `aws-lc-rs`. DocMDP certification levels, visible/invisible appearances.
- **Re-exported as `pdfcraft_engine::sign`** — pdf0 reaches all of this through its
  existing `pdfcraft-engine` dependency; **no new crate** needed.
- **Trust** (`sign::trust`) is built on the **EU Trusted Lists (eIDAS)**. Adobe's
  AATL is deliberately **not** used (Adobe-authored data is off-limits). Adobe
  Reader trusts the EUTL as well as AATL, so an **EUTL-anchored** certificate
  verifies both in pdf0 *and* in Adobe/EU validators.

**Two gaps that shape the plan:**
- The **automation tool** `sign_document` (what `engine.execute` can reach) is
  **B-B only** — no timestamp, no DSS. So pdf0 must call the re-exported
  `pdfcraft_engine::sign` **library directly** in a dedicated command, not drive the
  `sign_document` tool. (Bonus: the library takes key *bytes*, so the private key
  never has to be written to disk — unlike the file-path `sign_document` tool.)
- The engine **embeds** caller-supplied OCSP/CRL DER but does **not fetch/validate**
  it yet ("the remaining piece of the LTV plan"). So building B-LT means pdf0
  fetches the chain's revocation evidence (OCSP/CRL over HTTP) and hands it to
  `dss::embed`.

**Two real ceilings (neither is "no QES"):**
- **B-LTA** (an archive timestamp over the DSS, for multi-decade archival) is not
  implemented — **B-LT** is the top level. B-LT is sufficient for external sharing
  and durability past certificate expiry; B-LTA matters only for very-long-term
  archives and can be added later (it reuses `timestamp_document`).
- The pieces pdf0 must supply itself: an **RFC 3161 TSA client**, **OCSP/CRL
  fetching** for LTV (the engine embeds evidence but does not fetch it), and — for
  hardware/qualified — an **`ExternalKey` implementation** for the chosen device or
  service. These are integrations, not engine changes.

**Qualified (QES) is reachable**, contrary to a common assumption: because of the
`ExternalKey` seam, the qualified key can live in a QSCD (a local PKCS#11 HSM or a
**remote QTSP** via the CSC API) while pdfcraft builds the PAdES/CMS and asks the
device to sign. QES then needs: a qualified certificate, the key in that QSCD, a
`ExternalKey` impl for it, and (for remote) the QTSP's credential-authorization
flow. It is a **larger integration** than AdES, but it does **not** require
replacing the engine.

## Decision

### 1. Assurance target: PAdES B-LT with an org-trusted certificate

- The org **brings a certificate anchored in the EU Trusted Lists** (an eIDAS
  advanced/qualified-CA document-signing cert, or its own PKI the recipients
  trust). This is the **only** path to authoritative external trust —
  `sign_id_create` self-signed identities are for **internal/testing only** and are
  surfaced as "not externally trusted."
- Every authoritative signature is **timestamped (B-T)** by a configured RFC 3161
  **TSA**, and **LTV-augmented (B-LT)** with the embedded chain + revocation.

### 2. Signing flow — a `document.sign` command calling the sign library directly

1. `require_user`; authz `edit` on the document **and** a `sign` permission on the
   tenant's signing identity.
2. Unwrap the tenant's key **in memory** (custody, §4) → `sign::pkcs12::open(bytes,
   password)` → `DigitalId`. The key never touches disk.
3. `pdfcraft_engine::sign::sign_with_timestamp(doc, id, opts, tsa)` where `tsa` is
   pdf0's RFC 3161 client (implements `TimestampAuthority`, §3) → B-T bytes.
4. Fetch the chain's OCSP/CRL, `dss::embed` the chain + evidence → **B-LT**.
5. Persist as a **new version** (the pre-sign version is retained), zeroise the key
   material. CPU-bound work runs on the render pool.

### 3. Trusted time — a TSA client

pdf0 implements `TimestampAuthority` as an RFC 3161 HTTP client pointed at a
configured TSA URL (many free and commercial eIDAS TSAs exist). A deployment that
wants authoritative signatures **must** configure a TSA; without one, pdf0 offers
only a B-B signature and says so (honest state).

### 4. Custody — envelope encryption in the database (self-host default)

Per-tenant signing identity (`.p12` bytes + password) stored in a tenant-scoped,
RLS-protected table, **envelope-encrypted**: a per-identity random data key wraps
the secret, and a deployment **master key** wraps the data key via a pluggable
`KeyWrapper`:
- default: an operator-provided master key from a secret (env / k8s `Secret`) — no
  extra infrastructure, so a small NGO can self-host;
- optional: a cloud KMS as the wrapper, for operators who run one.

Tenant isolation is defence in depth (RLS **and** per-row encryption; a cross-tenant
read yields ciphertext). The key is plaintext only in process memory during a sign.
This custody mechanism is app-agnostic → a candidate `0-libs` `zero-secrets` once
proven in pdf0 (as ADR 0001 anticipates for the store).

> Note: for the *highest* assurance the key would live in an HSM, which also gates
> QES — but the engine cannot sign from an HSM today, so encrypted-at-rest software
> custody is the right fit for the AdES level this ADR targets.

### 5. Enrolment, trust config, verification

- **Enrol** (gated): upload a CA `.p12` + password over TLS (re-encrypted under the
  envelope, plaintext discarded), or `sign_id_create` for internal/testing.
- **Trust config**: load the EU Trusted Lists (and any org roots) via `sign::trust`
  for pdf0's own verification; keep the "trusted vs intact-but-untrusted"
  distinction already in the Signatures panel.
- **Verify**: `sign_list` (shipped) reports status, LTV presence and timestamp.

## Consequences

- Signed documents are **externally authoritative and durable**: B-LT verifies
  offline, in third-party viewers, after cert expiry — provided the org supplies an
  EUTL-anchored cert and a TSA is configured.
- pdf0 depends on `pdfcraft_engine::sign` directly for the `document.sign` command;
  the automation `sign_document` tool (B-B) is not used for signing.
- New work: `zero-secrets` (or app-local) custody; the `document.sign` command; an
  RFC 3161 TSA client; OCSP/CRL fetching for LTV; trust-list config; migrations with
  RLS. Each testable through the command layer + the RLS harness.
- Private keys are encrypted at rest, tenant-isolated twice, and never written to
  disk (library takes bytes).
- Until built, signing stays **absent** from the UI; verification and visual
  fill-&-sign remain.

## Alternatives considered

- **Drive the automation `sign_document` tool.** Simplest, but B-B only (no
  timestamp/LTV) → not authoritative/durable, and needs the key on disk. Rejected.
- **Self-signed identities (`sign_id_create`).** No external trust. Internal/testing
  only.
- **HSM/QSCD-held signing keys (never leave the device) via `ExternalKey`.** The
  strongest, and the path to QES — and the engine *does* support it (the signer seam).
  But a mandatory HSM/QSCD breaks NGO self-host, so it is **not the default**; it is
  the **opt-in high-assurance / qualified tier** layered on the same `document.sign`
  command. (Separately, a cloud KMS can also serve as the master-key `KeyWrapper`
  for software custody.)
- **Plaintext keys under RLS only.** A DB dump or mis-scoped query leaks private
  keys. Rejected — encryption is required too.

## Future work — Qualified signatures (QES) and B-LTA

eIDAS QES (legal equivalence to a handwritten signature) needs the key in a QSCD
and a qualified certificate. The engine already has the signer seam (`ExternalKey`),
so the work is an **integration tier** on top of the AdES `document.sign` command,
not an engine rewrite:
- implement `ExternalKey` for the chosen QSCD — a local **PKCS#11 HSM**, or a
  **remote QTSP** via the Cloud Signature Consortium (CSC) API (the common EU route,
  no hardware on-prem);
- handle the QTSP's user credential-authorization flow (per-signature consent / SAD);
- provision qualified certs and the qualified TSA.

B-LTA (archive timestamp over the DSS) is a smaller follow-on reusing
`timestamp_document`, for archives that must outlive the first TSA certificate.

Both are deliberately **out of scope for v1** (which targets AdES / PAdES B-LT) but
are reachable without leaving pdfcraft.

## Open decisions (need the operator/team)

1. v1 assurance floor: ship **B-LT** from the start, or **B-T** first (timestamp)
   with LTV as a fast follow? (Recommend B-T first, B-LT immediately after — B-T is
   the hard part for durability; LTV adds offline/revocation.)
2. Default TSA, and do we require one for signing to be offered? (Recommend: require
   a configured TSA for authoritative signing; otherwise offer none.)
3. `zero-secrets` in `0-libs` now, or app-local in pdf0 first? (Recommend app-local
   first, promote once stable.)
4. Master-key wrapper for v1: env/secret only, or KMS too? (Recommend env/secret
   first.)
5. Trust lists: ship with the EU Trusted Lists loaded by default, plus operator-added
   org roots?
6. Is **QES** an actual requirement for any target org? If yes, add the qualified
   tier (an `ExternalKey` impl for an HSM or a remote QTSP/CSC provider — reachable
   without leaving pdfcraft, but a larger integration; see Future work). If AdES
   suffices, v1 stands alone.
