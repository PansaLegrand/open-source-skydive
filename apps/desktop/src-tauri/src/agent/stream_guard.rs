//! Idempotent SSE chunk guard and incremental `batch` step validator.
//!
//! Modeled after Freefall's `brain/stream_guard.py` and adapted to Skydive's
//! strict JSON tool-call streams:
//! 1. Drops exact duplicate SSE frames (`sequence_number` + payload hash) from
//!    retrying relays while failing closed on divergent payloads at the same
//!    sequence number.
//! 2. Reconstructs offset- and attempt-tagged argument deltas in order and
//!    exactly once, dropping replayed prefixes on reconnect attempts and
//!    halting immediately (`Err`) if a new attempt diverges from bytes already
//!    accumulated.
//! 3. Incrementally inspects `"batch"` argument streams as each `{ ... }` step
//!    object closes inside `"steps": [...]`, aborting mid-stream if step count
//!    exceeds `5` or any completed step names a non-batchable operation.
use super::Answer;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

const BAD: &str = "Incomplete or conflicting planner tool stream. No action was issued.";
const MAX_ARGS_LEN: usize = 65_536;
const MAX_GAP_CHUNKS: usize = 16;
const MAX_BATCH_STEPS: usize = 5;

fn digest_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

#[derive(Default)]
pub(super) struct StreamGuard {
    seen_sequences: HashMap<u64, u64>,
    attempt: u32,
    attempt_cursor: usize,
    emitted: String,
    gap_buffer: BTreeMap<usize, String>,
    checked_batch_steps: usize,
    batch_scan_cursor: Option<usize>,
}

impl StreamGuard {
    /// Returns `Ok(true)` for a fresh frame, `Ok(false)` for an exact duplicate
    /// replay of an already-processed `sequence_number`, or `Err(BAD)` if a
    /// duplicate sequence number carries different content.
    pub(super) fn accept_frame(&mut self, msg: &Value, raw_frame: &str) -> Answer<bool> {
        let Some(seq) = msg.get("sequence_number").and_then(Value::as_u64) else {
            return Ok(true);
        };
        if self.seen_sequences.len() >= 4096 && !self.seen_sequences.contains_key(&seq) {
            return Err(BAD);
        }
        let hash = digest_str(raw_frame);
        match self.seen_sequences.get(&seq).copied() {
            None => {
                self.seen_sequences.insert(seq, hash);
                Ok(true)
            }
            Some(prev) if prev == hash => Ok(false),
            Some(_) => Err(BAD),
        }
    }

    pub(super) fn emitted(&self) -> &str {
        &self.emitted
    }

    pub(super) fn has_pending_gaps(&self) -> bool {
        !self.gap_buffer.is_empty()
    }

    /// Append an argument delta with optional byte `offset` and retry `attempt`.
    /// Standard OpenAI/Chat deltas omit `offset`/`attempt` and append sequentially;
    /// relays that tag `offset` / `attempt` get deduplication, gap ordering, and
    /// divergence rejection.
    pub(super) fn push_delta(
        &mut self,
        part: &str,
        offset: Option<usize>,
        attempt: Option<u32>,
    ) -> Answer<&str> {
        if part.is_empty() {
            return Ok(&self.emitted[self.emitted.len()..]);
        }
        let start_len = self.emitted.len();
        if let Some(att) = attempt {
            if att < self.attempt {
                // Stale chunk from a superseded attempt.
                return Ok(&self.emitted[start_len..]);
            }
            if att > self.attempt {
                self.attempt = att;
                self.attempt_cursor = 0;
                self.gap_buffer.clear();
            }
        }
        let off = offset.unwrap_or(self.attempt_cursor);
        if attempt.is_some() || offset.is_some() {
            self.push_at_offset(off, part)?;
        } else {
            if self.emitted.len() + part.len() > MAX_ARGS_LEN {
                return Err(BAD);
            }
            self.emitted.push_str(part);
            self.attempt_cursor = self.emitted.len();
        }
        Ok(&self.emitted[start_len..])
    }

