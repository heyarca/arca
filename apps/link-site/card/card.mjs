import { min, fullName, vcardPath } from "./profile.mjs";

const ko = navigator.language.toLowerCase().split("-")[0] === "ko";
document.documentElement.lang = ko ? "ko" : "en";
if (location.pathname.replace(/\/$/, "") === `/c/${min.handle}`) {
  renderCard();
} else {
  const missing = document.querySelector("#missing");
  missing.textContent = ko ? "명함을 찾을 수 없습니다." : "Card not found.";
  missing.hidden = false;
}

function renderCard() {
  const code = new URLSearchParams(location.search).get("t");
  const prefix = code && code.length <= 16 && !/[^A-Za-z0-9]/.test(code) ? `(#${code}) ` : "";
  const greeting = ko ? "안녕하세요 민성님, 오늘 만나서 반가웠어요!" : "Hi Minsung, great meeting you today!";
  const message = prefix + greeting;
  const body = encodeURIComponent(message);
  const isiOS = /iPad|iPhone|iPod/.test(navigator.userAgent)
    || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const channels = [
    ["imessage", ko ? "문자 / iMessage" : "Messages", `sms:${min.phone}${isiOS ? "&" : "?"}body=${body}`],
    ["instagram", "Instagram", `https://ig.me/m/${min.instagram}?text=${body}`],
    ["whatsapp", "WhatsApp", `https://wa.me/${min.phone.slice(1)}?text=${body}`],
    ["linkedin", "LinkedIn", min.linkedIn],
    ["x", "X", min.x],
  ];

  document.title = `${fullName} | Arca Ring`;
  document.querySelector("#portrait").src = min.photo;
  document.querySelector("h1").textContent = fullName;
  document.querySelector("#role").textContent = `${min.role}, ${min.organization}`;
  const save = document.querySelector("#save");
  save.href = vcardPath;
  save.textContent = ko ? "연락처 저장" : "Save contact";
  document.querySelector("#question").textContent = ko ? "어디로 연락할까요?" : "Where should we talk?";
  document.querySelector("#message").textContent = message;
  for (const [icon, label, href] of channels) {
    const link = document.createElement("a");
    link.className = icon === "x" ? "secondary" : "channel";
    link.href = href;
    const mark = document.createElement("span");
    mark.className = "brand";
    mark.style.setProperty("--icon", `url("/card/icons/${icon}.svg")`);
    mark.setAttribute("aria-hidden", "true");
    link.append(mark, label);
    document.querySelector("nav").append(link);
  }
  document.querySelector("main").hidden = false;
}
