// Markdown source to React elements, for the preview. The `marked` lexer cuts
// the source into tokens (it is used for nothing else: no HTML comes out of
// it); this file is the one place that maps tokens to elements, and it makes
// only elements: no innerHTML anywhere, raw HTML in the source is shown as
// text, a link is made only for http, https, mailto and in-page addresses, and
// a picture is not fetched until asked for.

import { Lexer, type Token, type Tokens } from "marked";
import type { ReactNode } from "react";

/** What the preview needs to know about pictures and the task boxes. */
export type RenderOptions = {
  /** Whether a remote picture may be loaded now (the document's switch, or a click on that one picture). */
  imageLoaded: (href: string) => boolean;
  /** Ask for one picture to be loaded. */
  loadImage: (href: string) => void;
  /** Called with the source offset of a task box when it is clicked; absent when the document cannot be edited. */
  toggleTask?: (offset: number) => void;
  /** Words for the preview: what the placeholder says and how a task box is named. */
  words: { loadPicture: string; picture: string; task: string };
};

const SAFE_LINK = /^(https?:|mailto:|#)/i;
const REMOTE_IMAGE = /^https?:/i;
const DATA_IMAGE = /^data:image\/(png|jpeg|gif|webp)[;,]/i;

export const isSafeLink = (href: string): boolean => SAFE_LINK.test(href.trim());
export const isRemoteImage = (href: string): boolean => REMOTE_IMAGE.test(href.trim());
export const isDataImage = (href: string): boolean => DATA_IMAGE.test(href.trim());

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };

/** The few character references people write by hand; anything else stays as typed. */
export function decodeEntities(text: string): string {
  return text.replace(/&(?:#(\d{1,7})|#[xX]([0-9a-fA-F]{1,6})|([a-zA-Z]+));/g, (all, dec: string | undefined, hex: string | undefined, name: string | undefined) => {
    if (name) return ENTITIES[name] ?? all;
    const code = dec ? Number(dec) : parseInt(hex!, 16);
    return code > 0 && code <= 0x10ffff && !(code >= 0xd800 && code <= 0xdfff) ? String.fromCodePoint(code) : all;
  });
}

/** An id for a heading: its text in lower case with runs of other characters turned into one hyphen; the same text twice gets -1, -2. */
export function slugger(): (text: string) => string {
  const seen = new Map<string, number>();
  return (text) => {
    const base = text.toLowerCase().trim().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-+|-+$/g, "") || "section";
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    return n === 0 ? base : `${base}-${n}`;
  };
}

/** The host a remote picture comes from, to show on its placeholder. */
export function hostOf(href: string): string {
  try {
    return new URL(href.trim()).host;
  } catch {
    return "";
  }
}

/** The plain text of some inline tokens (a heading's id, a picture's alt text). */
function plain(tokens: Token[] | undefined): string {
  let out = "";
  for (const t of tokens ?? []) {
    if ("tokens" in t && t.tokens) out += plain(t.tokens);
    else if (t.type === "br") out += " ";
    else if ("text" in t && typeof t.text === "string") out += t.type === "text" || t.type === "escape" ? decodeEntities(t.text) : t.text;
  }
  return out;
}

/** `boxes` are where the task boxes of the source are, in order; null when they cannot be told apart reliably, and then the boxes are shown but not clickable. */
type Ctx = { options: RenderOptions; slug: (text: string) => string; boxes: number[] | null; seen: { n: number } };

function inline(tokens: Token[] | undefined, ctx: Ctx): ReactNode[] {
  return (tokens ?? []).map((t, i) => inlineToken(t, ctx, i));
}