    fn push_at_offset(&mut self, offset: usize, part: &str) -> Answer<()> {
        let end = offset.checked_add(part.len()).ok_or(BAD)?;
        if end > MAX_ARGS_LEN {
            return Err(BAD);
        }
        if offset > self.emitted.len() {
            // Out-of-order chunk ahead of a gap: buffer until the gap fills.
            if let Some(existing) = self.gap_buffer.get(&offset) {
                if existing != part {
                    return Err(BAD);
                }
                return Ok(());
            }
            if self.gap_buffer.len() >= MAX_GAP_CHUNKS {
                return Err(BAD);
            }
            self.gap_buffer.insert(offset, part.to_owned());
            return Ok(());
        }
        self.merge_contiguous(offset, part)?;
        while let Some((&next_off, _)) = self.gap_buffer.first_key_value() {
            if next_off > self.emitted.len() {
                break;
            }
            let chunk = self.gap_buffer.remove(&next_off).unwrap();
            self.merge_contiguous(next_off, &chunk)?;
        }
        Ok(())
    }

    fn merge_contiguous(&mut self, offset: usize, part: &str) -> Answer<()> {
        let overlap_end = self.emitted.len().min(offset + part.len());
        let overlap_len = overlap_end.saturating_sub(offset);
        if overlap_len > 0 {
            let expected = self.emitted.get(offset..overlap_end).ok_or(BAD)?;
            let actual = part.get(..overlap_len).ok_or(BAD)?;
            if expected != actual {
                return Err(BAD);
            }
        }
        if offset + part.len() > self.emitted.len() {
            let suffix = part.get(overlap_len..).ok_or(BAD)?;
            if self.emitted.len() + suffix.len() > MAX_ARGS_LEN {
                return Err(BAD);
            }
            self.emitted.push_str(suffix);
        }
        self.attempt_cursor = self.attempt_cursor.max(offset + part.len());
        Ok(())
    }

    /// Incrementally checks completed `{ ... }` objects inside `"batch"`'s
    /// `"steps": [ ... ]` array while streaming so invalid sub-operations or
    /// oversized batches (`> 5` steps) fail closed immediately without waiting
    /// for trailing deltas.
    pub(super) fn check_incremental_batch(&mut self, tool_name: &str) -> Answer<usize> {
        if tool_name != "batch" {
            return Ok(0);
        }
        let buf = self.emitted.as_bytes();
        let mut idx = match self.batch_scan_cursor {
            Some(pos) => pos,
            None => {
                let Some(array_open) = find_steps_array_open(&self.emitted) else {
                    return Ok(self.checked_batch_steps);
                };
                self.batch_scan_cursor = Some(array_open + 1);
                array_open + 1
            }
        };

        while idx < buf.len() {
            while idx < buf.len() && matches!(buf[idx], b' ' | b'\t' | b'\r' | b'\n' | b',') {
                idx += 1;
            }
            if idx >= buf.len() || buf[idx] == b']' {
                self.batch_scan_cursor = Some(idx);
                break;
            }
            if buf[idx] != b'{' {
                return Err(BAD);
            }
            let Some(obj_end) = scan_balanced_json_object(&self.emitted, idx)? else {
                // Current step object is still streaming.
                self.batch_scan_cursor = Some(idx);
                break;
            };
            let raw_step = &self.emitted[idx..=obj_end];
            validate_batch_step_json(raw_step)?;
            self.checked_batch_steps += 1;
            if self.checked_batch_steps > MAX_BATCH_STEPS {
                return Err(BAD);
            }
            idx = obj_end + 1;
            self.batch_scan_cursor = Some(idx);
        }
        Ok(self.checked_batch_steps)
    }
}

fn find_steps_array_open(raw: &str) -> Option<usize> {
    let key = "\"steps\"";
    let pos = raw.find(key)?;
    let rest = &raw[pos + key.len()..];
    let trimmed = rest.trim_start();
    let after_colon = trimmed.strip_prefix(':')?.trim_start();
    if !after_colon.starts_with('[') {
        return None;
    }
    let offset_in_rest = rest.len() - after_colon.len();
    Some(pos + key.len() + offset_in_rest)
}

