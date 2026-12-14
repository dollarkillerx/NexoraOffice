import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { applyEdits } from "../text/ot";
import { decodeEntities, renderMarkdown, slugger, taskOffsets, toggleTaskEdit, type RenderOptions } from "./render";

const words = { loadPicture: "Load picture", picture: "Picture", task: "Task" };

function options(extra: Partial<RenderOptions> = {}): RenderOptions {
  return { imageLoaded: () => false, loadImage: () => {}, words, ...extra };
}

const html = (source: string, extra: Partial<RenderOptions> = {}) => renderToStaticMarkup(<>{renderMarkdown(source, options(extra))}</>);

describe("blocks and inline marks", () => {
  it("makes headings with ids, repeated ones numbered", () => {
    expect(html("# Hello World\n\n## Hello World\n\n### 你好")).toBe(
      '<h1 id="hello-world">Hello World</h1><h2 id="hello-world-1">Hello World</h2><h3 id="你好">你好</h3>',
    );
  });

  it("makes emphasis, strikethrough and code", () => {
    expect(html("**b** *i* ~~s~~ `c`")).toBe("<p><strong>b</strong> <em>i</em> <del>s</del> <code>c</code></p>");
  });

  it("makes quotes, rules and fenced code with its language", () => {
    expect(html("> quoted\n\n---\n\n```js\nlet a = 1 < 2;\n```")).toBe(
      '<blockquote><p>quoted</p></blockquote><hr/><pre><code class="language-js">let a = 1 &lt; 2;</code></pre>',
    );
  });

  it("makes nested lists, numbered from a start", () => {
    const out = html("- a\n  - b\n- c\n\n3. x\n4. y");
    expect(out).toContain("<ul><li><span class=\"md-tight\">a</span><ul><li><span class=\"md-tight\">b</span></li></ul></li><li><span class=\"md-tight\">c</span></li></ul>");
    expect(out).toContain('<ol start="3">');
  });

  it("makes tables with alignment", () => {
    const out = html("| a | b | c |\n|:--|:-:|--:|\n| 1 | 2 | 3 |");
    expect(out).toContain('<th style="text-align:left">a</th><th style="text-align:center">b</th><th style="text-align:right">c</th>');
    expect(out).toContain('<td style="text-align:right">3</td>');
  });

  it("turns web addresses into links", () => {
    expect(html("see https://example.org/a?b=1&c=2 now")).toContain('<a href="https://example.org/a?b=1&amp;c=2" target="_blank" rel="noopener noreferrer">');
    expect(html("<me@example.org>")).toContain('href="mailto:me@example.org"');
  });

  it("shows CJK and emoji as they are", () => {
    expect(html("你好，世界 😀")).toBe("<p>你好，世界 😀</p>");
  });

  it("decodes the character references typed by hand", () => {
    expect(html("a &amp; b &lt;c&gt; &#65;")).toBe("<p>a &amp; b &lt;c&gt; A</p>");
    expect(decodeEntities("&bogus; &#0; &#xD800;")).toBe("&bogus; &#0; &#xD800;");
  });

  it("keeps heading ids apart per call", () => {
    const next = slugger();
    expect([next("A"), next("A"), next("!!!")]).toEqual(["a", "a-1", "section"]);
  });
});

