-- Tenant signing identities for cryptographic document signing (ADR 0004).
--
-- A tenant's private key + its password are stored ENVELOPE-ENCRYPTED, never in the
-- clear (src/secrets.rs): `ciphertext` is AES-256-GCM over the PKCS#12 bytes under a
-- random data key, and `wrapped_key` is that data key wrapped by the deployment
-- master key. RLS scopes rows to the tenant; the encryption is defence in depth, so
-- a DB dump without the master key — or a mis-scoped read — yields only ciphertext.
--
-- The certificate *metadata* (for display and listing) is kept in plain columns; the
-- certificate and key themselves live inside the sealed payload.

create table signing_identities (
    id          uuid primary key default gen_random_uuid(),
    tenant_id   uuid not null references tenants (id) on delete cascade,
    label       text not null,
    subject     text not null,
    issuer      text not null,
    self_signed boolean not null,
    -- The certificate's own validity strings, kept verbatim for display.
    valid_from  text,
    valid_to    text,
    -- Envelope-encrypted secret (PKCS#12 bytes + password); opaque bytes.
    wrapped_key bytea not null,
    ciphertext  bytea not null,
    created_at  timestamptz not null default now()
);

create index signing_identities_tenant_idx on signing_identities (tenant_id);

alter table signing_identities enable row level security;
alter table signing_identities force row level security;

-- USING with no WITH CHECK applies to writes too, so a row can only be written with
-- the active tenant's id (fail-closed), exactly as the documents table does.
create policy signing_identities_tenant_isolation on signing_identities
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
