// A tiny DOM for the tests (the Vitest environment has none): just enough of
// elements and text nodes for writer/dom.ts. Not used by the app.

import type { DElement, DFactory, DNode, DText } from "./dom";

class FNode {
  parentNode: FElement | null = null;
  constructor(readonly nodeType: number, readonly nodeName: string) {}
  get nextSibling(): FNode | null {
    const p = this.parentNode;
    if (!p) return null;
    const i = p.kids.indexOf(this);
    return p.kids[i + 1] ?? null;
  }
}

export class FText extends FNode implements DText {
  constructor(public data: string) {
    super(3, "#text");
  }
}

export class FElement extends FNode implements DElement {
  kids: FNode[] = [];
  attrs = new Map<string, string>();
  constructor(tag: string) {
    super(1, tag.toUpperCase());
  }
  get childNodes(): ArrayLike<DNode> {
    return this.kids;
  }
  get firstChild(): DNode | null {
    return this.kids[0] ?? null;
  }
  getAttribute(name: string): string | null {
    return this.attrs.get(name) ?? null;
  }
  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }
  appendChild(child: DNode): DNode {
    return this.insertBefore(child, null);
  }
  insertBefore(child: DNode, ref: DNode | null): DNode {
    const c = child as FNode;
    if (c.parentNode) c.parentNode.removeChild(c);
    const i = ref ? this.kids.indexOf(ref as FNode) : this.kids.length;
    this.kids.splice(i < 0 ? this.kids.length : i, 0, c);
    c.parentNode = this;
    return child;
  }
  removeChild(child: DNode): DNode {
    const i = this.kids.indexOf(child as FNode);
    if (i >= 0) this.kids.splice(i, 1);
    (child as FNode).parentNode = null;
    return child;
  }
}

export const fakeFactory: DFactory = {
  createElement: (tag) => new FElement(tag),
  createTextNode: (text) => new FText(text),
};

export const fakeRoot = (): FElement => new FElement("div");

/** The first text node of an element, searching down. */
export function textNodes(e: DNode): FText[] {
  if (e instanceof FText) return [e];
  if (e instanceof FElement) return e.kids.flatMap(textNodes);
  return [];
}
