// Drawing a slide: one absolutely placed element per shape, from the shape's
// own data. Outlines are inline <svg> (no foreignObject), text is HTML over
// them, pictures are <img>, tables are HTML tables. Nothing here sets HTML
// from document content: every piece of text is a React child, every link
// address goes through `safeLink`. The same drawing serves the stage, the
// thumbnails and the slide show; only the scale around it differs.

import { Fragment, memo, useId, useMemo } from "react";
import type { ArrowHead, Fill, ShapeView, SlideView, Stroke, TableGrid, TextBody } from "../protocol";
import type { LocalShape } from "../slides/model";
import { PT, bodyIsEmpty, safeLink } from "../slides/text";

export type MediaUrl = (media: string) => string;

const cssFill = (f: Fill | null | undefined): string | undefined => (f && f.type === "solid" ? f.color : undefined);

/** A slide's background as a CSS background. */
export function backgroundStyle(bg: Fill | null, media: MediaUrl): React.CSSProperties {
  if (!bg) return { background: "#ffffff" };
  if (bg.type === "solid") return { background: bg.color };
  if (bg.type === "gradient") return { background: gradientCss(bg) };
  return { background: `center / cover no-repeat url("${media(bg.media).replace(/"/g, "%22")}")` };
}

function gradientCss(f: Extract<Fill, { type: "gradient" }>): string {
  // CSS angles run clockwise from "to top"; the contract's from left-to-right.
  const stops = f.stops.map((s) => `${s.color} ${Math.round(s.at * 1000) / 10}%`).join(", ");
  return `linear-gradient(${f.angle + 90}deg, ${stops})`;
}

// Outlines --------------------------------------------------------------------------------------------

const SHADES: Record<NonNullable<ShapeView["paths"]>[number]["shade"] & string, { color: string; opacity: number }> = {
  darken: { color: "#000000", opacity: 0.3 },
  darken_less: { color: "#000000", opacity: 0.15 },
  lighten: { color: "#ffffff", opacity: 0.4 },
  lighten_less: { color: "#ffffff", opacity: 0.2 },
};

function dashArray(s: Stroke): string | undefined {
  const w = Math.max(s.width, 1);
  switch (s.dash) {
    case "dash": return `${4 * w} ${3 * w}`;
    case "dot": return `${w} ${2 * w}`;
    case "dash_dot": return `${4 * w} ${2 * w} ${w} ${2 * w}`;
    default: return undefined;
  }
}

function headPath(h: ArrowHead): { d: string; filled: boolean } {
  switch (h) {
    case "triangle": return { d: "M0 0 L10 5 L0 10 Z", filled: true };
    case "arrow": return { d: "M1 0.5 L9 5 L1 9.5", filled: false };
    case "stealth": return { d: "M0 0 L10 5 L0 10 L3.5 5 Z", filled: true };
    case "diamond": return { d: "M0 5 L5 0 L10 5 L5 10 Z", filled: true };
    case "oval": return { d: "M5 0 A5 5 0 1 1 5 10 A5 5 0 1 1 5 0 Z", filled: true };
  }
}

function Marker({ id, head, stroke }: { id: string; head: ArrowHead; stroke: Stroke }) {
  const { d, filled } = headPath(head);
  const size = Math.max(10, stroke.width * 3.5);
  return (
    <marker id={id} viewBox="0 0 10 10" refX={head === "arrow" ? 8 : 6} refY="5" markerUnits="userSpaceOnUse" markerWidth={size} markerHeight={size} orient="auto-start-reverse">
      <path d={d} fill={filled ? stroke.color : "none"} stroke={filled ? "none" : stroke.color} strokeWidth={filled ? 0 : Math.max(1, 10 / size * stroke.width)} strokeLinejoin="miter" />
    </marker>
  );
}

