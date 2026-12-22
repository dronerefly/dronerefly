// GitHub's alerts, `> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`, `> [!WARNING]` and `> [!CAUTION]`, as
// `<aside class="callout callout-note">` under a title: the same Markdown reads well on GitHub and here.
// A plugin of Sätteri, Astro's Markdown processor.

import { defineMdastPlugin } from "satteri";

const TITLES = { note: "Note", tip: "Tip", important: "Important", warning: "Warning", caution: "Caution" };

const MARKER = /^\[!(note|tip|important|warning|caution)\][ \t]*(?:\r?\n|$)/i;

export const callouts = defineMdastPlugin({
  name: "callouts",
  blockquote(node, ctx) {
    const [first, ...rest] = node.children;
    const [text, ...inline] = first?.type === "paragraph" ? first.children : [];
    if (text?.type !== "text") return;
    const match = MARKER.exec(text.value);
    if (!match) return;

    const kind = match[1].toLowerCase();
    // What follows the marker on its paragraph, without the break after it
    const after = text.value.slice(match[0].length);
    const lead = [...(after ? [{ ...text, value: after }] : []), ...inline];
    if (lead[0]?.type === "break") lead.shift();
    const body = lead.length > 0 ? [{ ...first, children: lead }, ...rest] : rest;

    ctx.replaceNode(node, {
      type: "blockquote",
      data: { hName: "aside", hProperties: { className: ["callout", `callout-${kind}`] } },
      children: [
        { type: "paragraph", data: { hProperties: { className: ["callout-title"] } }, children: [{ type: "text", value: TITLES[kind] }] },
        ...body,
      ],
    });
  },
});
