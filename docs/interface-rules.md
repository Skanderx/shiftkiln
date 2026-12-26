# Shiftkiln interface rules

Use these rules in design, implementation and review across affected surfaces and siblings. Apply HTML control standards equally to GPUI equivalents. These rules supersede conflicting styling in the [earlier review](interface-review.md). Its screenshots document behavior. Use [A, list and inspector](interface-choice.md) from the [current comparison](interface-options/index.html).

## Ticket template

- **Goal** — As … I need to … so I can …
- **Scope** — Main view … Siblings … Shared controls …
- **Action and words** — Primary action … Enabling state … Facts to keep once … Cuts …
- **Design** — Reference and decision it informed … Options … Owner choice if required …
- **Acceptance** — Apply [all interface rules](interface-rules.md). Exercise … with fictional data at … widths. Expected keyboard, loading, error and return behavior …
- **Review** — Evidence by view … Regression case … Obsolete code removed … Checks still pending …

## Text

1. Delete copy people can act without, especially explanatory sublabels.
2. Use one customer term per concept everywhere. Keep jargon, internal names and implementation details out.
3. Move useful secondary explanations to tooltips available by pointer and keyboard focus. Cut help paragraphs and redundant hints.
4. Show each fact once per page, including across panes.
5. Give every input one label. Only a displayed error code may have a sublabel.
6. Write plain, literal copy. Avoid slogans, cute headings and claims followed by a negated alternative.
7. Name the exact action with a verb and object such as “Create task”. Avoid “Submit”.
8. Remove eyebrow labels, zero padding on numbers and all-caps styling.
9. Separate words and labels with alignment, grouping and space. Avoid separator characters such as middle dots and vertical bars.

## Less UI

10. Keep only what helps someone act or understand the current state.
11. Remove counts, timestamps, KPI tiles and share bars unless someone can act on them.
12. Minimize borders. Never nest them.
13. Never accent a left border with color.
14. Reserve badges for exceptions that demand attention. Leave routine states and metadata plain.
15. Give color a meaning and pair it with a visible cue independent of color.
16. Remove glows, gradients, pulsing dots and decorative icons.
17. Never use IconSparkles. Choose icons that explain an action or state.
18. Hide irrelevant sections. Show an empty state with a call to action only if the person can supply the missing data.

## Layout

19. Group related items tightly and separate unrelated groups with more space.
20. Place controls beside what they change.
21. Keep main content above the fold on a 14-inch laptop. Check narrow windows too.
22. Give each view one dominant element.
23. Reuse the shared page container. Use available width before wrapping or truncating. Add no text width caps.
24. Align edges and baselines precisely. Size sibling controls equally.
25. Reserve loading, hover and selection space. Keep selected font weight unchanged and prevent shifts.

## Behavior

26. Make the whole actionable row clickable with a cue visible before hover. Keep child actions independent.
27. Lead with a summary, cap long lists and offer “Show more”.
28. Use one skeleton matching the finished layout. Never chain skeletons or flash empty states while loading.
29. Give each view one filled primary button.
30. Never stack modals. Use an inline step or replace the view.
31. Encode tabs and filters in the URL for sharing and restoration on refresh or reopen. For native routes use a shareable view URL with safe navigation values only. Exclude drafts, paths and commands.

## Consistency

32. Reuse existing components and apply changes across sibling pages.
33. Keep each page simple and distinctive with one strong visual anchor.
34. Prefer recognizable logos for brands, dependencies and integrations where practical. Preserve accessible names.
35. Reserve monospace for code, commands, IDs and existing button and badge themes. Use body type in menus and dropdowns.
36. Draw straight chart segments and square marks. Keep single points visible.

## Design process

37. For large redesigns, draw about three structurally different options in a design tool. Wait for the owner to choose before coding.
38. Study Mobbin or a comparable reference. Record the source and the decisions it informed.
39. Critique each screen and cut again before presenting.
40. When removing UI, delete obsolete handlers, state, helpers and other unused code.

## Native audit and vocabulary

Use **repository** for a connected checkout, **task** for queued work, **step** for a unit of work and **attempt** for a run. **Review** means the owner's decision here. Name automated work **agent review**. Keep **Needs you** for decisions and **Waiting** for automatic waits. Use **Usage limit** for the configured threshold. A **Next check** is a recheck time, never a promised start.

