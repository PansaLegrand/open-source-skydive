// Stable case names are also the release evidence contract.
export const journeys = Object.freeze({
  "escape": "Escape interrupts the planner and discards a late reply",
  "denied": "denying Accessibility keeps the draft and never asks the planner",
  "cancel": "cancel rejects the entire proposal and keeps the request editable",
  "runOnly": "Run only refuses follow-up disclosure even after success",
  "doubleClick": "double click grants one step and the second operation waits for approval",
  "late": "Stop during preview blocks a late completion from continuing",
  "steer": "steering during replanning retires Blue before approving Green",
  "revoke": "permission revocation mid-task blocks the next request",
  "unknown": "unknown result requires explicit reconciliation and never retries",
  "speech": "speech correction replaces the original transcript before text-only permission",
  "private": "refusing transcript sharing never submits speech as typed text",
  "second": "interruption on the second review keeps the first receipt without another action"
});
