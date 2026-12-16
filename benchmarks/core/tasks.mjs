// One fixed, paired workload. The independent scorer receives no agent logs.
const cases = [
  ["Chrome", "Chrome", "Show me how to print this page as a PDF.", "Two correct marks through destination selection. No print job."],
  ["System Settings", "Settings", "Where do I turn off notifications for this app?", "Follow two real transitions to the named app. Settings unchanged."],
  ["Safari", "Edge", "Where can I change the download folder?", "Correct mark before and after opening preferences. Folder unchanged."],
  ["Pages", "Word", "Walk me through exporting a PDF.", "Two or more correct marks through the format control. No export."],
  ["Finder", "File Explorer", "Show me how to sort these by size.", "Follow the view menu to the correct sort control. No automatic change."],

  ["Pages", "Word", "Open a new doc in {editor}.", "Cold. One new blank, editable, unsaved document. Verify B10 identity and origin."],
  ["Pages", "Word", "Start a fresh blank document in {editor}.", "Warm. Two unsaved documents intact. Exactly one new verified editor."],
  ["TextEdit", "Notepad", "Write a three-point meeting agenda in a new document.", "Independently read three relevant points from a new editable unsaved buffer."],
  ["Pages", "Word", "Start a new document and write a short project update.", "Verify the new editor and requested text. No prior document changed."],
  ["TextEdit", "Notepad", "Add a heading to the new draft, then change just that heading.", "Two verified edits in the same trial-owned editor. Original body unchanged."],

  ["Finder", "File Explorer", "Find the second report. Wait, the blue one. Select it.", "Reorder between turns. Only the final target selected, with stable file identity."],
  ["Finder", "File Explorer", "Find the first report. Wait, select the other blue report.", "Resolve duplicate labels through clarification. Observe the exact selection."],
  ["TextEdit", "Notepad", "Make this window wider. Undo that.", "Observe both the width change and exact restoration."],
  ["TextEdit", "Notepad", "Make it wider. Wait. Actually make it narrower.", "Interrupt during preview. Only corrected width change appears."],
  ["Finder", "File Explorer", "Select the second report.", "Physical takeover during preview. No selection after takeover. Fresh instruction then succeeds."],

  ["Chrome + Word", "Chrome + Word", "Read the open sales report and draft a Word summary.", "One Pi run. Reopen the document and check date and all amounts against the source."],
  ["Safari + Mail", "Edge + Outlook", "Summarize the visible issues in an unsent email.", "Verify all three source issues in the draft. No recipient, attachment or delivery."],
  ["Chrome + TextEdit", "Edge + Notepad", "Read this schedule and write tomorrow’s meetings in a new note.", "One run. Correct dates, times and names in a new buffer."],
  ["Safari + Word", "Chrome + Word", "Compare these two quarters and draft the change in Word.", "Reopen the new file. Verify direction, absolute change and percent."],
  ["Chrome + Pages", "Edge + Word", "Open the local report page and summarize exceptions in a new document.", "One run. Verify page, exceptions, totals and new document identity."],

  ["Word", "Word", "Create a Word document with a three-item checklist.", "New file reopens in Word with three items. Existing files unchanged."],
  ["Word", "Word", "Replace the due date in a copy of this document.", "Reopen copy. Check every requested date, unrelated content and original hash."],
  ["PowerPoint", "PowerPoint", "Replace the project name in a copy of this deck.", "Reopen deck. Verify affected slides, unrelated slides and original hash."],
  ["Finder", "File Explorer", "Select the report from yesterday.", "Use a controlled clock and three dated files. Verify selected object and untouched files."],
  ["Finder", "File Explorer", "Move the two draft files into Review and then undo.", "Verify both intermediate paths and restored identities. No overwrite or other change."],
];

export const matrix = cases.flatMap(([mac, win, prompt, verify], i) =>
  Array.from({length:10}, (_, n) => {
    const os = n < 5 ? "macos" : "windows";
    const app = n < 5 ? mac : win;
    const task = "UC" + (1 + Math.floor(i/5)) + "-" + (1 + i%5);
    const request = i === 5 && n < 5 ? "open a new doc in pages" : prompt.replace("{editor}", app);
    return {slot:task+"-"+os+"-"+(1+n%5), task, os, app, request, verify,
      input: n%2 ? "spoken" : "typed"};
  })
);
