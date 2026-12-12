// The few icons, drawn as inline SVG. All use currentColor and a 20px box.

import type { ReactNode } from "react";

function Icon({ children, size = 20 }: { children: ReactNode; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
      {children}
    </svg>
  );
}

export const IconBack = () => <Icon><path d="M12 4 6 10l6 6" /></Icon>;
export const IconClose = () => <Icon><path d="M5 5l10 10M15 5 5 15" /></Icon>;
export const IconCheck = () => <Icon><path d="m4.5 10.5 3.5 3.5 7.5-8" /></Icon>;
export const IconUndo = () => <Icon><path d="M7.5 5 4 8.5 7.5 12" /><path d="M4 8.5h8a4 4 0 0 1 0 8H8" /></Icon>;
export const IconRedo = () => <Icon><path d="M12.5 5 16 8.5 12.5 12" /><path d="M16 8.5H8a4 4 0 0 0 0 8h4" /></Icon>;
export const IconBold = () => <Icon><path d="M6 4h4.5a3 3 0 0 1 0 6H6zM6 10h5.5a3 3 0 0 1 0 6H6z" /></Icon>;
export const IconItalic = () => <Icon><path d="M8 4h6M6 16h6M11.5 4 8.5 16" /></Icon>;
export const IconUnderline = () => <Icon><path d="M6 4v6a4 4 0 0 0 8 0V4M5 17h10" /></Icon>;
export const IconStrike = () => <Icon><path d="M5 10h10M13.5 6.5C13 5 11.8 4 10 4c-2 0-3.5 1-3.5 2.7 0 1.4 1 2.1 3.5 3.3M6.5 13.5C7 15 8.2 16 10 16c2 0 3.5-1 3.5-2.7" /></Icon>;
export const IconTextColor = () => <Icon><path d="m6 13 4-9 4 9M7.4 10h5.2" /><path d="M4 17h12" strokeWidth="2.4" /></Icon>;
export const IconFill = () => <Icon><path d="m4 11 5-6 6 6-5 5z" /><path d="M16 14c0 1-.7 2-1.5 2S13 15 13 14s1.5-2.5 1.5-2.5S16 13 16 14z" /><path d="M4 18h12" strokeWidth="2.4" /></Icon>;
export const IconAlignLeft = () => <Icon><path d="M4 5h12M4 9h8M4 13h12M4 17h8" /></Icon>;
export const IconAlignCenter = () => <Icon><path d="M4 5h12M6 9h8M4 13h12M6 17h8" /></Icon>;
export const IconAlignRight = () => <Icon><path d="M4 5h12M8 9h8M4 13h12M8 17h8" /></Icon>;
export const IconWrap = () => <Icon><path d="M4 5h12M4 10h9.5a2.5 2.5 0 0 1 0 5H11" /><path d="m12.5 13-1.5 2 1.5 2M4 15h4" /></Icon>;
export const IconVersions = () => <Icon><circle cx="10" cy="10" r="6.5" /><path d="M10 6.5V10l2.5 1.5" /></Icon>;
export const IconHistory = () => <Icon><path d="M4 10a6 6 0 1 0 2-4.5L4 7.5" /><path d="M4 4v3.5h3.5M10 7v3.2l2 1.3" /></Icon>;
export const IconAi = () => <Icon><path d="m10 3 1.6 4.4L16 9l-4.4 1.6L10 15l-1.6-4.4L4 9l4.4-1.6z" /><path d="m15.5 13.5.6 1.4 1.4.6-1.4.6-.6 1.4-.6-1.4-1.4-.6 1.4-.6z" strokeWidth="1.2" /></Icon>;
export const IconDownload = () => <Icon><path d="M10 4v8m-3.5-3L10 12.5 13.5 9M4 16h12" /></Icon>;
export const IconMenu = () => <Icon><path d="M4 6h12M4 10h12M4 14h12" /></Icon>;
export const IconPlus = () => <Icon><path d="M10 4v12M4 10h12" /></Icon>;
export const IconPeople = () => <Icon><circle cx="8" cy="7.5" r="2.7" /><path d="M3 16c.4-2.7 2.3-4.3 5-4.3s4.6 1.6 5 4.3" /><path d="M13 5.2a2.4 2.4 0 0 1 0 4.6M14.5 11.8c1.4.6 2.2 1.9 2.5 4.2" /></Icon>;
export const IconUpload = () => <Icon><path d="M10 13V5m-3.5 3L10 4.5 13.5 8M4 16h12" /></Icon>;
export const IconSheet = () => <Icon><rect x="3.5" y="4" width="13" height="12" rx="2" /><path d="M3.5 8.5h13M8 8.5V16" /></Icon>;
export const IconChevron = () => <Icon size={16}><path d="m5 8 5 5 5-5" /></Icon>;
export const IconCopy = () => <Icon><rect x="7" y="7" width="9" height="9" rx="1.8" /><path d="M13 7V5.5A1.5 1.5 0 0 0 11.5 4h-6A1.5 1.5 0 0 0 4 5.5v6A1.5 1.5 0 0 0 5.5 13H7" /></Icon>;
export const IconSparkle = () => <Icon size={14}><path d="m10 3 1.6 4.4L16 9l-4.4 1.6L10 15l-1.6-4.4L4 9l4.4-1.6z" fill="currentColor" stroke="none" /></Icon>;
export const IconGlobe = () => <Icon><circle cx="10" cy="10" r="6.5" /><path d="M3.5 10h13M10 3.5c2 2 2.8 4 2.8 6.5S12 14.500 10 16.500c-2-2-2.800-4-2.800-6.500S8 5.500 10 3.500z" /></Icon>;
export const IconShare = () => <Icon><circle cx="14.5" cy="5" r="2.3" /><circle cx="5.5" cy="10" r="2.3" /><circle cx="14.5" cy="15" r="2.3" /><path d="m7.6 8.9 4.8-2.8M7.6 11.1l4.8 2.8" /></Icon>;
