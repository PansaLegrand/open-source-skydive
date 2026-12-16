# Create a Word file or update a document copy

**Optional saved-file utility.** The isolated [Office library](../apps/desktop/src-tauri/office/src/lib.rs) works with files on disk. It cannot change the open editor or include unsaved edits. No result from this path counts toward live computer use.

Open the small symbol and type one request. These operations use the saved file and the words you supply. The configured model interprets your wording and can draft new content. Check the proposal carefully. The native utility processes file bytes locally without Office. You choose the original and destination yourself.

## Use an image answer

After a reviewed capture or attachment, ask for a plain-text summary. Compare dates and values to the image. The answer alone cannot write a file. Enter a title and choose **Review as Word draft** within five minutes. This starts a separate local request using the full answer, including text beyond the conversation history limit. Only **Save document** and selecting a folder can write the new file. Each nonempty line becomes a paragraph. No screenshot is embedded.

## Change a deck

1. Type `Replace "Draft" with "Final" in my presentation`.
2. Click **Choose file** and select one saved .pptx file. Skydive reads the file and prepares the changes in memory.
3. Check the original name, old and new text, match count and number of slides affected. **Cancel** leaves the original alone.
4. Click **Save a copy** and choose a folder. For `Deck.pptx`, Skydive creates `Deck-edited.pptx`. Pick a different folder if that name already exists.

This changes every supported exact, case-sensitive match. A match can be part of a longer word. Text in regular slide shapes can span multiple formatted runs within a paragraph. The operation leaves speaker notes, layouts and masters untouched. It does not add slides, target one slide, change pictures, edit charts or redesign a deck. Hidden slides may contain matching text. Review the copy before sharing it.

## Change a Word file

Use `Replace "June report" with "July report" in my document` for .docx body text. Headers and footers stay unchanged. If you have unsaved changes in an editor, save them yourself before selecting the source. A changed source invalidates the review.

## Create a new file

- `Create a blank Word document` saves `Untitled.docx` with one empty, editable paragraph.
- `Create a document titled "Meeting notes" with text "Review the July metrics."` saves `Meeting notes.docx` with that heading and paragraph.

Check the content, choose **Save document** or **Save blank .docx**, then select the folder. The supplied text is literal. A quoted phrase like “Email the report” becomes document content and cannot trigger an email. An unsaved blank document inside an existing Pages session remains a separate [B10 task](first-task.md).

## Scope and limits

Use ordinary, trusted .docx or .pptx files of at most 16 MiB. Legacy .doc and .ppt, macro-enabled formats, signed or encrypted packages, embedded objects and tracked edits are unsupported. A complex package can be refused even when a full Office editor can open it. Existing files may contain links and personal metadata. This is not a document sanitizer.

Quote literal replacements and check the returned text carefully. A replacement phrase is limited to 512 UTF-8 bytes. The model can also propose multi-paragraph content for a new Word document. Always inspect the rendered layout.

Review and picker choices expire after five minutes per stage. Opening a picker ends any local listening session. An expired, interrupted or changed request needs a fresh review. A system picker may stay visible after Stop. Cancel it to return. Stop cannot retract an already published file. In case of an uncertain outcome, inspect the folder before resuming. The host never retries a write automatically.

Processing is local. Your system may download a cloud-backed original or sync a file written to a shared folder. Use an unsynced folder for a strictly local trial.

## Reproduce the benchmark

From the repository root run `npm run bench:documents`. The native tests exercise typed proposal fixtures, preview, one-use permit and write path as the application. A temporary directory stands in for the system pickers. Python 3.9+ checks the output independently. Separate WebView tests simulate picker responses and check the review controls.

To repeat the native picker trial in an empty test directory run the following command.

~~~sh
python3 scripts/verify-document-copy.py create work/example
~~~

Use the two replacement requests above, choosing `Draft` and `Final` for **both** sources. Save the copies and a blank Word document into that same test directory. Then run the checks below.

~~~sh
python3 scripts/verify-document-copy.py check work/example
python3 scripts/verify-document-copy.py check-blank work/example/Untitled.docx
~~~

[Observed results](benchmarks.md#local-document-copies) · [Delivery order](../ROADMAP.md#delivery-order)
