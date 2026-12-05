import type { ReactNode } from "react";
import { useLanguage } from "../strings/language";
import "../styles/sample.css";

/** A preview of what a place will hold: always tagged "Sample", dimmed, inert (nothing in it
 *  can be clicked or focused), with one line saying what fills it in. Never wrap real data.
 *  `open` keeps the tag and the line but leaves the body at full strength and clickable, for a
 *  sample people explore by hand (Connect's sample chats); whatever it holds must still send nothing. */
export function Sample({ hint, label, open = false, children }: { hint: string; label?: string; open?: boolean; children: ReactNode }) {
  const { t } = useLanguage();
  return <section className="sample" data-sample="" data-open={open || undefined} aria-label={label ? `${label} · ${t("sampleTag")}` : t("sampleTag")}>
    <p className="sample-head"><span className="sample-tag">{t("sampleTag")}</span><span className="sample-hint">{hint}</span></p>
    <div className="sample-body" inert={open ? undefined : true}>{children}</div>
  </section>;
}
