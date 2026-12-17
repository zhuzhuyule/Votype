import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { MarkdownContent } from "./MarkdownContent";

describe("MarkdownContent", () => {
  it("renders headings, lists, inline formatting, tables, code blocks, and safe links", () => {
    const md = [
      "### 今日工作概览（2026-12-16）",
      "",
      "- **核心进展**：完成 `overlay-core` 原创双弦声波与 [文档](https://example.com)",
      "- [x] 完成选区改写修复",
      "- [AI Mail](2条): 语音识别效果测试",
      "",
      "> 关键结论：零外部依赖渲染安全可靠",
      "",
      "| 模块 | 状态 |",
      "| --- | --- |",
      "| 悬浮窗 | 已完成 |",
      "",
      "```ts",
      "const ok = true;",
      "```",
    ].join("\n");

    const { container } = render(<MarkdownContent content={md} />);

    expect(screen.getByRole("heading", { level: 3 }).textContent).toContain(
      "今日工作概览（2026-12-16）"
    );
    expect(container.querySelector("strong")?.textContent).toBe("核心进展");
    expect(container.querySelector("code")?.textContent).toBe("overlay-core");

    const link = screen.getByRole("link", { name: "文档" });
    expect(link.getAttribute("href")).toBe("https://example.com");

    // Non-URL bracket notation like `[AI Mail](2条)` should NOT become an anchor tag
    expect(screen.queryByRole("link", { name: "AI Mail" })).toBeNull();
    expect(screen.getByText("AI Mail")).toBeTruthy();

    expect(container.querySelector("blockquote")?.textContent).toContain("关键结论");
    expect(container.querySelector("table")?.textContent).toContain("悬浮窗");
    expect(container.querySelector("pre")?.textContent).toContain("const ok = true;");
  });
});