describe("what the preview will not do", () => {
  it("shows raw HTML as text, in blocks and inline", () => {
    const out = html("<script>alert(1)</script>\n\ntext <b onclick=\"x()\">bold</b> <img src=x onerror=alert(1)>");
    expect(out).not.toContain("<script");
    expect(out).not.toContain("<img");
    expect(out).not.toContain("<b ");
    expect(out).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
    expect(out).toContain("&lt;img src=x onerror=alert(1)&gt;");
  });

  it("makes no link of javascript:, data: or other schemes, and keeps their text", () => {
    for (const bad of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,<b>x</b>", "vbscript:x", "file:///etc/passwd", "ftp://x.org/f"]) {
      const out = html(`[click](${bad})`);
      expect(out, bad).not.toContain("<a");
      expect(out, bad).not.toContain("href");
      expect(out, bad).toContain("click");
    }
  });

  it("opens outside links in a new tab without a way back, and in-page links in place", () => {
    expect(html("[a](https://example.org)")).toContain('target="_blank" rel="noopener noreferrer"');
    const inPage = html("[a](#top)");
    expect(inPage).toContain('href="#top"');
    expect(inPage).not.toContain("target");
  });

  it("does not fetch a remote picture: a placeholder with the alt text and the host stands in", () => {
    const out = html("![a cat](https://cdn.example.org/cat.png)");
    expect(out).not.toContain("<img");
    expect(out).not.toContain("src=");
    expect(out).toContain("a cat");
    expect(out).toContain("cdn.example.org");
    expect(out).toContain("<button");
  });

  it("loads a picture once it is asked for, and only that one", () => {
    const once = (href: string) => href === "https://a.org/1.png";
    const out = html("![one](https://a.org/1.png) ![two](https://a.org/2.png)", { imageLoaded: once });
    expect(out).toContain('<img src="https://a.org/1.png" alt="one"');
    expect(out).not.toContain("a.org/2.png\"");
    expect(out).toContain("two");
  });

  it("shows only png, jpeg, gif and webp data pictures, and the others as their alt text", () => {
    expect(html("![d](data:image/png;base64,AAAA)")).toContain('<img src="data:image/png;base64,AAAA"');
    expect(html("![d](data:image/svg+xml;base64,AAAA)")).not.toContain("<img");
    expect(html("![d](data:text/html;base64,AAAA)")).not.toContain("<img");
    expect(html("![d](javascript:alert(1))")).not.toContain("<img");
    expect(html("![d](/local/path.png)")).not.toContain("<img");
    expect(html("![only alt](ftp://x.org/a.png)")).toContain("only alt");
  });

  it("gives a picture no referrer", () => {
    expect(html("![a](https://a.org/1.png)", { imageLoaded: () => true })).toMatch(/referrerpolicy="no-referrer"/i);
  });

  it("never puts markup in the output that the source did not make", () => {
    const out = html("a<!-- c -->b\n\n<div>x</div>\n\n[x](<javascript:1>) `<script>`");
    expect(out).not.toMatch(/<(script|div|iframe|style)/);
  });
});

describe("task items", () => {
  const source = "- [ ] one\n- [x] two\n  - [ ] nested\n\n```\n- [ ] in code\n```\n\n> - [ ] quoted\n\n1. [X] numbered";

  it("finds every box, leaving out fenced code", () => {
    const at = taskOffsets(source);
    expect(at.map((o) => source.slice(o, o + 3))).toEqual(["[ ]", "[x]", "[ ]", "[ ]", "[X]"]);
  });

  it("shows boxes as checkboxes, checked or not, and clickable only when editable", () => {
    const read = html(source);
    expect(read.match(/<input/g)).toHaveLength(5);
    expect(read.match(/checked=""/g)).toHaveLength(2);
    expect(read).toContain("disabled");
    expect(html(source, { toggleTask: () => {} })).not.toContain("disabled");
  });

  it("hands the offset of the box that is clicked to the editor", () => {
    const seen: number[] = [];
    // Server rendering has no clicks: find the handler by rendering to elements and calling it.
    const tree = renderMarkdown("- [ ] a\n- [x] b", options({ toggleTask: (o) => seen.push(o) }));
    const inputs: { props: { onChange: () => void } }[] = [];
    const walk = (n: unknown): void => {
      if (!n || typeof n !== "object") return;
      const el = n as { type?: unknown; props?: { children?: unknown; onChange?: () => void } };
      if (el.type === "input") inputs.push(el as never);
      const kids = el.props?.children;
      for (const k of Array.isArray(kids) ? kids : [kids]) walk(k);
      if (typeof el.type === "function") walk((el.type as (p: unknown) => unknown)(el.props));
    };
    walk(tree);
    inputs.forEach((i) => i.props.onChange());
    expect(seen).toEqual([2, 10]);
  });

  it("flips a box in the source and back again", () => {
    const text = "- [ ] a\n- [x] b";
    const [first, second] = taskOffsets(text);
    const checked = applyEdits(text, [toggleTaskEdit(text, first!)!]);
    expect(checked).toBe("- [x] a\n- [x] b");
    expect(applyEdits(checked, [toggleTaskEdit(checked, first!)!])).toBe(text);
    expect(applyEdits(text, [toggleTaskEdit(text, second!)!])).toBe("- [ ] a\n- [ ] b");
  });

  it("refuses to flip where no box is any more", () => {
    expect(toggleTaskEdit("changed", 2)).toBeNull();
  });
});