fn scan_balanced_json_object(raw: &str, start: usize) -> Answer<Option<usize>> {
    let bytes = raw.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                if depth == 0 {
                    return Err(BAD);
                }
                depth -= 1;
                if depth == 0 {
                    return Ok(Some(i));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

fn validate_batch_step_json(raw_step: &str) -> Answer<()> {
    let step: Value = serde_json::from_str(raw_step).map_err(|_| BAD)?;
    let Some(obj) = step.as_object() else {
        return Err(BAD);
    };
    let op = obj
        .get("action")
        .or_else(|| obj.get("operation"))
        .and_then(Value::as_str)
        .ok_or(BAD)?;
    if !matches!(
        op,
        "press"
            | "click_element"
            | "focus_field"
            | "press_key"
            | "type_text"
            | "click_point"
            | "right_click_point"
            | "drag_point"
    ) {
        return Err(BAD);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn duplicate_sequence_frames_drop_cleanly_while_divergent_frames_fail() {
        let mut guard = StreamGuard::default();
        let f1 = r#"{"type":"response.function_call_arguments.delta","sequence_number":3,"delta":"{\"a\":"}"#;
        let v1: Value = serde_json::from_str(f1).unwrap();
        assert_eq!(guard.accept_frame(&v1, f1), Ok(true));
        assert_eq!(guard.accept_frame(&v1, f1), Ok(false));

        let tampered = r#"{"type":"response.function_call_arguments.delta","sequence_number":3,"delta":"{\"b\":"}"#;
        let v2: Value = serde_json::from_str(tampered).unwrap();
        assert!(guard.accept_frame(&v2, tampered).is_err());
    }

    #[test]
    fn offset_gaps_and_retry_attempts_reconstruct_once_and_reject_divergence() {
        let mut guard = StreamGuard::default();
        // Out-of-order chunk arrives ahead of offset 0.
        assert_eq!(
            guard.push_delta(r#""text":"Jev"}"#, Some(1), Some(1)),
            Ok("")
        );
        assert!(guard.has_pending_gaps());
        // Gap at offset 0 fills and flushes both in order.
        assert_eq!(
            guard.push_delta("{", Some(0), Some(1)),
            Ok(r#"{"text":"Jev"}"#)
        );
        assert!(!guard.has_pending_gaps());
        assert_eq!(guard.emitted(), r#"{"text":"Jev"}"#);

        // Duplicate chunk at same offset is a no-op.
        assert_eq!(guard.push_delta("{", Some(0), Some(1)), Ok(""));

        // Reconnect attempt 2 replays the prefix identically and extends it — wait,
        // test on an open object first:
        let mut retry_guard = StreamGuard::default();
        assert_eq!(
            retry_guard.push_delta(r#"{"text":"Je"#, Some(0), Some(1)),
            Ok(r#"{"text":"Je"#)
        );
        // Attempt 2 replays prefix and finishes.
        assert_eq!(
            retry_guard.push_delta(r#"{"text":"Jev"}"#, Some(0), Some(2)),
            Ok(r#"v"}"#)
        );
        assert_eq!(retry_guard.emitted(), r#"{"text":"Jev"}"#);

        // Attempt 3 diverges on already-accumulated prefix -> fails closed!
        assert!(retry_guard
            .push_delta(r#"{"text":"Bob"}"#, Some(0), Some(3))
            .is_err());
    }

    #[test]
    fn incremental_batch_validator_counts_valid_steps_and_aborts_early_on_invalid_or_sixth_step() {
        let mut guard = StreamGuard::default();
        guard
            .push_delta(
                r#"{"steps":[{"action":"focus_field","element_id":"ax:1"}"#,
                None,
                None,
            )
            .unwrap();
        assert_eq!(guard.check_incremental_batch("batch"), Ok(1));

        // Partial second step does not fail while still open.
        guard
            .push_delta(r#",{"action":"type_text","text":"Jev""#, None, None)
            .unwrap();
        assert_eq!(guard.check_incremental_batch("batch"), Ok(1));

        // Closing second step increments count to 2.
        guard
            .push_delta(r#","submit":true}]}"#, None, None)
            .unwrap();
        assert_eq!(guard.check_incremental_batch("batch"), Ok(2));

        // Non-batchable smuggled operation aborts mid-stream immediately.
        let mut bad_op = StreamGuard::default();
        bad_op
            .push_delta(
                r#"{"steps":[{"action":"open_app","app":"Safari"},"#,
                None,
                None,
            )
            .unwrap();
        assert!(bad_op.check_incremental_batch("batch").is_err());

        // 6th step aborts mid-stream before array even closes.
        let mut too_many = StreamGuard::default();
        let six = (1..=6)
            .map(|i| format!(r#"{{"action":"press","element_id":"ax:{i}"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        too_many
            .push_delta(&format!(r#"{{"steps":[{six}"#), None, None)
            .unwrap();
        assert!(too_many.check_incremental_batch("batch").is_err());
        let _ = json!(true);
    }
}