| View and evidence | Main action | Cut or reconcile across siblings |
| --- | --- | --- |
| [Queue and first launch](interface/welcome.png), [compact](interface/queue-396.png) | Connect repository first, then Create task from New task or Resume work when paused with work ready | Remove onboarding steps that repeat Connect repository, passive counts and duplicate worker status. Keep Pause work reachable. Replace Held as a decision label with Needs you. Hide empty Finished guidance. |
| [Activity](activity.png) | Open task from an attempt | Group consecutive steps under one task title. Cut duplicate elapsed totals and passive shares. Keep measured failure evidence and mark partial readings. |
| [Task details](interface/try.png) | Answer a question or review a revision and Accept revision | Drop repeated list title in a split view. Keep the question above history. Separate Retry step from Send answer and restart. Require all review steps before acceptance. Offer Defer review only without an acceptance gate. |
| [Foreman](interface/foreman.png) | Read the local brief, optionally Ask Foreman | Drop LIVE BRIEF and repeated queue totals. Keep Copy brief local. Explain unavailable questions when local only or pending. Opening the brief costs no call. |
| [Settings](interface/settings.png) | Save settings | Collapse repeated pros and cons into Compare all. Show saved values only for differences. Keep limits beside their inputs and Reload settings for conflicts. |
| [Connect repository](interface/repository.png) | Connect repository | Replace project and folder variants with Repository folder. Keep the execution trust warning at commitment. Label Full check once and distinguish optional Quick check. |
| [New task](interface/add.png) | Create task | Replace Add to queue. Keep the recipient once and require reconfirmation on change. Hide prerequisite selection when none exist. Preserve independent branches by default. |
| [Project factory](interface/factory.png) | Inspect the definition before Activate for new tasks | Use Project factory for the configuration and workflow for a route within it. Drop OPEN FACTORY and repeated preview status. Hide replay submission until preview. Keep activation, replay and combined commit choice distinct. |
| [Set up Try](../src/desktop/review.rs) | Save command | Use Try command throughout. Remove duplicate saved examples. Hide Clear command on an empty field. Only Try launches it. Keep Stop available while running. |
| [Feedback](interface/report.png) | Preview fix, then Queue fix in a separate confirmation | Replace What went wrong as the page name. Ask What happened once. Keep screenshots local. Hide removal until attached and prevent confirmation after a recipient change until previewed again. |

Keep the side elevation from [brick.rs](../src/desktop/brick.rs) and the [shared controls](../src/desktop/controls.rs). Use a short flat lower face, small corner radius and even gaps between adjacent blocks. Keep hit areas fixed during presses. Retire shine, glow, accent rails, decorative scenes and nested frames. Give selected rows an explicit state and a stable background.

## Applicable checks for tickets and reviews

Use [native fixtures](../examples/verify_ui.rs) and [offline worker cases](../tests/queue.rs) as applicable. These are expected outcomes for future changes.

- Compare 1280 × 790 and 396 × 454 points, both sides of each breakpoint and 320-point stress captures. Check long titles, multiline drafts, scrolling, visible primary action, aligned fields, named targets at least 24 × 24 points and zero horizontal clipping.
- Traverse with Tab and Shift-Tab, including multiline fields. Verify visible focus, keyboard tooltips, shortcut parity, AccessKit selection and disclosure state. Exercise row and child actions separately. Escape and Back restore source, filter, loaded rows, scroll and focus. Guard unsaved edits on navigation and close. Reopen a filtered view from its URL.
- Exercise loading, first launch, missing readings, stale quota, overnight waits, pausing, failure, retry and cancellation confirmation. Check that a reset alone never starts a task. Check private drafts, offline Foreman, concurrent settings changes and factory previews without side effects.
- **Review regression** — With fictional tasks from the comparison, uncheck the last review step at laptop width, shrink to minimum size and try keyboard acceptance. Expect the same revision and unchecked step, unavailable acceptance and no decision written. Recheck it, open Feedback, type a draft and return through Keep editing. Verify focus and text survive. Change the recipient after preview and confirm Queue fix stays unavailable until a fresh preview.