function inlineToken(t: Token, ctx: Ctx, key: number): ReactNode {
  switch (t.type) {
    case "text": {
      const x = t as Tokens.Text;
      return x.tokens ? <span key={key}>{inline(x.tokens, ctx)}</span> : decodeEntities(x.text);
    }
    case "escape":
      return (t as Tokens.Escape).text;
    case "strong":
      return <strong key={key}>{inline((t as Tokens.Strong).tokens, ctx)}</strong>;
    case "em":
      return <em key={key}>{inline((t as Tokens.Em).tokens, ctx)}</em>;
    case "del":
      return <del key={key}>{inline((t as Tokens.Del).tokens, ctx)}</del>;
    case "codespan":
      return <code key={key}>{(t as Tokens.Codespan).text}</code>;
    case "br":
      return <br key={key} />;
    case "html":
      // Raw HTML is text: what was typed shows as typed.
      return (t as Tokens.HTML).text;
    case "link": {
      const x = t as Tokens.Link;
      const content = inline(x.tokens, ctx);
      if (!isSafeLink(x.href)) return <span key={key}>{content}</span>;
      const inPage = x.href.trim().startsWith("#");
      return (
        <a key={key} href={x.href.trim()} title={x.title ?? undefined} {...(inPage ? {} : { target: "_blank", rel: "noopener noreferrer" })}>
          {content}
        </a>
      );
    }
    case "image":
      return <Picture key={key} token={t as Tokens.Image} options={ctx.options} />;
    default:
      return "text" in t && typeof t.text === "string" ? t.text : "";
  }
}

/** A picture: shown for an inline data image, otherwise a placeholder until asked for. Nothing is requested before that. */
function Picture({ token, options }: { token: Tokens.Image; options: RenderOptions }) {
  const alt = plain(token.tokens) || token.text;
  const href = token.href.trim();
  if (isDataImage(href) || (isRemoteImage(href) && options.imageLoaded(href))) {
    return <img src={href} alt={alt} title={token.title ?? undefined} loading="lazy" referrerPolicy="no-referrer" className="md-image" />;
  }
  if (!isRemoteImage(href)) return <span className="md-image-text">{alt}</span>;
  const host = hostOf(href);
  return (
    <button type="button" className="md-image-placeholder" title={options.words.loadPicture} onClick={() => options.loadImage(href)}>
      <span className="md-image-alt">{alt || options.words.picture}</span>
      {host ? <span className="md-image-host">{host}</span> : null}
    </button>
  );
}

function listItem(item: Tokens.ListItem, ctx: Ctx, key: number): ReactNode {
  let checkbox: ReactNode = null;
  const body: Token[] = [];
  for (const t of item.tokens) {
    if (t.type === "checkbox") {
      const box = t as Tokens.Checkbox;
      const at = ctx.boxes?.[ctx.seen.n];
      ctx.seen.n++;
      const toggle = ctx.options.toggleTask;
      checkbox = (
        <input
          type="checkbox" className="md-task" checked={box.checked} aria-label={ctx.options.words.task}
          disabled={!toggle || at === undefined} readOnly={!toggle} onChange={() => at !== undefined && toggle?.(at)}
        />
      );
    } else body.push(t);
  }
  return (
    <li key={key} className={item.task ? "md-task-item" : undefined}>
      {checkbox}
      {blocks(body, ctx, item.loose)}
    </li>
  );
}

