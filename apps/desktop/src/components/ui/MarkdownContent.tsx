import React from "react";

interface MarkdownContentProps {
  content: string;
  className?: string;
}

type Block =
  | { type: "heading"; level: 1 | 2 | 3 | 4; text: string }
  | { type: "hr" }
  | { type: "code"; lang: string; code: string }
  | { type: "blockquote"; lines: string[] }
  | { type: "table"; headers: string[]; rows: string[][] }
  | {
      type: "list";
      ordered: boolean;
      items: { text: string; checked?: boolean; indent: number }[];
    }
  | { type: "paragraph"; lines: string[] };

const SAFE_URL_RE = /^(https?:\/\/|mailto:)/i;

function splitTableRow(line: string): string[] {
  const trimmed = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  return trimmed.split("|").map((c) => c.trim());
}

function isTableDivider(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed.includes("|")) return false;
  const cells = splitTableRow(trimmed);
  return cells.length >= 2 && cells.every((c) => /^:?-{2,}:?$/.test(c));
}

function parseBlocks(raw: string): Block[] {
  const lines = raw.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // Fenced code block
    const fenceMatch = trimmed.match(/^```([\w.+-]*)\s*$/);
    if (fenceMatch) {
      const lang = fenceMatch[1] ?? "";
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push({ type: "code", lang, code: codeLines.join("\n") });
      continue;
    }

    // Horizontal rule
    if (/^([-*_])\1{2,}$/.test(trimmed)) {
      blocks.push({ type: "hr" });
      i += 1;
      continue;
    }

    // Heading (# .. ####)
    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      blocks.push({
        type: "heading",
        level: headingMatch[1].length as 1 | 2 | 3 | 4,
        text: headingMatch[2].replace(/\s+#+\s*$/, "").trim(),
      });
      i += 1;
      continue;
    }

    // GFM Table
    if (
      trimmed.includes("|") &&
      i + 1 < lines.length &&
      isTableDivider(lines[i + 1])
    ) {
      const headers = splitTableRow(trimmed);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim().includes("|")) {
        rows.push(splitTableRow(lines[i]));
        i += 1;
      }
      blocks.push({ type: "table", headers, rows });
      continue;
    }

    // Blockquote
    if (trimmed.startsWith(">")) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith(">")) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ""));
        i += 1;
      }
      blocks.push({ type: "blockquote", lines: quoteLines });
      continue;
    }

    // Unordered or Ordered List
    const ulMatch = line.match(/^(\s*)(?:[-*+•])\s+(.+)$/);
    const olMatch = line.match(/^(\s*)\d+[.)]\s+(.+)$/);
    if (ulMatch || olMatch) {
      const ordered = Boolean(olMatch);
      const items: { text: string; checked?: boolean; indent: number }[] = [];
      while (i < lines.length) {
        const cur = lines[i];
        const m = ordered
          ? cur.match(/^(\s*)\d+[.)]\s+(.+)$/)
          : cur.match(/^(\s*)(?:[-*+•])\s+(.+)$/);
        if (!m) break;
        const indent = Math.min(2, Math.floor((m[1]?.length ?? 0) / 2));
        let text = m[2].trim();
        let checked: boolean | undefined;
        const taskMatch = text.match(/^\[([ xX])\]\s+(.+)$/);
        if (taskMatch) {
          checked = taskMatch[1].toLowerCase() === "x";
          text = taskMatch[2];
        }
        items.push({ text, checked, indent });
        i += 1;
      }
      blocks.push({ type: "list", ordered, items });
      continue;
    }

    // Paragraph (coalesce consecutive plain lines until next block token)
    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i];
      const curTrim = cur.trim();
      if (
        !curTrim ||
        curTrim.startsWith("```") ||
        /^([-*_])\1{2,}$/.test(curTrim) ||
        /^#{1,4}\s+/.test(curTrim) ||
        curTrim.startsWith(">") ||
        /^(\s*)(?:[-*+•])\s+/.test(cur) ||
        /^(\s*)\d+[.)]\s+/.test(cur) ||
        (curTrim.includes("|") &&
          i + 1 < lines.length &&
          isTableDivider(lines[i + 1]))
      ) {
        break;
      }
      paraLines.push(curTrim);
      i += 1;
    }
    if (paraLines.length > 0) {
      blocks.push({ type: "paragraph", lines: paraLines });
    }
  }

  return blocks;
}

