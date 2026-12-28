// The Signatures panel: a read-only verification surface over the engine's
// digital-signature tools. Lists every signature field with its validation
// status, signer, certificate and what (if anything) changed after signing.
//
// Read-only on purpose: this verifies and explains existing signatures
// (engine.read → sign_list). Applying a cryptographic signature needs a private
// key and per-tenant key custody — a separate, design-gated slice (see the
// signing issue); it is deliberately absent here rather than faked.

import { useCallback, useEffect, useState } from "react";
import { Chip, IconButton } from "@forkable-co/ui";
import { readTool } from "./api";
import { Icon } from "./Icon";
import { t } from "./i18n";

type Cert = {
  name?: string;
  subject?: string;
  issuer?: string;
  email?: string;
  valid_from?: string;
  valid_to?: string;
  self_signed?: boolean;
};

type Signature = {
  field?: string;
  signed?: boolean;
  status?: "valid" | "unknown" | "invalid" | "unsigned";
  summary?: string;
  signer?: string | null;
  certificate?: Cert | null;
  date?: string | null;
  reason?: string | null;
  location?: string | null;
  page?: number | null;
  certify?: number | null;
  modification?: "none" | "allowed" | "disallowed";
  details?: string[];
};

type SignList = { count?: number; signed?: number; all_valid?: boolean; signatures?: Signature[] };

const TONE: Record<string, "success" | "accent" | "danger" | "muted"> = {
  valid: "success",
  unknown: "accent",
  invalid: "danger",
  unsigned: "muted",
};
const STATUS_LABEL: Record<string, string> = {
  valid: "Valid",
  unknown: "Unverified signer",
  invalid: "Invalid",
  unsigned: "Unsigned",
};
const MOD_LABEL: Record<string, string> = {
  none: "No changes after signing",
  allowed: "Permitted changes after signing",
  disallowed: "Disallowed changes after signing",
};
const CERTIFY_LABEL: Record<number, string> = {
  1: "Certified — no changes allowed",
  2: "Certified — form fill allowed",
  3: "Certified — form fill & comments allowed",
};

export type SignaturesPanelProps = {
  docId: string;
  version: number;
  onJump: (page: number) => void;
  onClose: () => void;
};

export function SignaturesPanel({ docId, version, onJump, onClose }: SignaturesPanelProps) {
  const [data, setData] = useState<SignList | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      const out = await readTool(docId, "sign_list", {});
      setData((out.result ?? {}) as SignList);
      setError(null);
    } catch {
      setError(t("Couldn't read signatures."));
    }
    // version: re-verify if the document changed under us.
  }, [docId, version]);

  useEffect(() => {
    reload();
  }, [reload]);

  const sigs = data?.signatures ?? [];

  return (
    <aside className="side sig" aria-label={t("Signatures")}>
      <div className="side-head">
        <h2>{t("Signatures")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>

      {error && <p className="sig-error" role="alert">{error}</p>}

      {data == null ? (
        <p className="empty">{t("Loading…")}</p>
      ) : sigs.length === 0 ? (
        <p className="empty">{t("This document has no signature fields.")}</p>
      ) : (
        <>
          <p className="sig-overview">
            {t("{signed} of {count} fields signed", { signed: data.signed ?? 0, count: data.count ?? sigs.length })}
            {(data.signed ?? 0) > 0 && (
              <Chip tone={data.all_valid ? "success" : "danger"}>{data.all_valid ? t("All valid") : t("Needs attention")}</Chip>
            )}
          </p>

          <ul className="sig-list">
            {sigs.map((s, i) => {
              const status = s.status ?? (s.signed ? "unknown" : "unsigned");
              return (
                <li key={s.field || i} className="sig-item">
                  <div className="sig-top">
                    <Chip tone={TONE[status] ?? "muted"}>{t(STATUS_LABEL[status] ?? status)}</Chip>
                    {s.page != null && (
                      <button className="sig-jump" onClick={() => onJump(s.page!)} title={t("Go to page {n}", { n: s.page! })}>
                        {t("p.{n}", { n: s.page })}
                      </button>
                    )}
                  </div>

                  {s.field && <p className="sig-field">{s.field}</p>}
                  {s.summary && <p className="sig-summary">{s.summary}</p>}

                  {s.signed && (
                    <dl className="sig-meta">
                      {s.signer && (<><dt>{t("Signer")}</dt><dd>{s.signer}</dd></>)}
                      {s.certificate?.subject && (<><dt>{t("Certificate")}</dt><dd>{s.certificate.subject}{s.certificate.self_signed ? " " + t("(self-signed)") : ""}</dd></>)}
                      {s.certificate?.issuer && !s.certificate.self_signed && (<><dt>{t("Issued by")}</dt><dd>{s.certificate.issuer}</dd></>)}
                      {s.date && (<><dt>{t("Signed")}</dt><dd>{s.date}</dd></>)}
                      {s.reason && (<><dt>{t("Reason")}</dt><dd>{s.reason}</dd></>)}
                      {s.location && (<><dt>{t("Location")}</dt><dd>{s.location}</dd></>)}
                      {s.certify != null && CERTIFY_LABEL[s.certify] && (<><dt>{t("Certification")}</dt><dd>{t(CERTIFY_LABEL[s.certify])}</dd></>)}
                    </dl>
                  )}

                  {s.signed && s.modification && (
                    <p className={`sig-mod sig-mod--${s.modification}`}>{t(MOD_LABEL[s.modification] ?? s.modification)}</p>
                  )}

                  {s.details && s.details.length > 0 && (
                    <ul className="sig-details">
                      {s.details.map((d, di) => (
                        <li key={di}>{d}</li>
                      ))}
                    </ul>
                  )}
                </li>
              );
            })}
          </ul>
        </>
      )}
    </aside>
  );
}
