import { useState } from "react";
import type { useSignIn } from "../data/useSignIn";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

const DISMISSED = "arcaPhoneOfferDismissed";

/** After the first chat works: one optional Google sign-in that links the iPhone. Never blocks the chat. */
export function PhoneOffer({ signIn }: { signIn: ReturnType<typeof useSignIn> }) {
  const { t } = useLanguage();
  const [hidden, setHidden] = useState(() => { try { return localStorage.getItem(DISMISSED) === "1"; } catch { return false; } });
  const status = signIn.state.status;
  if (hidden || status === "linked" || status === "loading") return null;
  const waiting = status === "starting" || status === "waiting" || status === "saving";
  return <div className="phone-offer" role="group" aria-label={t("phoneOfferTitle")}>
    <span>{t(waiting ? "phoneOfferWaiting" : "phoneOfferTitle")}</span>
    {!waiting && <button type="button" className="text-button" onClick={() => void signIn.start()}>{t("phoneOfferLink")}</button>}
    <button type="button" className="icon-button subtle" aria-label={t("phoneOfferLater")} title={t("phoneOfferLater")}
      onClick={() => { setHidden(true); try { localStorage.setItem(DISMISSED, "1"); } catch { /* this session only */ } }}><Icon name="close" /></button>
  </div>;
}
