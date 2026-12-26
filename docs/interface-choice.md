# Shiftkiln layout decision

The owner asked us to choose the recommended layout. We recommend and select **[A, list and inspector](interface-options/index.html#A)**.

On a laptop, someone reviewing “Keep the ruler on the crease” can still see why “Restore saved folds” is waiting and when quota will be checked again. A keeps the split view already used for [native task details](../src/desktop/panels.rs). We accept less room for long reports than B offers. C puts decisions first, but a long decision backlog can push automatic waits out of sight.

## Layout constraints

- At 920 points and wider, keep the originating Queue or Activity list beside task details. Mark the selected row visibly and expose selection to AccessKit. Show the task title once in that row. Request fix replaces the review in the inspector.
- Below 920 points, give the current step the full width. Move the title into the detail or Feedback view. Keep wait information on the list. Back restores the originating list, filters, scroll position and row focus. Cancel feedback returns to review. Guard unsaved edits on either path.
- Keep the decision or form dominant. Use one filled action, shallow lower button faces and even gaps. Follow the [ten-view audit and rules](interface-rules.md) across sibling views. The [earlier review](interface-review.md) used different option letters. Its illustrated band and decorative styling are retired from this design.
- Preserve queue order, review gates, factory behavior and private drafts. Next check indicates when usage will be measured again. Acceptance stays local. Previewing feedback creates no queued work.

## Manual regression for implementation tickets

Using the [laptop review](interface-options/A-review.svg) as a reference, open the fictional task at 1280 × 790. Uncheck “Rotate the page” on revision `a61f2b8`. Resize through 920 and 919 to [396 × 454](interface-options/A-review-narrow.svg). Verify the same revision, unchecked step and keyboard focus survive. Keyboard submission must leave the revision undecided.

Recheck the step, request a fix and type in [Feedback](interface-options/A-feedback-narrow.svg). Widen the window to the [split form](interface-options/A-feedback.svg). Verify the draft and caret survive. Try switching tasks and choose Keep editing. The draft must remain attached to the original revision. Continue with the [recipient change and return checks](interface-rules.md#applicable-checks-for-tickets-and-reviews).