function Outline({ shape, uid, media }: { shape: LocalShape; uid: string; media: MediaUrl }) {
  const paths = shape.paths;
  if (!paths || paths.length === 0) return null;
  const box = shape.stretch ?? { w: shape.w, h: shape.h };
  const vw = Math.max(box.w, 1);
  const vh = Math.max(box.h, 1);
  const fill = shape.fill;
  const line = shape.line;
  const gid = `${uid}g`;
  const pid = `${uid}p`;
  const startId = `${uid}s`;
  const endId = `${uid}e`;
  const flip = `${shape.flip_h ? "scaleX(-1) " : ""}${shape.flip_v ? "scaleY(-1)" : ""}`.trim();
  return (
    <svg className="sh-svg" width={Math.max(shape.w, 1)} height={Math.max(shape.h, 1)} viewBox={`0 0 ${vw} ${vh}`} preserveAspectRatio="none" style={flip ? { transform: flip } : undefined} aria-hidden="true">
      <defs>
        {fill?.type === "gradient" && (
          <linearGradient id={gid} gradientUnits="objectBoundingBox" gradientTransform={`rotate(${fill.angle} 0.5 0.5)`} x1="0" y1="0.5" x2="1" y2="0.5">
            {fill.stops.map((s, i) => <stop key={i} offset={s.at} stopColor={s.color} />)}
          </linearGradient>
        )}
        {fill?.type === "picture" && (
          <pattern id={pid} patternUnits="objectBoundingBox" width="1" height="1">
            <image href={media(fill.media)} width={vw} height={vh} preserveAspectRatio="xMidYMid slice" />
          </pattern>
        )}
        {line?.head && <Marker id={startId} head={line.head} stroke={line} />}
        {line?.tail && <Marker id={endId} head={line.tail} stroke={line} />}
      </defs>
      {paths.map((p, i) => {
        if (p.shade) {
          const sh = SHADES[p.shade];
          return <path key={i} d={p.d} fill={sh.color} fillOpacity={sh.opacity} stroke="none" />;
        }
        const paint = !p.fill || !fill ? "none" : fill.type === "solid" ? fill.color : fill.type === "gradient" ? `url(#${gid})` : `url(#${pid})`;
        return (
          <path
            key={i} d={p.d} fill={paint}
            stroke={p.stroke && line ? line.color : "none"} strokeWidth={p.stroke && line ? line.width : 0}
            strokeDasharray={p.stroke && line ? dashArray(line) : undefined} strokeLinejoin="round" strokeLinecap={line?.dash === "dot" ? "round" : "butt"}
            markerStart={p.stroke && line?.head ? `url(#${startId})` : undefined} markerEnd={p.stroke && line?.tail ? `url(#${endId})` : undefined}
          />
        );
      })}
    </svg>
  );
}

// Text ------------------------------------------------------------------------------------------------

export function paraStyle(p: TextBody["paras"][number], scale: number): React.CSSProperties {
  return {
    textAlign: p.align === "justify" ? "justify" : p.align,
    paddingLeft: p.margin,
    textIndent: p.list ? 0 : p.indent,
    lineHeight: p.line ?? 1.2,
    marginTop: p.before ? p.before * PT : undefined,
    marginBottom: p.after ? p.after * PT : undefined,
    minHeight: `${(p.line ?? 1.2) * p.end_size * PT * scale}px`,
    ["--mark-left" as string]: `${p.margin + p.indent}px`,
    ["--mark-width" as string]: `${Math.max(0, -p.indent)}px`,
  };
}

export function spanStyle(s: TextBody["paras"][number]["spans"][number], scale: number): React.CSSProperties {
  const size = s.size * PT * scale * (s.va ? 0.7 : 1);
  const deco = [s.u ? "underline" : "", s.s ? "line-through" : ""].filter(Boolean).join(" ");
  return {
    fontSize: size,
    color: s.color,
    fontWeight: s.b ? 700 : undefined,
    fontStyle: s.i ? "italic" : undefined,
    textDecoration: deco || undefined,
    verticalAlign: s.va === "sup" ? "super" : s.va === "sub" ? "sub" : undefined,
    background: s.bg,
    fontFamily: s.font ? `"${s.font.replace(/["\\]/g, "")}", var(--slide-font)` : undefined,
  };
}

