//! Structured conversation and verified-step history compression.
//!
//! Replaces blind rolling eviction (`drain(0..excess)`) across:
//! 1. Multi-turn session conversation history (`Session::history`),
//! 2. Multi-step in-window task receipts (`window_task::Task`), and
//! 3. Scoped Pi tool-execution receipts (`pi::tools::drive`),
//!
//! folding evicted entries into bounded, deduplicated structured checkpoints so
//! earlier goals, file paths, figures, and verified outcomes survive across 50+
//! steps without growing prompt token budgets unboundedly or leaving sidecar
//! state behind when `history.clear()` wipes the session on Stop / private mode.
use crate::agent::{Turn, WindowTool};
use serde_json::{json, Value};

const CHECKPOINT_PREFIX: &str = "[Earlier session checkpoint · ";
const MAX_CHECKPOINT_CHARS: usize = 1600;
const MAX_ENTRY_CHARS: usize = 180;

fn clip(s: &str, max_chars: usize) -> String {
    let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn is_checkpoint_pair(turns: &[Turn]) -> bool {
    turns.len() >= 2
        && turns[0].role == "user"
        && turns[0].content.starts_with(CHECKPOINT_PREFIX)
        && turns[1].role == "assistant"
}

fn parse_checkpoint_count(user_header: &str) -> usize {
    user_header
        .strip_prefix(CHECKPOINT_PREFIX)
        .and_then(|rest| rest.split_once(" turns]"))
        .and_then(|(num, _)| num.trim().parse::<usize>().ok())
        .unwrap_or(1)
}

fn bounded_lines(mut lines: Vec<String>, max_chars: usize) -> Vec<String> {
    while lines.len() > 1 && lines.iter().map(|l| l.len() + 3).sum::<usize>() > max_chars {
        lines.remove(0);
    }
    if lines.len() == 1 && lines[0].chars().count() > max_chars {
        lines[0] = clip(&lines[0], max_chars);
    }
    lines
}

/// Compact `history` in-place so `history.len() <= max_messages` while
/// preserving strict `user`/`assistant` role alternation and folding evicted
/// turn pairs into `history[0..2]` as a structured checkpoint pair.
///
/// Storing the checkpoint inside `history` itself guarantees that every
/// `history.clear()` (Stop, private handoff, model switch) atomically wipes
/// both verbatim turns and compressed context.
pub(crate) fn compact_turns(history: &mut Vec<Turn>, max_messages: usize) {
    if max_messages < 4 || history.len() <= max_messages {
        return;
    }
    let (mut prior_count, mut req_lines, mut out_lines, start_idx) = if is_checkpoint_pair(history)
    {
        let count = parse_checkpoint_count(&history[0].content);
        let req_body = history[0]
            .content
            .split_once("]\n")
            .map_or("", |(_, b)| b)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let out_body = history[1]
            .content
            .strip_prefix("Verified outcomes & facts:\n")
            .unwrap_or(&history[1].content)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        (count, req_body, out_body, 2usize)
    } else {
        (0usize, Vec::new(), Vec::new(), 0usize)
    };

    // Reserve 2 slots for the checkpoint pair and keep the remaining even tail verbatim.
    let verbatim_keep = ((max_messages - 2) / 2) * 2;
    let total_after_start = history.len().saturating_sub(start_idx);
    if total_after_start <= verbatim_keep {
        return;
    }
    let mut evict_msgs = total_after_start - verbatim_keep;
    if !evict_msgs.is_multiple_of(2) {
        evict_msgs = evict_msgs.saturating_sub(1);
    }
    if evict_msgs == 0 {
        return;
    }

    let evict_end = (start_idx + evict_msgs).min(history.len());
    let mut idx = start_idx;
    while idx + 1 < evict_end {
        prior_count += 1;
        let turn_no = prior_count;
        let user_summary = clip(&history[idx].content, MAX_ENTRY_CHARS);
        let asst_summary = clip(&history[idx + 1].content, MAX_ENTRY_CHARS);
        req_lines.push(format!("- #{turn_no}: {user_summary}"));
        out_lines.push(format!("- #{turn_no}: {asst_summary}"));
        idx += 2;
    }

    req_lines = bounded_lines(req_lines, MAX_CHECKPOINT_CHARS);
    out_lines = bounded_lines(out_lines, MAX_CHECKPOINT_CHARS);

    let checkpoint_user = Turn {
        role: "user".into(),
        content: format!(
            "{CHECKPOINT_PREFIX}{prior_count} turns]\n{}",
            req_lines.join("\n")
        ),
    };
    let checkpoint_assistant = Turn {
        role: "assistant".into(),
        content: format!("Verified outcomes & facts:\n{}", out_lines.join("\n")),
    };

    let tail = history.split_off(evict_end);
    history.clear();
    history.push(checkpoint_user);
    history.push(checkpoint_assistant);
    history.extend(tail);
}

fn describe_tool(tool: &WindowTool) -> String {
    match tool {
        WindowTool::Wider { .. } => "Wider".into(),
        WindowTool::Narrower { .. } => "Narrower".into(),
        WindowTool::UndoResize | WindowTool::Undo => "Undo".into(),
        WindowTool::Press { element_id } => format!("Press({element_id})"),
        WindowTool::FocusField { element_id } => format!("FocusField({element_id})"),
        WindowTool::SelectRow { element_id } => format!("SelectRow({element_id})"),
        WindowTool::Toggle { element_id } => format!("Toggle({element_id})"),
        WindowTool::SelectTab { element_id } => format!("SelectTab({element_id})"),
        WindowTool::ScrollDown { element_id } => format!("ScrollDown({element_id})"),
        WindowTool::ScrollUp { element_id } => format!("ScrollUp({element_id})"),
        WindowTool::PressKey { key, modifiers } => {
            if modifiers.is_empty() {
                format!("PressKey({key})")
            } else {
                format!("PressKey({}+{key})", modifiers.join("+"))
            }
        }
        WindowTool::TypeText { text, submit } => {
            format!("TypeText({:?}, submit={submit})", clip(text, 48))
        }
        WindowTool::ClickPoint { x, y, double_click } => {
            format!("ClickPoint({x},{y},dbl={double_click})")
        }
        WindowTool::RightClickPoint { x, y } => format!("RightClickPoint({x},{y})"),
        WindowTool::DragPoint {
            from_x,
            from_y,
            to_x,
            to_y,
        } => format!("DragPoint({from_x},{from_y}->{to_x},{to_y})"),
        WindowTool::EditText { mode, text, .. } => {
            format!("EditText({mode:?}, {:?})", clip(text, 48))
        }
        WindowTool::RequestSearchScope { host, query } => {
            format!("Search({host}, {:?})", clip(query, 48))
        }
        WindowTool::ReadFolder { path, file } => {
            format!("ReadFolder({}, file={:?})", clip(path, 48), file)
        }
        WindowTool::ExportExcel {
            folder, filename, ..
        } => format!("ExportExcel({}/{})", clip(folder, 36), clip(filename, 36)),
        WindowTool::Batch { steps } => {
            let parts: Vec<String> = steps.iter().map(describe_tool).collect();
            format!("Batch([{}])", parts.join(", "))
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct CompressedSteps {
    entries: Vec<(String, String, usize)>,
    evicted_count: usize,
}

impl CompressedSteps {
    pub(crate) fn record(&mut self, tool: &WindowTool, receipt: &str) {
        self.evicted_count += 1;
        let op = describe_tool(tool);
        let note = clip(receipt, 96);
        if let Some(last) = self.entries.last_mut() {
            if last.0 == op && last.1 == note {
                last.2 += 1;
                return;
            }
        }
        self.entries.push((op, note, 1));
        while self.entries.len() > 1 && self.formatted_len() > MAX_CHECKPOINT_CHARS {
            self.entries.remove(0);
        }
    }

    fn formatted_len(&self) -> usize {
        self.entries
            .iter()
            .map(|(op, note, n)| op.len() + note.len() + if *n > 1 { 12 } else { 6 })
            .sum()
    }

    pub(crate) fn summary(&self) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        let items = self
            .entries
            .iter()
            .map(|(op, note, count)| {
                if *count > 1 {
                    format!("{op} ×{count} -> {note}")
                } else {
                    format!("{op} -> {note}")
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        Some(format!(
            "[{} earlier verified steps: {}]",
            self.evicted_count, items
        ))
    }
}

/// Summarize evicted JSON tool receipts (`receipts[..recent_start]`) for `pi::tools::drive`.
pub(crate) fn summarize_json_receipts(evicted: &[Value]) -> Option<Value> {
    if evicted.is_empty() {
        return None;
    }
    let mut items: Vec<(String, usize)> = Vec::new();
    for entry in evicted {
        let step_desc = if let Some(op) = entry.get("operation").and_then(Value::as_str) {
            let failed = entry.get("failed").and_then(Value::as_bool) == Some(true);
            if failed {
                let err = entry
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("failed");
                format!("{op}(failed: {})", clip(err, 48))
            } else {
                format!("{op}(verified)")
            }
        } else {
            clip(&entry.to_string(), 64)
        };
        if let Some(last) = items.last_mut() {
            if last.0 == step_desc {
                last.1 += 1;
                continue;
            }
        }
        items.push((step_desc, 1));
    }
    let mut parts = items
        .into_iter()
        .map(|(label, n)| {
            if n > 1 {
                format!("{label} ×{n}")
            } else {
                label
            }
        })
        .collect::<Vec<_>>();
    parts = bounded_lines(parts, MAX_CHECKPOINT_CHARS);
    Some(json!({
        "compressed_earlier_steps": evicted.len(),
        "digest": parts.join("; ")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_turn_compression_bounds_len_preserves_early_facts_alternation_and_clear() {
        let mut history = Vec::new();
        for i in 1..=28 {
            history.push(Turn {
                role: "user".into(),
                content: if i == 1 {
                    "Read /tmp/q4-invoices and compute total ($12,480.50)".into()
                } else {
                    format!("Follow-up request step {i}")
                },
            });
            history.push(Turn {
                role: "assistant".into(),
                content: if i == 1 {
                    "Computed Q4 total = $12,480.50 across 4 files · Native result: Verified /tmp/q4-summary.xlsx".into()
                } else {
                    format!("Completed step {i} · Native result: Verified action {i}")
                },
            });
            compact_turns(&mut history, 20);
            assert!(
                history.len() <= 20,
                "history len {} exceeded 20 at turn {i}",
                history.len()
            );
            assert!(history.len().is_multiple_of(2));
            for (idx, t) in history.iter().enumerate() {
                let expected = if idx.is_multiple_of(2) {
                    "user"
                } else {
                    "assistant"
                };
                assert_eq!(t.role, expected);
            }
        }

        // At 28 turns (56 raw messages), 19 earlier turns are compressed in [0..2]
        // while the latest 9 turns (18 messages) remain verbatim in [2..20].
        assert_eq!(history.len(), 20);
        assert!(history[0]
            .content
            .starts_with("[Earlier session checkpoint · 19 turns]"));
        assert!(
            history[0].content.contains("$12,480.50"),
            "early turn-1 fact must survive compression: {}",
            history[0].content
        );
        assert!(
            history[1].content.contains("/tmp/q4-summary.xlsx"),
            "early turn-1 verified file path must survive compression: {}",
            history[1].content
        );
        assert_eq!(history[18].content, "Follow-up request step 28");
        assert!(history[19].content.contains("Verified action 28"));

        // Clearing history (e.g. Stop / private mode) wipes checkpoint + tail atomically.
        history.clear();
        assert!(history.is_empty());
    }

    #[test]
    fn compressed_steps_deduplicates_runs_and_preserves_typed_values() {
        let mut comp = CompressedSteps::default();
        comp.record(
            &WindowTool::FocusField {
                element_id: "ax:title".into(),
            },
            "Verified Focus Title",
        );
        comp.record(
            &WindowTool::TypeText {
                text: "Q4 Launch v2".into(),
                submit: false,
            },
            "Verified Type 12 characters",
        );
        for _ in 0..4 {
            comp.record(
                &WindowTool::ScrollDown {
                    element_id: "ax:bar".into(),
                },
                "Verified downward movement.",
            );
        }
        let summary = comp.summary().unwrap();
        assert!(summary.contains("6 earlier verified steps"));
        assert!(summary.contains("Q4 Launch v2"));
        assert!(summary.contains("ScrollDown(ax:bar) ×4"));
    }

    #[test]
    fn json_receipt_compression_collapses_repeats_and_records_count() {
        let receipts = vec![
            json!({"step": 1, "operation": "OpenWindow", "observed": {}}),
            json!({"step": 2, "operation": "Observe", "observed": {}}),
            json!({"step": 3, "operation": "Observe", "observed": {}}),
            json!({"step": 4, "operation": "FillField", "failed": true, "error": "Field moved"}),
        ];
        let digest = summarize_json_receipts(&receipts).unwrap();
        assert_eq!(digest["compressed_earlier_steps"], 4);
        let text = digest["digest"].as_str().unwrap();
        assert!(text.contains("OpenWindow(verified)"));
        assert!(text.contains("Observe(verified) ×2"));
        assert!(text.contains("FillField(failed: Field moved)"));
    }
}
