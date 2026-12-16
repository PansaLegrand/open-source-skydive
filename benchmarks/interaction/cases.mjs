// Stable case names are also the release evidence contract.
export const journeys = Object.freeze({
  "previous": "select the exact previous window locally without sending the draft",
  "staleHint": "a stale previous-window choice never falls back to another window",
  "contextAccess": "a missing grant is explained at the window task before any OS prompt",
  "escape": "Escape interrupts the planner and discards a late reply",
  "denied": "denying Accessibility keeps the draft and never asks the planner",
  "cancel": "cancel a different fallback goal and keep the request editable",
  "single": "one ordinary window action runs without a prompt or follow-up",
  "sequence": "two actions run without prompts and only after verified readback",
  "launch": "an exact app launch runs once without confirmation",
  "guide": "pointing is read-only even when the target is actionable",
  "unbound": "a proposal without native dispatch eligibility cannot run",
  "doubleClick": "double click never schedules a duplicate and Stop wins",
  "late": "Stop during preview blocks a late completion from continuing",
  "steer": "steering during replanning retires Blue before running Green",
  "revoke": "permission revocation mid-task blocks the next request",
  "unknown": "unknown result requires explicit reconciliation and never retries",
  "speech": "speech correction replaces the original transcript before text-only permission",
  "private": "refusing transcript sharing never submits speech as typed text",
  "draft": "edit an unsent draft without prompts, extra disclosure or dispatch",
  "critical": "an unsupported critical action never reaches execution",
  "second": "interruption during the second preview preserves the first verified change"
});