/** The paragraphs of a text body. Spans carry `data-s` and paragraphs `data-p`, which is how typed text is read back. `links`: make addresses clickable (the slide show). */
export function TextParas({ body, links, editable }: { body: TextBody; links?: boolean; editable?: boolean }) {
  const scale = body.scale ?? 1;
  return (
    <>
      {body.paras.map((p, pi) => (
        <div key={pi} className={`tp${p.list ? " tp-list" : ""}${p.list && (p.align === "center" || p.align === "right") ? " tp-flow" : ""}`} data-p={pi} data-mark={p.mark} style={{ ...paraStyle(p, scale), fontSize: p.end_size * PT * scale }}>
          {p.spans.length === 0 ? <br /> : p.spans.map((s, si) => {
            const href = links ? safeLink(s.link) : null;
            const style = spanStyle(s, scale);
            return href ? (
              <a key={si} data-s={si} className="lk" href={href} target="_blank" rel="noopener noreferrer" style={style}>{s.t}</a>
            ) : (
              <span key={si} data-s={si} className={s.link && !editable ? "lk" : undefined} style={style}>{s.t}</span>
            );
          })}
        </div>
      ))}
    </>
  );
}

function TextBox({ body, w, h, links }: { body: TextBody; w: number; h: number; links?: boolean }) {
  const box = body.box ?? { x: 0, y: 0, w, h };
  const [l, t, r, b] = body.insets;
  const justify = body.anchor === "middle" ? "center" : body.anchor === "bottom" ? "flex-end" : "flex-start";
  return (
    <div
      className="sh-text"
      style={{
        left: box.x, top: box.y, width: box.w, height: box.h, padding: `${t}px ${r}px ${b}px ${l}px`, justifyContent: justify,
        whiteSpace: body.wrap ? "pre-wrap" : "pre", writingMode: body.vertical ? "vertical-rl" : undefined,
      }}
    >
      <TextParas body={body} links={links} />
    </div>
  );
}

// Pictures, tables, the rest ------------------------------------------------------------------------------

function Picture({ shape, media }: { shape: ShapeView; media: MediaUrl }) {
  const pic = shape.picture;
  if (!pic) return null;
  const [cl, ct, cr, cb] = pic.crop ?? [0, 0, 0, 0];
  const iw = shape.w / Math.max(0.01, 1 - cl - cr);
  const ih = shape.h / Math.max(0.01, 1 - ct - cb);
  const flip = `${shape.flip_h ? "scaleX(-1) " : ""}${shape.flip_v ? "scaleY(-1)" : ""}`.trim();
  return (
    <div className="sh-pic" style={flip ? { transform: flip } : undefined}>
      <img src={media(pic.media)} alt="" draggable={false} style={{ width: iw, height: ih, left: -cl * iw, top: -ct * ih }} />
    </div>
  );
}

function borderCss(s: Stroke | null | undefined): string {
  return s ? `${Math.max(0.5, s.width)}px ${s.dash ? "dashed" : "solid"} ${s.color}` : "none";
}

/** A cell whose text the editor draws in place of the paragraphs (the editor is a child of the cell, so it sits exactly where the text was). */
export type CellEdit = { shape: number; row: number; col: number; node: React.ReactNode };

