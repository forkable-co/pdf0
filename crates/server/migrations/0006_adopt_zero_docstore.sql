-- Adopt the shared content plane (0-libs `zero-docstore`): move documents from
-- pdf0's own `documents` table into the content plane's `documents` + `renditions`
-- + `blobs`, preserving data.
--
-- Document ids are preserved (the authz `relationships` tuples and the command
-- bridge reference them). Each document's PDF becomes its single `pdf` rendition,
-- with `page_count` carried in the rendition's `meta` and the bytes moved into the
-- `blobs` table under the content plane's versioned key `tenant/rendition/version`.
--
-- The schema below mirrors `zero_docstore::MIGRATION_SQL` at the pinned rev; future
-- content-plane schema changes arrive as their own pdf0 migrations.

alter table documents rename to documents_legacy;

create table documents (
    id          uuid primary key default gen_random_uuid(),
    tenant_id   uuid not null,
    title       text not null,
    created_at  timestamptz not null default now()
);
alter table documents enable row level security;
alter table documents force row level security;
create policy documents_tenant on documents
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);

create table renditions (
    id            uuid primary key default gen_random_uuid(),
    tenant_id     uuid not null,
    document_id   uuid not null references documents(id) on delete cascade,
    format        text not null,
    byte_len      bigint not null,
    version       bigint not null default 1,
    produced_by   text,
    derived_from  uuid references renditions(id) on delete set null,
    meta          jsonb not null default '{}',
    created_at    timestamptz not null default now(),
    unique (document_id, format)
);
alter table renditions enable row level security;
alter table renditions force row level security;
create policy renditions_tenant on renditions
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
create index renditions_document on renditions (document_id);

create table blobs (
    key        text primary key,
    tenant_id  uuid not null,
    bytes      bytea not null
);
alter table blobs enable row level security;
alter table blobs force row level security;
create policy blobs_tenant on blobs
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);

-- Copy legacy rows. Migrations run as the (NOSUPERUSER) table owner with no
-- app.tenant_id set, so `force row level security` would both hide the legacy
-- source rows (fail-closed read) and reject the multi-tenant inserts. Drop FORCE
-- on the source and the destinations for the copy, then restore it on the
-- destinations — all within this migration's transaction, so a failure rolls the
-- whole thing back. (documents_legacy is dropped below, so it is not restored.)
alter table documents_legacy no force row level security;
alter table documents no force row level security;
alter table renditions no force row level security;
alter table blobs no force row level security;

insert into documents (id, tenant_id, title, created_at)
    select id, tenant_id, title, created_at from documents_legacy;

with made as (
    insert into renditions
        (id, tenant_id, document_id, format, byte_len, version, meta, created_at)
    select gen_random_uuid(), l.tenant_id, l.id, l.format, l.byte_len, l.version,
           jsonb_build_object('page_count', l.page_count), l.created_at
    from documents_legacy l
    returning id as rendition_id, tenant_id, document_id, version
)
insert into blobs (key, tenant_id, bytes)
    select m.tenant_id::text || '/' || m.rendition_id::text || '/' || m.version::text,
           m.tenant_id, l.bytes
    from made m
    join documents_legacy l on l.id = m.document_id;

alter table documents force row level security;
alter table renditions force row level security;
alter table blobs force row level security;

drop table documents_legacy;