function table(t: Tokens.Table, ctx: Ctx, key: number): ReactNode {
  const align = (i: number) => (t.align[i] ?? undefined) as "left" | "center" | "right" | undefined;
  return (
    <div key={key} className="md-table-wrap">
      <table>
        <thead>
          <tr>
            {t.header.map((c, i) => <th key={i} style={{ textAlign: align(i) }}>{inline(c.tokens, ctx)}</th>)}
          </tr>
        </thead>
        <tbody>
          {t.rows.map((row, r) => (
            <tr key={r}>
              {row.map((c, i) => <td key={i} style={{ textAlign: align(i) }}>{inline(c.tokens, ctx)}</td>)}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Block tokens to elements. The paragraphs of a tight list item are shown without the paragraph element. */
function blocks(tokens: Token[], ctx: Ctx, loose = true): ReactNode[] {
  const out: ReactNode[] = [];
  tokens.forEach((t, i) => {
    switch (t.type) {
      case "space":
      case "def":
        return;
      case "heading": {
        const h = t as Tokens.Heading;
        const Tag = `h${Math.min(6, Math.max(1, h.depth))}` as "h1";
        out.push(<Tag key={i} id={ctx.slug(plain(h.tokens))}>{inline(h.tokens, ctx)}</Tag>);
        return;
      }
      case "paragraph":
        out.push(loose ? <p key={i}>{inline((t as Tokens.Paragraph).tokens, ctx)}</p> : <span key={i} className="md-tight">{inline((t as Tokens.Paragraph).tokens, ctx)}</span>);
        return;
      case "text": {
        const x = t as Tokens.Text;
        out.push(<span key={i} className="md-tight">{x.tokens ? inline(x.tokens, ctx) : decodeEntities(x.text)}</span>);
        return;
      }
      case "code": {
        const c = t as Tokens.Code;
        out.push(<pre key={i}><code className={c.lang ? `language-${c.lang.split(/\s/)[0]}` : undefined}>{c.text}</code></pre>);
        return;
      }
      case "blockquote":
        out.push(<blockquote key={i}>{blocks((t as Tokens.Blockquote).tokens, ctx)}</blockquote>);
        return;
      case "hr":
        out.push(<hr key={i} />);
        return;
      case "list": {
        const l = t as Tokens.List;
        const Tag = l.ordered ? "ol" : "ul";
        const items = l.items.map((item, n) => listItem(item, ctx, n));
        out.push(<Tag key={i} start={l.ordered && l.start !== 1 && l.start !== "" ? l.start : undefined}>{items}</Tag>);
        return;
      }
      case "table":
        out.push(table(t as Tokens.Table, ctx, i));
        return;
      case "html":
        out.push(<pre key={i} className="md-html-text">{(t as Tokens.HTML).text.replace(/\n+$/, "")}</pre>);
        return;
      default:
        if ("text" in t && typeof t.text === "string") out.push(<p key={i}>{t.text}</p>);
    }
  });
  return out;
}

const TASK_LINE = /^[ \t>]*(?:[-*+]|\d{1,9}[.)])[ \t]+(\[[ xX]\])(?=[ \t]|$)/;
const FENCE = /^[ \t>]*(`{3,}|~{3,})/;

/** Where the `[ ]` or `[x]` of every task item sits in the source, in order, leaving out lines inside fenced code. */
export function taskOffsets(source: string): number[] {
  const found: number[] = [];
  let fence: string | null = null;
  let at = 0;
  for (const line of source.split("\n")) {
    const f = FENCE.exec(line);
    if (fence) {
      if (f && f[1]![0] === fence[0] && f[1]!.length >= fence.length && line.slice(f[0].length).trim() === "") fence = null;
    } else if (f) {
      fence = f[1]!;
    } else {
      const m = TASK_LINE.exec(line);
      if (m) found.push(at + m[0].length - m[1]!.length);
    }
    at += line.length + 1;
  }
  return found;
}

/** The preview of a source as elements. */
export function renderMarkdown(source: string, options: RenderOptions): ReactNode {
  const tokens = new Lexer({ gfm: true, breaks: false }).lex(source);
  const ctx: Ctx = { options, slug: slugger(), boxes: taskOffsets(source), seen: { n: 0 } };
  const out = blocks(tokens, ctx);
  // If the lexer saw a different number of task boxes than the lines say, the lines are not to be trusted: no box is clickable.
  if (ctx.seen.n !== ctx.boxes!.length) {
    ctx.boxes = null;
    ctx.seen.n = 0;
    return <>{blocks(tokens, ctx)}</>;
  }
  return <>{out}</>;
}

/** Flip the task box whose `[` is at `offset`: the edit to make, or null when no box is there (the source moved on). */
export function toggleTaskEdit(source: string, offset: number): { at: number; del: number; ins: string } | null {
  const m = /^\[([ xX])\]/.exec(source.slice(offset, offset + 3));
  return m ? { at: offset + 1, del: 1, ins: m[1] === " " ? "x" : " " } : null;
}