function Table({ grid, links, edit }: { grid: TableGrid; links?: boolean; edit?: CellEdit }) {
  return (
    <table className="sh-table">
      <colgroup>{grid.cols.map((w, i) => <col key={i} style={{ width: w }} />)}</colgroup>
      <tbody>
        {grid.rows.map((row, ri) => (
          <tr key={ri} style={{ height: row.height }}>
            {row.cells.map((c, ci) => {
              if (c.covered) return null;
              const [bt, br, bb, bl] = c.borders ?? [null, null, null, null];
              const [l, t, r, b] = c.text.insets;
              return (
                <td
                  key={ci} colSpan={c.span} rowSpan={c.row_span} data-cell={`${ri}:${ci}`} className={edit && edit.row === ri && edit.col === ci ? "td-editing" : undefined}
                  style={{
                    whiteSpace: "pre-wrap", background: cssFill(c.fill), borderTop: borderCss(bt), borderRight: borderCss(br), borderBottom: borderCss(bb), borderLeft: borderCss(bl),
                    padding: `${t}px ${r}px ${b}px ${l}px`, verticalAlign: c.text.anchor === "middle" ? "middle" : c.text.anchor === "bottom" ? "bottom" : "top",
                  }}
                >
                  {edit && edit.row === ri && edit.col === ci ? edit.node : <TextParas body={c.text} links={links} />}
                </td>
              );
            })}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export type ShapeElProps = {
  shape: LocalShape;
  media: MediaUrl;
  /** The text is drawn by the editor over the shape: draw none here. */
  hideText?: boolean;
  links?: boolean;
  /** The cell of this table that is being typed in. */
  cellEdit?: CellEdit;
  /** Marks a shape drawn behind the slide's own, which is not selectable. */
  inherited?: boolean;
};

/** One shape; redrawn only when its object (or the props) changed. */
export const ShapeEl = memo(function ShapeEl({ shape, media, hideText, links, inherited, cellEdit }: ShapeElProps) {
  const uid = `sh${useId().replace(/:/g, "")}`;
  const rot = shape.rot ?? 0;
  const label = shape.kind === "chart" || shape.kind === "other" ? shape.label ?? shape.kind : null;
  const style: React.CSSProperties = {
    left: shape.x, top: shape.y, width: Math.max(shape.w, 0), height: Math.max(shape.h, 0), transform: rot ? `rotate(${rot}deg)` : undefined,
  };
  return (
    <div className={`sh sh-${shape.kind}${inherited ? " sh-inh" : ""}`} data-shape={inherited ? undefined : shape.id} data-empty={shape.placeholder && shape.text && bodyIsEmpty(shape.text) ? "" : undefined} style={style}>
      <Outline shape={shape} uid={uid} media={media} />
      {shape.picture && <Picture shape={shape} media={media} />}
      {shape.table && <Table grid={shape.table} links={links} edit={cellEdit} />}
      {label !== null && (
        <div className="sh-label" aria-label={label}>
          <span>{label}</span>
        </div>
      )}
      {shape.text && !hideText && <TextBox body={shape.text} w={shape.w} h={shape.h} links={links} />}
    </div>
  );
});

export type SlideCanvasProps = {
  slide: SlideView | undefined;
  width: number;
  height: number;
  media: MediaUrl;
  /** Shapes drawn from another object while a gesture is on (id to its stand-in). */
  override?: ReadonlyMap<number, LocalShape>;
  /** The shape whose text the editor draws. */
  hideTextOf?: number | null;
  /** The table cell whose text the editor draws. */
  cellEdit?: CellEdit | null;
  links?: boolean;
};

/** The slide at its own size in CSS pixels; whoever shows it scales it. */
export const SlideCanvas = memo(function SlideCanvas({ slide, width, height, media, override, hideTextOf, cellEdit, links }: SlideCanvasProps) {
  const bg = useMemo(() => backgroundStyle(slide?.background ?? null, media), [slide?.background, media]);
  return (
    <div className="slide-canvas" style={{ width, height, ...bg }}>
      {slide && (
        <Fragment>
          {slide.inherited.map((s, i) => <ShapeEl key={`i${i}`} shape={s} media={media} links={links} inherited />)}
          {slide.shapes.map((s) => (
            <ShapeEl key={s.id} shape={override?.get(s.id) ?? s} media={media} hideText={hideTextOf === s.id} links={links} cellEdit={cellEdit && cellEdit.shape === s.id ? cellEdit : undefined} />
          ))}
        </Fragment>
      )}
    </div>
  );
});
