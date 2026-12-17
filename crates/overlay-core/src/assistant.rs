//! ③ Screen Assistant Lightweight Q&A Float (Vision OCR context + concise answer card).

use crate::canvas::{DrawCommand, FramePlan, Rgba, TextStyle};
use crate::geom::{PxPoint, PxRect};
use serde::{Deserialize, Serialize};

pub const ASSISTANT_WIDTH: f32 = 404.0;
pub const ASSISTANT_MIN_H: f32 = 184.0;
const MAX_QA_HISTORY: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantAction {
    None,
    CopyAnswer,
    InsertAnswer,
    PrevAnswer,
    NextAnswer,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StyledLineKind {
    Heading,
    Bullet,
    Quote,
    Normal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StyledAnswerLine {
    kind: StyledLineKind,
    bold: bool,
    text: String,
}

#[derive(Debug, Clone)]
struct QaEntry {
    app_context_label: String,
    question: String,
    raw_answer: String,
    lines: Vec<StyledAnswerLine>,
}

#[derive(Debug, Clone, Default)]
pub struct AssistantFloatModel {
    pub visible: bool,
    pub app_context_label: String,
    pub question: String,
    pub answer_lines: Vec<String>,
    styled_lines: Vec<StyledAnswerLine>,
    history: Vec<QaEntry>,
    history_idx: usize,
    pub loading: bool,
}

impl AssistantFloatModel {
    pub fn open(&mut self, app_context: &str, question: &str) {
        self.visible = true;
        self.app_context_label = app_context.to_string();
        self.question = question.to_string();
        self.answer_lines.clear();
        self.styled_lines.clear();
        self.loading = true;
    }

    pub fn set_answer(&mut self, answer: &str) {
        self.loading = false;
        self.styled_lines = parse_markdown_lines(answer, 27);
        self.answer_lines = self.styled_lines.iter().map(|l| l.text.clone()).collect();
        let entry = QaEntry {
            app_context_label: self.app_context_label.clone(),
            question: self.question.clone(),
            raw_answer: answer.to_string(),
            lines: self.styled_lines.clone(),
        };
        self.history.push(entry);
        if self.history.len() > MAX_QA_HISTORY {
            self.history.remove(0);
        }
        self.history_idx = self.history.len().saturating_sub(1);
    }

    pub fn has_history_paging(&self) -> bool {
        self.history.len() > 1
    }

    pub fn navigate_prev(&mut self) -> bool {
        if self.history.len() <= 1 || self.history_idx == 0 {
            return false;
        }
        self.history_idx -= 1;
        self.load_from_history(self.history_idx);
        true
    }

    pub fn navigate_next(&mut self) -> bool {
        if self.history_idx + 1 >= self.history.len() {
            return false;
        }
        self.history_idx += 1;
        self.load_from_history(self.history_idx);
        true
    }

    pub fn current_raw_answer(&self) -> Option<&str> {
        self.history
            .get(self.history_idx)
            .map(|e| e.raw_answer.as_str())
    }

    fn load_from_history(&mut self, idx: usize) {
        if let Some(entry) = self.history.get(idx).cloned() {
            self.app_context_label = entry.app_context_label;
            self.question = entry.question;
            self.styled_lines = entry.lines;
            self.answer_lines = self.styled_lines.iter().map(|l| l.text.clone()).collect();
            self.loading = false;
        }
    }

    pub fn close(&mut self) {
        self.visible = false;
    }

    fn card_height(&self) -> f32 {
        let lines = self.styled_lines.len().clamp(2, 10) as f32;
        (110.0 + lines * 20.0).max(ASSISTANT_MIN_H)
    }

    fn copy_btn_rect(&self) -> PxRect {
        PxRect::new(16.0, self.card_height() - 38.0, 76.0, 26.0)
    }

    fn insert_btn_rect(&self) -> PxRect {
        PxRect::new(100.0, self.card_height() - 38.0, 76.0, 26.0)
    }

    fn prev_btn_rect(&self) -> PxRect {
        PxRect::new(ASSISTANT_WIDTH - 96.0, 10.0, 22.0, 22.0)
    }

    fn next_btn_rect(&self) -> PxRect {
        PxRect::new(ASSISTANT_WIDTH - 68.0, 10.0, 22.0, 22.0)
    }

    fn close_btn_rect(&self) -> PxRect {
        PxRect::new(ASSISTANT_WIDTH - 36.0, 10.0, 24.0, 24.0)
    }

    pub fn handle_click(&self, pt: PxPoint) -> AssistantAction {
        if !self.visible {
            return AssistantAction::None;
        }
        if self.close_btn_rect().contains(pt) {
            return AssistantAction::Close;
        }
        if self.history.len() > 1 {
            if self.prev_btn_rect().contains(pt) {
                return AssistantAction::PrevAnswer;
            }
            if self.next_btn_rect().contains(pt) {
                return AssistantAction::NextAnswer;
            }
        }
        if self.copy_btn_rect().contains(pt) {
            return AssistantAction::CopyAnswer;
        }
        if self.insert_btn_rect().contains(pt) {
            return AssistantAction::InsertAnswer;
        }
        AssistantAction::None
    }

    pub fn layout(&self) -> FramePlan {
        if !self.visible {
            return FramePlan::default();
        }
        let w = ASSISTANT_WIDTH;
        let h = self.card_height();
        let mut cmds = Vec::with_capacity(28);

        cmds.push(DrawCommand::RoundedRect {
            rect: PxRect::new(1.0, 1.0, w - 2.0, h - 2.0),
            radius: 14.0,
            fill: Some(Rgba::LIGHT_SURFACE),
            stroke: Some((Rgba::LIGHT_BORDER, 1.0)),
        });

        // Header context badge
        let ctx_text = if self.app_context_label.is_empty() {
            "看屏助手 · Vision OCR".to_string()
        } else {
            format!("看屏助手 · {}", self.app_context_label)
        };
        cmds.push(DrawCommand::Text {
            text: ctx_text,
            x: 16.0,
            y: 26.0,
            style: TextStyle {
                font_size: 11.5,
                bold: true,
                color: Rgba::ACCENT_BLUE,
            },
        });

        // Close button + optional Q&A history paging controls (`‹` `1/3` `›`)
        if self.history.len() > 1 {
            let prev = self.prev_btn_rect();
            let next = self.next_btn_rect();
            let can_prev = self.history_idx > 0;
            let can_next = self.history_idx + 1 < self.history.len();
            cmds.push(DrawCommand::RoundedRect {
                rect: prev,
                radius: 6.0,
                fill: Some(Rgba::LIGHT_CHIP_BG),
                stroke: Some((Rgba::LIGHT_BORDER, 1.0)),
            });
            cmds.push(DrawCommand::Text {
                text: "‹".into(),
                x: prev.x + 8.0,
                y: prev.y + 15.5,
                style: TextStyle {
                    font_size: 14.0,
                    bold: true,
                    color: if can_prev {
                        Rgba::LIGHT_INK_PRIMARY
                    } else {
                        Rgba::LIGHT_INK_MUTED.with_alpha(0.35)
                    },
                },
            });
            cmds.push(DrawCommand::RoundedRect {
                rect: next,
                radius: 6.0,
                fill: Some(Rgba::LIGHT_CHIP_BG),
                stroke: Some((Rgba::LIGHT_BORDER, 1.0)),
            });
            cmds.push(DrawCommand::Text {
                text: "›".into(),
                x: next.x + 8.0,
                y: next.y + 15.5,
                style: TextStyle {
                    font_size: 14.0,
                    bold: true,
                    color: if can_next {
                        Rgba::LIGHT_INK_PRIMARY
                    } else {
                        Rgba::LIGHT_INK_MUTED.with_alpha(0.35)
                    },
                },
            });
            cmds.push(DrawCommand::Text {
                text: format!("{}/{}", self.history_idx + 1, self.history.len()),
                x: prev.x - 28.0,
                y: 25.0,
                style: TextStyle {
                    font_size: 10.5,
                    bold: false,
                    color: Rgba::LIGHT_INK_MUTED,
                },
            });
        }

        let close = self.close_btn_rect();
        cmds.push(DrawCommand::Text {
            text: "×".into(),
            x: close.x + 7.0,
            y: close.y + 17.0,
            style: TextStyle {
                font_size: 16.0,
                bold: false,
                color: Rgba::LIGHT_INK_MUTED,
            },
        });

        // Question line
        cmds.push(DrawCommand::Text {
            text: truncate_chars(&self.question, 32),
            x: 16.0,
            y: 48.0,
            style: TextStyle {
                font_size: 13.0,
                bold: true,
                color: Rgba::LIGHT_INK_PRIMARY,
            },
        });

        // Hairline divider
        cmds.push(DrawCommand::Line {
            x1: 16.0,
            y1: 58.0,
            x2: w - 16.0,
            y2: 58.0,
            width: 1.0,
            color: Rgba::LIGHT_BORDER,
        });

        // Answer body (lightweight Markdown: headings, bullets, blockquotes, inline bold/code)
        if self.loading {
            cmds.push(DrawCommand::Text {
                text: "正在结合屏幕上下文生成回答…".into(),
                x: 16.0,
                y: 82.0,
                style: TextStyle {
                    font_size: 13.0,
                    bold: false,
                    color: Rgba::LIGHT_INK_MUTED,
                },
            });
        } else {
            for (idx, line) in self.styled_lines.iter().take(10).enumerate() {
                let baseline_y = 80.0 + idx as f32 * 20.0;
                match line.kind {
                    StyledLineKind::Heading => {
                        cmds.push(DrawCommand::Text {
                            text: line.text.clone(),
                            x: 16.0,
                            y: baseline_y,
                            style: TextStyle {
                                font_size: 13.0,
                                bold: true,
                                color: Rgba::ACCENT_BLUE,
                            },
                        });
                    }
                    StyledLineKind::Bullet => {
                        cmds.push(DrawCommand::Circle {
                            cx: 21.0,
                            cy: baseline_y - 4.0,
                            radius: 2.2,
                            fill: Some(Rgba::ACCENT_BLUE.with_alpha(0.75)),
                            stroke: None,
                        });
                        cmds.push(DrawCommand::Text {
                            text: line.text.clone(),
                            x: 30.0,
                            y: baseline_y,
                            style: TextStyle {
                                font_size: 12.8,
                                bold: line.bold,
                                color: Rgba::LIGHT_INK_PRIMARY,
                            },
                        });
                    }
                    StyledLineKind::Quote => {
                        cmds.push(DrawCommand::Line {
                            x1: 18.0,
                            y1: baseline_y - 11.0,
                            x2: 18.0,
                            y2: baseline_y + 3.0,
                            width: 2.0,
                            color: Rgba::ACCENT_BLUE.with_alpha(0.45),
                        });
                        cmds.push(DrawCommand::Text {
                            text: line.text.clone(),
                            x: 26.0,
                            y: baseline_y,
                            style: TextStyle {
                                font_size: 12.5,
                                bold: false,
                                color: Rgba::LIGHT_INK_MUTED,
                            },
                        });
                    }
                    StyledLineKind::Normal => {
                        cmds.push(DrawCommand::Text {
                            text: line.text.clone(),
                            x: 16.0,
                            y: baseline_y,
                            style: TextStyle {
                                font_size: 13.0,
                                bold: line.bold,
                                color: Rgba::LIGHT_INK_PRIMARY,
                            },
                        });
                    }
                }
            }
        }

        // Action pills (Copy / Insert)
        for (rect, label, primary) in [
            (self.copy_btn_rect(), "复制", false),
            (self.insert_btn_rect(), "插入", true),
        ] {
            cmds.push(DrawCommand::RoundedRect {
                rect,
                radius: 8.0,
                fill: Some(if primary {
                    Rgba::ACCENT_BLUE
                } else {
                    Rgba::LIGHT_CHIP_BG
                }),
                stroke: if primary {
                    None
                } else {
                    Some((Rgba::LIGHT_BORDER, 1.0))
                },
            });
            cmds.push(DrawCommand::Text {
                text: label.into(),
                x: rect.x + 24.0,
                y: rect.y + 17.0,
                style: TextStyle {
                    font_size: 12.0,
                    bold: true,
                    color: if primary {
                        Rgba::new(1.0, 1.0, 1.0, 1.0)
                    } else {
                        Rgba::LIGHT_INK_PRIMARY
                    },
                },
            });
        }

        FramePlan {
            width: w,
            height: h,
            glass_mask: None,
            commands: cmds,
        }
    }
}

fn strip_inline_md(raw: &str) -> (String, bool) {
    let trimmed = raw.trim();
    let whole_bold = (trimmed.starts_with("**") && trimmed.ends_with("**") && trimmed.len() > 4)
        || (trimmed.starts_with("__") && trimmed.ends_with("__") && trimmed.len() > 4);
    let cleaned = trimmed.replace("**", "").replace("__", "").replace('`', "");
    (cleaned, whole_bold)
}

fn parse_markdown_lines(text: &str, max_chars: usize) -> Vec<StyledAnswerLine> {
    let mut out = Vec::new();
    for raw_para in text.lines() {
        let para = raw_para.trim();
        if para.is_empty() || para.starts_with("```") {
            continue;
        }
        let (kind, body, width) = if let Some(h) = para
            .strip_prefix("### ")
            .or_else(|| para.strip_prefix("## "))
            .or_else(|| para.strip_prefix("# "))
        {
            (StyledLineKind::Heading, h.trim(), max_chars)
        } else if let Some(b) = para
            .strip_prefix("- ")
            .or_else(|| para.strip_prefix("* "))
            .or_else(|| para.strip_prefix("• "))
        {
            (
                StyledLineKind::Bullet,
                b.trim(),
                max_chars.saturating_sub(2),
            )
        } else if let Some(q) = para.strip_prefix("> ") {
            (StyledLineKind::Quote, q.trim(), max_chars.saturating_sub(2))
        } else {
            (StyledLineKind::Normal, para, max_chars)
        };

        let (cleaned, whole_bold) = strip_inline_md(body);
        let wrapped = wrap_single_line(&cleaned, width.max(12));
        for (i, seg) in wrapped.into_iter().enumerate() {
            out.push(StyledAnswerLine {
                kind: if i == 0 {
                    kind.clone()
                } else if kind == StyledLineKind::Bullet {
                    StyledLineKind::Normal
                } else {
                    kind.clone()
                },
                bold: whole_bold || kind == StyledLineKind::Heading,
                text: seg,
            });
        }
    }
    out
}

fn wrap_single_line(text: &str, max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        cur.push(ch);
        if cur.chars().count() >= max_chars {
            lines.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistant_float_renders_and_hits_copy_insert_close() {
        let mut a = AssistantFloatModel::default();
        a.open("Cursor", "这段 Rust 编译报错是什么意思？");
        a.set_answer("这是因为借用检查器检测到可变借用跨越了 await 点。");
        let frame = a.layout();
        assert_eq!(frame.width, ASSISTANT_WIDTH);
        assert!(frame.height >= ASSISTANT_MIN_H);

        let copy = a.copy_btn_rect();
        assert_eq!(
            a.handle_click(PxPoint {
                x: copy.x + 10.0,
                y: copy.y + 10.0
            }),
            AssistantAction::CopyAnswer
        );
        let ins = a.insert_btn_rect();
        assert_eq!(
            a.handle_click(PxPoint {
                x: ins.x + 10.0,
                y: ins.y + 10.0
            }),
            AssistantAction::InsertAnswer
        );
        let close = a.close_btn_rect();
        assert_eq!(
            a.handle_click(PxPoint {
                x: close.x + 5.0,
                y: close.y + 5.0
            }),
            AssistantAction::Close
        );
    }
}
