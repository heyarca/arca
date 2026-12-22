import type { ReactNode } from "react";
import arcaIcon from "../assets/arca-mac-icon.png?no-inline";

const icons = {
  chat: <g fill="currentColor" stroke="none"><path fillRule="evenodd" d="M8,3.5 H16 A6,6 0 0 1 22,9.5 V11.5 A6,6 0 0 1 16,17.5 H8 A6,6 0 0 1 2,11.5 V9.5 A6,6 0 0 1 8,3.5 Z M5.9,10.5 a1.6,1.6 0 1,0 3.2,0 a1.6,1.6 0 1,0 -3.2,0 Z M10.4,10.5 a1.6,1.6 0 1,0 3.2,0 a1.6,1.6 0 1,0 -3.2,0 Z M14.9,10.5 a1.6,1.6 0 1,0 3.2,0 a1.6,1.6 0 1,0 -3.2,0 Z"/><path d="M6.2,16 L5.2,21.6 L12,17 Z" stroke="currentColor" strokeWidth="1" strokeLinejoin="round"/></g>,
  library: <g fill="currentColor" stroke="none"><rect x="2.0" y="8.5" width="3" height="7" rx="1.5"/><rect x="6.25" y="5.5" width="3" height="13" rx="1.5"/><rect x="10.5" y="2.5" width="3" height="19" rx="1.5"/><rect x="14.75" y="5.5" width="3" height="13" rx="1.5"/><rect x="19.0" y="8.5" width="3" height="7" rx="1.5"/></g>,
  profile: <g fill="currentColor" stroke="none"><circle cx="12" cy="7.6" r="4.4"/><path d="M3.8 19.9C3.8 16.1 7.5 13.7 12 13.7C16.5 13.7 20.2 16.1 20.2 19.9C20.2 21 19.3 21.8 18.3 21.8H5.7C4.7 21.8 3.8 21 3.8 19.9Z"/></g>,
  search: <g><circle cx="10.5" cy="10.5" r="6.5" /><path d="m16 16 5 5" /></g>,
  close: <path d="m6 6 12 12M18 6 6 18" />,
  settings: <g><circle cx="12" cy="12" r="3.5" /><path d="m12 2 2 3 3-.2.8 3.2L21 10l-1.8 2 1.8 2-3.2 2-.8 3.2-3-.2-2 3-2-3-3 .2L6.2 16 3 14l1.8-2L3 10l3.2-2L7 4.8l3 .2Z" /></g>,
  chevron: <path d="m9 5 7 7-7 7" />,
  back: <path d="m15 5-7 7 7 7" />,
  import: <path d="M12 4v11m-5-5 5 5 5-5M5 20h14" />,
  arrow: <path d="M12 19V5m-6 6 6-6 6 6" />,
  sync: <path d="M3 11a9 9 0 0 1 16-5l2 2m0-5v5h-5M21 13a9 9 0 0 1-16 5l-2-2m0 5v-5h5" />,
  note: <path d="M5 3h10l4 4v14H5zm3 7h8m-8 4h8m-8 4h5" />,
  offline: <path d="m3 3 18 18M3.5 9a14 14 0 0 1 3-1.8m3.2-1A14 14 0 0 1 20.5 9M6 13a10 10 0 0 1 4.5-1.8m5 .6A10 10 0 0 1 18 13m-9.5 3a5.5 5.5 0 0 1 5.8-.6M12 20h.01" />,
  card: <g><rect x="2" y="4" width="20" height="16" rx="3"/><circle cx="8" cy="10" r="2"/><path d="M4.5 16c0-3.8 7-3.8 7 0M15 9h4M15 13h4"/></g>,
  display: <g><rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8M12 17v4"/></g>,
  sparkles: <path d="m12 3 2.4 6.6L21 12l-6.6 2.4L12 21l-2.4-6.6L3 12l6.6-2.4ZM4 2v4M2 4h4M20 17v5M17.5 19.5h5" />,
  globe: <g><circle cx="12" cy="12" r="9" /><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18M5 7h14M5 17h14"/></g>,
  link: <g><path d="m10 13 4-4M8 15l-2 2a4 4 0 0 1-5.7-5.7l4-4A4 4 0 0 1 10 7M14 17a4 4 0 0 0 5.7 0l4-4A4 4 0 0 0 18 7l-2 2" transform="translate(0 -1)" /></g>,
  plus: <path d="M12 4v16M4 12h16" />,
  folderAdd: <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2ZM12 10.5v5M9.5 13h5" />,
  more: <g fill="currentColor" stroke="none"><circle cx="5" cy="12" r="1.8"/><circle cx="12" cy="12" r="1.8"/><circle cx="19" cy="12" r="1.8"/></g>,
  pause: <g fill="currentColor" stroke="none"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></g>,
  play: <path d="m7 4 13 8-13 8Z" fill="currentColor" stroke="none" />,
  stop: <rect x="5" y="5" width="14" height="14" rx="2" fill="currentColor" stroke="none" />,
  thumbUp: <path d="M7 21H4a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1h3m0 10h10.5a2 2 0 0 0 2-1.6l1.5-7a2 2 0 0 0-2-2.4h-5l1-4a2.1 2.1 0 0 0-4-1.2L7 11v10Z" />,
  check: <path d="m5 12 4 4 10-10" />,
  insights: <g><path d="M9 18h6M10 21h4" /><path d="M12 3a6 6 0 0 0-3.6 10.8c.7.6 1.1 1.4 1.1 2.2V16h5v-.1c0-.8.4-1.6 1.1-2.2A6 6 0 0 0 12 3Z" /></g>,
  calendar: <g><rect x="3.5" y="5" width="17" height="15.5" rx="2.5" /><path d="M3.5 9.5h17M8 2.8v4.2M16 2.8v4.2" /></g>,
  store: <g><path d="M4.5 8h15l-1.2 11.2a2 2 0 0 1-2 1.8H7.7a2 2 0 0 1-2-1.8Z" /><path d="M8.5 10V7a3.5 3.5 0 0 1 7 0v3" /></g>,
  star: <path d="m12 3.5 2.6 5.3 5.9.9-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.3-4.1 5.9-.9Z" fill="currentColor" />,
  mic: <g><path d="M12 19v3" /><path d="M19 10v2a7 7 0 0 1-14 0v-2" /><rect x="9" y="2" width="6" height="13" rx="3" /></g>,
  wave: <g><path d="M3 10v4M7 7v10M11 4v16M15 7v10M19 10v4" strokeLinecap="round" /></g>,
  pin: <path d="M9 4h6l-1 6 3 3v1H7v-1l3-3ZM12 14v6" />,
  sidebarRight: <g><rect x="3" y="4" width="18" height="16" rx="3" /><path d="M15 4v16" /></g>,
  terminal: <g><rect x="3" y="4" width="18" height="16" rx="3" /><path d="m7 9 3 3-3 3M12 15h5" /></g>,
  edit: <path d="M4 20h4L19 9a2.8 2.8 0 0 0-4-4L4 16Zm9.5-13.5 4 4" />,
  people: <g><circle cx="9" cy="8" r="3.5" /><path d="M2.5 20c0-3.6 2.9-6 6.5-6s6.5 2.4 6.5 6" /><path d="M16 4.6a3.5 3.5 0 0 1 0 6.8M18 14.3c2.1.7 3.5 2.6 3.5 5.7" /></g>,
  forward: <path d="M14 5l7 7-7 7M21 12H9a6 6 0 0 0-6 6v1" />,
  bell: <path d="M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15ZM10 21h4" />,
  brush: <g><path d="M14.5 4.5 19.5 9.5 11 18l-5-5Z" /><path d="M6 13c-2 0-3.5 1.5-3.5 4v3.5H6c2.5 0 4-1.5 4-3.5" /></g>,
  info: <g><circle cx="12" cy="12" r="9" /><path d="M12 11v5.5M12 7.5h.01" /></g>,
  bolt: <path d="M13 2 4 14h7l-1 8 9-12h-7Z" />,
  split: <g><rect x="3" y="4" width="18" height="16" rx="3" /><path d="M12 4v16" /></g>,
  laptop: <g><rect x="4.5" y="5" width="15" height="10.5" rx="1.5" /><path d="M2.5 19h19" /></g>,
  branch: <g><circle cx="6.5" cy="5.5" r="2" /><circle cx="6.5" cy="18.5" r="2" /><circle cx="17.5" cy="7.5" r="2" /><path d="M6.5 7.5v9M17.5 9.5c0 4.5-5 4-9.6 7.6" /></g>,
} satisfies Record<string, ReactNode>;

export type IconName = keyof typeof icons;

export function Icon({ name }: { name: IconName }) {
  return (
    <svg aria-hidden="true" className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
      {icons[name]}
    </svg>
  );
}

export function ArcaMark() {
  return <img alt="" aria-hidden="true" className="arca-mark" src={arcaIcon} />;
}
