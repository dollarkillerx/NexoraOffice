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
export const IconMarkdown = () => <Icon><rect x="2.5" y="5" width="15" height="10" rx="2" /><path d="M5 12.5v-5l2.5 3 2.5-3v5M13 7.5v5M11.5 11l1.5 1.5 1.5-1.5" /></Icon>;
export const IconWord = () => <Icon><path d="M5.5 3.5h6l3 3v10h-9z" /><path d="M11.5 3.5v3h3" /><path d="m7 9.5 1 4 1-3 1 3 1-4" /></Icon>;
export const IconSlides = () => <Icon><rect x="3" y="4.5" width="14" height="9.5" rx="1.6" /><path d="M10 14v2.5M7 16.5h6M6.5 10.5 9 8l2 2 2.5-3" /></Icon>;
export const IconAlignJustify = () => <Icon><path d="M4 5h12M4 9h12M4 13h12M4 17h12" /></Icon>;
export const IconIndentIn = () => <Icon><path d="M4 5h12M9 9h7M9 13h7M4 17h12M4 8.5 7 11 4 13.5z" /></Icon>;
export const IconIndentOut = () => <Icon><path d="M4 5h12M9 9h7M9 13h7M4 17h12M7 8.5 4 11l3 2.5z" /></Icon>;
export const IconClearFormat = () => <Icon><path d="M4 5h9M8.5 5 7 15M5.5 15h6M12 11l4 4M16 11l-4 4" /></Icon>;
export const IconFile = () => <Icon><path d="M5.5 3.5h6l3 3v10h-9z" /><path d="M11.5 3.5v3h3" /></Icon>;
export const IconHeading = () => <Icon><path d="M5 4v12M13 4v12M5 10h8" /></Icon>;
export const IconBullet = () => <Icon><path d="M8 5.5h8M8 10h8M8 14.5h8" /><circle cx="4.5" cy="5.5" r="0.9" fill="currentColor" /><circle cx="4.5" cy="10" r="0.9" fill="currentColor" /><circle cx="4.5" cy="14.5" r="0.9" fill="currentColor" /></Icon>;
export const IconNumbered = () => <Icon><path d="M9 5.5h7.5M9 10h7.5M9 14.5h7.5M4 4.5l1.2-.7v3M3.8 11.7c.3-.9 2-.9 2 0 0 .8-2 1.3-2 2.3h2" /></Icon>;
export const IconTask = () => <Icon><rect x="3.5" y="4" width="5" height="5" rx="1" /><path d="m4.7 6.5 1.1 1.1 1.7-2M11 6.5h5.5M11 13.5h5.5" /><rect x="3.5" y="11" width="5" height="5" rx="1" /></Icon>;
export const IconQuote = () => <Icon><path d="M4 5v10M8 6h8M8 10h8M8 14h5" /></Icon>;
export const IconCodeBlock = () => <Icon><path d="m7.5 6.5-3.5 3.5 3.5 3.5M12.5 6.5l3.5 3.5-3.5 3.5" /></Icon>;
export const IconInlineCode = () => <Icon><path d="m8 7-3 3 3 3M12 7l3 3-3 3" /></Icon>;
export const IconLink = () => <Icon><path d="M8.5 11.5a3 3 0 0 0 4.2 0l2.3-2.3a3 3 0 0 0-4.2-4.2l-.8.8M11.5 8.5a3 3 0 0 0-4.2 0L5 10.8a3 3 0 0 0 4.2 4.2l.8-.8" /></Icon>;
export const IconTable = () => <Icon><rect x="3.5" y="4.5" width="13" height="11" rx="1.5" /><path d="M3.5 8.5h13M3.5 12h13M9 4.5v11" /></Icon>;
export const IconRule = () => <Icon><path d="M4 10h12" strokeWidth="2.2" /></Icon>;
export const IconEye = () => <Icon><path d="M2.5 10S5.5 4.5 10 4.5 17.5 10 17.5 10 14.5 15.5 10 15.5 2.5 10 2.5 10z" /><circle cx="10" cy="10" r="2.3" /></Icon>;
export const IconImage = () => <Icon><rect x="3.5" y="4.5" width="13" height="11" rx="1.8" /><circle cx="7.5" cy="8.5" r="1.2" /><path d="m4 14 4-3.5 3 2.5 2-1.5 3.5 3" /></Icon>;
export const IconChevron = () => <Icon size={16}><path d="m5 8 5 5 5-5" /></Icon>;
export const IconCopy = () => <Icon><rect x="7" y="7" width="9" height="9" rx="1.8" /><path d="M13 7V5.5A1.5 1.5 0 0 0 11.5 4h-6A1.5 1.5 0 0 0 4 5.5v6A1.5 1.5 0 0 0 5.5 13H7" /></Icon>;
export const IconSparkle = () => <Icon size={14}><path d="m10 3 1.6 4.4L16 9l-4.4 1.6L10 15l-1.6-4.4L4 9l4.4-1.6z" fill="currentColor" stroke="none" /></Icon>;
export const IconGlobe = () => <Icon><circle cx="10" cy="10" r="6.5" /><path d="M3.5 10h13M10 3.5c2 2 2.8 4 2.8 6.5S12 14.500 10 16.500c-2-2-2.800-4-2.800-6.500S8 5.500 10 3.500z" /></Icon>;
export const IconShare = () => <Icon><circle cx="14.5" cy="5" r="2.3" /><circle cx="5.5" cy="10" r="2.3" /><circle cx="14.5" cy="15" r="2.3" /><path d="m7.6 8.9 4.8-2.8M7.6 11.1l4.8 2.8" /></Icon>;

// Presentation editor.
export const IconMore = () => <Icon><circle cx="4.5" cy="10" r="1.2" fill="currentColor" /><circle cx="10" cy="10" r="1.2" fill="currentColor" /><circle cx="15.5" cy="10" r="1.2" fill="currentColor" /></Icon>;
export const IconPlay = () => <Icon><path d="M6 4.5v11l9-5.5z" /></Icon>;
export const IconTextBox = () => <Icon><rect x="3" y="4" width="14" height="12" rx="1" strokeDasharray="2 2" /><path d="M7 7.5h6M10 7.5v6" /></Icon>;
export const IconRect = () => <Icon><rect x="3.5" y="5.5" width="13" height="9" /></Icon>;
export const IconRoundRect = () => <Icon><rect x="3.5" y="5.5" width="13" height="9" rx="3" /></Icon>;
export const IconEllipse = () => <Icon><ellipse cx="10" cy="10" rx="7" ry="5" /></Icon>;
export const IconTriangle = () => <Icon><path d="M10 4.5 16.5 15.5h-13z" /></Icon>;
export const IconArrowShape = () => <Icon><path d="M3.5 8h7V5l6 5-6 5v-3h-7z" /></Icon>;
export const IconLineShape = () => <Icon><path d="M4 15 16 5" /></Icon>;
export const IconToFront = () => <Icon><rect x="3.5" y="3.5" width="8" height="8" /><rect x="8.5" y="8.5" width="8" height="8" fill="currentColor" fillOpacity=".25" /></Icon>;
export const IconToBack = () => <Icon><rect x="8.5" y="8.5" width="8" height="8" /><rect x="3.5" y="3.5" width="8" height="8" fill="currentColor" fillOpacity=".25" /></Icon>;
export const IconTrash = () => <Icon><path d="M4.5 6h11M8 6V4h4v2M6 6l.6 10h6.8L14 6" /></Icon>;
export const IconLineColor = () => <Icon><rect x="4" y="4" width="12" height="12" rx="1" /><path d="M4 18h12" strokeWidth="2.4" /></Icon>;
