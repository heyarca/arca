import type { ReactNode } from "react";
import { useLanguage } from "../strings/language";
import "../styles/sample.css";

/** A preview of what a place will hold: always tagged "Sample", dimmed, inert (nothing in it
 *  can be clicked or focused), with one line saying what fills it in. Never wrap real data. */
export function Sample({ hint, label, children }: { hint: string; label?: string; children: ReactNode }) {
  const { t } = useLanguage();
  return <section className="sample" data-sample="" aria-label={label ? `${label} · ${t("sampleTag")}` : t("sampleTag")}>
    <p className="sample-head"><span className="sample-tag">{t("sampleTag")}</span><span className="sample-hint">{hint}</span></p>
    <div className="sample-body" inert>{children}</div>
  </section>;
}