/**
 * Pure-React inline Markdown tokenizer (zero dangerouslySetInnerHTML):
 * supports inline code, bold, italic, strikethrough, and safe http(s)/mailto links.
 */
function renderInline(text: string, keyPrefix: string): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  const tokenRe =
    /(`[^`\n]+`|\*\*[^*\n]+\*\*|__[^_\n]+__|~~[^~\n]+~~|\*[^*\n]+\*|\[([^\]\n]+)\]\(([^)\n]+)\))/g;

  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let idx = 0;

  while ((match = tokenRe.exec(text)) !== null) {
    if (match.index > lastIndex) {
      nodes.push(text.slice(lastIndex, match.index));
    }

    const token = match[0];
    const key = `${keyPrefix}-${idx++}`;

    if (token.startsWith("`") && token.endsWith("`")) {
      nodes.push(
        <code
          key={key}
          className="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-[12px] text-slate-800"
        >
          {token.slice(1, -1)}
        </code>
      );
    } else if (
      (token.startsWith("**") && token.endsWith("**")) ||
      (token.startsWith("__") && token.endsWith("__"))
    ) {
      nodes.push(
        <strong key={key} className="font-semibold text-slate-900">
          {renderInline(token.slice(2, -2), `${key}-b`)}
        </strong>
      );
    } else if (token.startsWith("~~") && token.endsWith("~~")) {
      nodes.push(
        <del key={key} className="text-slate-400 line-through">
          {renderInline(token.slice(2, -2), `${key}-s`)}
        </del>
      );
    } else if (token.startsWith("*") && token.endsWith("*")) {
      nodes.push(
        <em key={key} className="italic text-slate-700">
          {renderInline(token.slice(1, -1), `${key}-i`)}
        </em>
      );
    } else if (match[2] != null && match[3] != null) {
      const label = match[2];
      const href = match[3].trim();
      if (SAFE_URL_RE.test(href)) {
        nodes.push(
          <a
            key={key}
            href={href}
            target="_blank"
            rel="noreferrer"
            className="font-medium text-[#2563EB] underline decoration-blue-300 underline-offset-2 hover:text-[#1D4ED8]"
          >
            {label}
          </a>
        );
      } else {
        // Non-URL annotations such as `[AI Mail](2条)` render cleanly as a crisp pill + count
        nodes.push(
          <span key={key} className="inline-flex items-baseline gap-1">
            <span className="rounded bg-slate-100 px-1.5 py-0.5 text-[12px] font-medium text-slate-700">
              {label}
            </span>
            <span className="text-[12px] text-slate-400">({href})</span>
          </span>
        );
      }
    } else {
      nodes.push(token);
    }

    lastIndex = match.index + token.length;
  }

  if (lastIndex < text.length) {
    nodes.push(text.slice(lastIndex));
  }

  return nodes;
}

export function MarkdownContent({ content, className = "" }: MarkdownContentProps) {
  const blocks = React.useMemo(() => parseBlocks(content), [content]);

  if (blocks.length === 0) {
    return null;
  }

  return (
    <div className={`space-y-3 text-[13.5px] leading-[1.72] text-slate-700 ${className}`}>
      {blocks.map((block, idx) => {
        const key = `md-${idx}`;
        switch (block.type) {
          case "heading": {
            const cls =
              block.level === 1
                ? "pt-1 text-[17px] font-semibold tracking-[-0.02em] text-slate-900"
                : block.level === 2
                  ? "pt-1 text-[15px] font-semibold tracking-[-0.015em] text-slate-900"
                  : block.level === 3
                    ? "pt-0.5 text-[14px] font-semibold text-slate-900"
                    : "text-[13.5px] font-semibold text-slate-800";
            const Tag = `h${block.level}` as const;
            return (
              <Tag key={key} className={cls}>
                {renderInline(block.text, key)}
              </Tag>
            );
          }

          case "hr":
            return <hr key={key} className="border-slate-200/80" />;

          case "code":
            return (
              <div
                key={key}
                className="overflow-x-auto rounded-lg border border-slate-200/80 bg-slate-50/90 px-3.5 py-2.5"
              >
                {block.lang && (
                  <div className="mb-1 text-[10.5px] font-medium uppercase tracking-wide text-slate-400">
                    {block.lang}
                  </div>
                )}
                <pre className="font-mono text-[12px] leading-[1.6] text-slate-800">
                  <code>{block.code}</code>
                </pre>
              </div>
            );

          case "blockquote":
            return (
              <blockquote
                key={key}
                className="rounded-r-lg border-l-[3px] border-[#2563EB]/45 bg-slate-50/75 px-3.5 py-2 text-[13px] text-slate-600"
              >
                {block.lines.map((line, li) => (
                  <p key={`${key}-q-${li}`}>{renderInline(line, `${key}-q-${li}`)}</p>
                ))}
              </blockquote>
            );

          case "table":
            return (
              <div
                key={key}
                className="overflow-x-auto rounded-lg border border-slate-200/80"
              >
                <table className="w-full border-collapse text-left text-[12.5px]">
                  <thead className="bg-slate-50/90 text-slate-600">
                    <tr>
                      {block.headers.map((h, hi) => (
                        <th
                          key={`${key}-th-${hi}`}
                          className="border-b border-slate-200/80 px-3 py-2 font-semibold"
                        >
                          {renderInline(h, `${key}-th-${hi}`)}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-100 bg-white">
                    {block.rows.map((row, ri) => (
                      <tr key={`${key}-tr-${ri}`} className="hover:bg-slate-50/60">
                        {block.headers.map((_, ci) => (
                          <td
                            key={`${key}-td-${ri}-${ci}`}
                            className="px-3 py-2 text-slate-700"
                          >
                            {renderInline(row[ci] ?? "", `${key}-td-${ri}-${ci}`)}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );

          case "list": {
            const ListTag = block.ordered ? "ol" : "ul";
            return (
              <ListTag
                key={key}
                className={`space-y-1.5 ${
                  block.ordered ? "list-decimal pl-5" : "list-none pl-0"
                }`}
              >
                {block.items.map((item, ii) => {
                  const indentCls =
                    item.indent === 2
                      ? "ml-8"
                      : item.indent === 1
                        ? "ml-4"
                        : "";
                  if (block.ordered) {
                    return (
                      <li key={`${key}-li-${ii}`} className={`${indentCls} pl-0.5`}>
                        {renderInline(item.text, `${key}-li-${ii}`)}
                      </li>
                    );
                  }
                  return (
                    <li
                      key={`${key}-li-${ii}`}
                      className={`flex items-start gap-2 ${indentCls}`}
                    >
                      {item.checked !== undefined ? (
                        <span
                          aria-hidden="true"
                          className={`mt-[4px] inline-flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded border text-[10px] font-bold ${
                            item.checked
                              ? "border-[#2563EB] bg-[#2563EB] text-white"
                              : "border-slate-300 bg-white text-transparent"
                          }`}
                        >
                          ✓
                        </span>
                      ) : (
                        <span
                          aria-hidden="true"
                          className="mt-[9px] h-1.5 w-1.5 shrink-0 rounded-full bg-[#2563EB]/65"
                        />
                      )}
                      <span
                        className={`min-w-0 flex-1 ${
                          item.checked ? "text-slate-500 line-through" : ""
                        }`}
                      >
                        {renderInline(item.text, `${key}-li-${ii}`)}
                      </span>
                    </li>
                  );
                })}
              </ListTag>
            );
          }

          case "paragraph":
            return (
              <p key={key} className="text-slate-700">
                {block.lines.map((line, li) => (
                  <React.Fragment key={`${key}-p-${li}`}>
                    {li > 0 && <br />}
                    {renderInline(line, `${key}-p-${li}`)}
                  </React.Fragment>
                ))}
              </p>
            );
        }
      })}
    </div>
  );
}
