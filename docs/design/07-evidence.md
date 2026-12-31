# 07 — Where the requirements come from

A requirement is easier to trust, and to argue with, when its source is known. This file ties the
larger requirements to the products, guidelines and research behind them.

**How far to trust it.** The product research was done on 2026-12-11 by reading vendors' own
documentation, changelogs and posts. Pages were read through a tool that summarises, so no
interface wording here is a quotation; check a page before copying a string from it. Items marked
*(unverified)* came from a search result, a secondary source, or a user's report, and were not
confirmed on a primary page. Complaints are from forums and blogs, which shows that a problem
exists, not how common it is.

## 1. What other tools do, and what vanGogh takes

### Asking

| Pattern | Seen in | Taken as |
|---|---|---|
| A prompt box on the canvas at the selection, with a shortcut, plus a side panel for long work. It can be turned off | Figma's agent; Subframe | A-08, A-03 |
| The selection as context, shown as a chip, fixed when the message is sent | Figma; Claude Code in VS Code; Lovable | A-02 |
| One prompt for several selected elements; picking among overlapping ones | Lovable; Bolt | A-02 scope, E-11 "Select layer ▸" |
| Notes and drawn marks on a screen, numbered, sent as one request | Cursor's design mode; Figma Make; Lovable | E-14 "Send to AI" |
| Comments as the main way to ask for changes | Claude Design; Codex's in-app browser | E-14, A-09 |
| @ for components, variables and styles; a library picker in the prompt | Figma's agent; Subframe | A-02 |
| An "insert here" control at the edge of a selection | Subframe | A-08 |
| Spoken input, shown as text before sending | Figma; Claude Code; Stitch | A-02 dictation |
| The last message with ↑; drafts kept per conversation; a failed send returns the text | Raycast; Codex; Claude Code; Devin | A-02 |
| A side question that doesn't change the run | Claude Code; Codex; Cursor | A-02 |

### While it works

| Pattern | Seen in | Taken as |
|---|---|---|
| A marker on the frame being worked on that opens the run | Figma's agent | A-19 run marker |
| Work streamed onto the canvas in small pieces | Stitch; Framer; Subframe (by section) | A-19 |
| Steer, queue, or stop-and-send, chosen when sending; a queue that can be edited and reordered | VS Code; Warp; Replit; Bolt | A-02 |
| Steering takes effect at the next step, and the interface says so | Claude Code; Copilot; Zed; Lovable | A-19 |
| The queue pauses on a failure and discards nothing | Warp | A-02 |
| Stop keeps what was done, and the agent confirms it stopped | Claude Code; VS Code; Linear's agent rules | A-06, 06 |
| How much of the work is shown, as named levels; repeated steps collapsed | Cursor; VS Code; Claude's desktop app; Luke Wroblewski's essay on showing agents' work | A-05 |
| A checklist for long work that survives a reload | Claude Code; Cursor; Linear | A-05 |
| A one-line recap on return | Claude Code | A-05 |
| An agent that hasn't started is shown as not responding, not as busy | Linear | A-05, A-12 |
| "Follow the agent" as a switch | Zed | A-19 |

### Reviewing

| Pattern | Seen in | Taken as |
|---|---|---|
| Changes held until applied, with a before/after switch | v0's design mode; Figma Make; Bolt | A-07 |
| Accept or reject per piece, per file and for all | Zed; Codex; VS Code; Google Docs | A-07, per layer and per property |
| Typing into a proposed change before accepting it | VS Code | A-07 |
| Marking parts as reviewed | VS Code | A-07 "Seen" |
| Review of the last turn only | Codex; Claude Code | A-07 |
| A tray of alternatives with the original as a card, previewed live on the canvas, one input to refine them all | Subframe | A-18 |
| Alternatives side by side on the canvas, and combining parts of them | Subframe; Stitch *(the side-by-side detail is from secondary sources)* | A-18 |
| One checkpoint per request; undo that returns the request to the input | Claude Code | A-06 "Undo and ask again" |
| A restore that lists what it will and won't restore | Replit; VS Code; Claude Code | A-06, E-20 |
| Restoring adds to the history instead of cutting it | v0; Figma's version history | E-20 |
| A report at the end: what changed, checks run, evidence | Antigravity; Replit; Addy Osmani's "PR contract" | A-06 |
| The agent comments instead of changing when a case is unclear | Figma's agent | A-06 "Noticed", A-17 |

**Not found anywhere:** accepting or rejecting an agent's design changes per layer or per
property; a design check run automatically on an agent's result and shown in its review; a
per-result list of the components and variables it used. These are where vanGogh can be ahead.

### Plans, questions, memory

| Pattern | Seen in | Taken as |
|---|---|---|
| The plan as an editable document with versions; approving it also sets how freely it runs | Lovable; Warp; VS Code; Factory; Claude Code | A-17 |
| A plan lists what is out of scope | Replit | A-17 "what it won't touch" |
| Question cards with options, "something else", and skip; a setting for how often to ask | Subframe; Warp; Claude Code | A-17, A-13 |
| Planning is never skipped in automatic modes | Cursor; Antigravity | A-17 |
| Memory the agent proposes and a person approves | Devin | S-06b |
| Showing which rules and memory a response used | VS Code; Cursor; Claude Code | A-06 receipt |
| Project guidance as a file any agent reads | Stitch's DESIGN.md; Figma Make's guidelines folder; the AGENTS.md convention; OpenDesign | S-06b Brief |
| Guidance with an edit history and an owner | Linear; Notion | S-06b |

### Models, usage, limits

| Pattern | Seen in | Taken as |
|---|---|---|
| Models described by the job they suit | Codex; Claude Code | A-04 |
| "This conversation" against "my default" as separate choices | Claude Code; Zed | A-04 |
| A model switch recorded in the transcript | Amp; Claude Code | A-04 |
| An announced fallback to another model | Warp; Cursor; ChatGPT | A-04 |
| At a limit: finish the step, show the reset, continue automatically with a cancel | Claude Code; Codex | A-06, A-14 |
| The limit message says which limit and whether another model helps | Claude Code | A-06 |
| An estimate before a costly request | Framer; asked for by users of several tools | A-02 route line |

### Outside agents

| Pattern | Seen in | Taken as |
|---|---|---|
| Agents as named actors acting for a person, who stays the owner | Linear; GitHub | A-12 |
| One contract for built-in and outside agents: steps, state, acknowledgement, stop | Linear | A-12, 06 |
| The outside agent asks before its first write | Paper | A-12 first contact |
| Fixed words for a connection's state | Claude Code | A-12 |

### The editor

| Pattern | Seen in | Taken as |
|---|---|---|
| Panels fixed and resizable; floating panels were tried and withdrawn because they slowed people down | Figma's account of its 2024 redesign | 00, 02 |
| A "minimize" mode that keeps tools reachable, replacing "hide" | the same | 02 |
| State shown without hover: a blend mode behind a tooltip was changed back to a visible control | the same | 00 |
| Where a value comes from shown in the panel | Webflow's style labels *(from a search result)* | E-07 |
| Editing many layers at once, across frames and variants | Figma | E-07 |
| A check whose rows highlight on the canvas, preview a value on hover, offer other values, and apply to one, some or all | Figma's Check designs | E-15 |
| Version history: named versions, restore that keeps the replaced state, duplicate from a version, side-by-side and overlay compare | Figma | E-20 |
| A meter and early warning for a file near its memory limit, with what is using it | Figma | E-01 |
| Inspect on click, variables shown by name, "ready for dev", changes since | Figma's Dev Mode | E-08 |
| A capture of a running app into one frame per distinct screen, with a summary of what was captured and why | Figma's code-to-canvas workflow | S-10d |

### The shell

| Pattern | Seen in | Taken as |
|---|---|---|
| A command palette that is everywhere, complete, forgiving and shows shortcuts | Superhuman's five rules; Figma's Actions; Raycast; VS Code's guidelines | S-11, 00 |
| Settings that are searchable, linkable, marked when changed and reset per row | VS Code | S-13 |
| Shortcuts searchable by keystroke, with conflicts shown | VS Code | S-13 |
| A weekly slot for small fixes | Linear's "Quality Wednesdays" | 04 |

## 2. What other tools get wrong, and what vanGogh does instead

| Complaint | Where | vanGogh's requirement |
|---|---|---|
| A change to one element restyles its surroundings | v0's design mode; an early Stitch; Figma Make *(the last unverified)* | Scope is enforced by the system and shown on the result (A-02, A-06) |
| Agent work lost: an undo that shows briefly; two version histories that disagree; deleted screens missing from history | Figma's forum | Show the available recovery action and its lifetime (00, A-06, E-20) |
| ⌘Z doesn't undo what the agent did | documented by Subframe | AI changes are in the same history (00) |
| Rejecting an agent's change restores the whole object over the person's later edits | the harness study's own test of tldraw's starter kit | Reject undoes a property; the person's edit wins (A-07) |
| The agent breaks layout structure, fakes spacing with empty frames, types colours instead of using variables | Figma's forum *(partly unverified)* | "Still editable" and "not from the system" on every result (A-06, 06) |
| Results that look the same as everyone's | Figma's forum; Anthropic's own writing on default output | Brief, references, the library picker, directions from differing briefs (A-02, A-18, S-06b) |
| Usage spent on the agent's own loops and mistakes; no estimate first | v0, Figma Make, Copilot, Cursor users | Budgets that stop a loop and say so; an estimate on the route line; hand edits and instant fixes use nothing (A-14) |
| Comments to the agent silently dropped | documented by Anthropic for Claude Design | A comment sent to the AI shows sent, read, answered (E-14) |
| A design check that flags intended exceptions and can't be told to stop | Figma's forum | "Keep as is", with a reason, remembered (E-15) |
| Design-system guidance copied per file and republished by hand | Figma's forum | One brief per project, a file in its folder (S-06b) |
| Two overlapping edit modes; a mode shown that isn't the one in effect | Claude Design; Figma Make; Cursor's forum *(unverified)* | Few modes, named by what they do, always shown (A-04) |
| An agent that says it succeeded when it didn't | measured at about a third of public coding sessions by Transluce (2026) | Checked, not claimed (A-06, 06) |
| Context shortened silently, dropping instructions | Claude Code users *(unverified)* | The transcript marks it and says what was kept (A-05) |
| Approvals nobody reads | Anthropic reports 93% of permission prompts approved | Avoid redundant approvals. Surface native permission requests and destructive decisions (03) |
| Too many agents to watch | Simon Willison; Luke Wroblewski | Notify only when needed; one place that lists what needs the person (S-14, S-03) |

## 3. Guidelines and rules

| Rule | Source | Used in |
|---|---|---|
| 0.1 s feels instant; 1 s keeps the train of thought; 10 s is the limit of attention | Nielsen Norman Group, response-time limits | 04 |
| Every interaction under 100 ms, aiming for 50 | Superhuman | 04 |
| Interaction delay at the 75th percentile at or under 200 ms | web.dev (INP) | 04 |
| 60 frames a second at a stated scene size | Atlassian's whiteboard engineering account | 04 |
| A quick performance check on every change with a wide margin, and a lab of old machines for the subtle cases | Figma's account of its performance testing | 04 |
| No indicator under a second; a shaped placeholder for a view; progress for long work | Nielsen Norman Group on skeleton screens | 04 |
| Delay an indicator, then keep it a minimum time; settle changes within half a second; keep state in the address; never block paste | Vercel's web interface guidelines | 00, 04 |
| Don't confirm routine actions; provide undo; confirm only the irreversible, naming the thing, with verb buttons | Nielsen Norman Group on confirmation dialogs; Apple's guidelines *(the Apple pages from a search result)* | 00, S-12 |
| Empty states say what belongs here and how to fill it; empty and error are different | Nielsen Norman Group; Stripe's app patterns *(from a search result)* | 00 |
| Errors: by the source, specific, with a remedy, no blame, input kept | Nielsen Norman Group | 00 |
| Disabled controls explain themselves and stay focusable | Smashing Magazine | 00 |
| Drag: alternatives to dragging, valid targets shown, undo, auto-scroll, a count badge | Apple's guidelines on drag and drop | 00 |
| Shortcuts: don't take the system's, mind keyboard layouts | Apple's guidelines on keyboards | 00 |
| Every drag has a non-drag way (2.5.7); minimum target size (2.5.8); focus not hidden (2.4.11); single-key shortcuts can be turned off or remapped (2.1.4); the shell reflows, a canvas is exempt (1.4.10) | WCAG 2.2 | 00 |
| Onboarding only when it can't be avoided; teach in context | Nielsen Norman Group | S-01 |
| Short specs get read; one owner; say what is out of scope | Linear's method; Shape Up | README |
| Goals, then signals, then measures | Google's HEART framework | README |

For AI:

| Rule | Source | Used in |
|---|---|---|
| Easy to invoke and to stop; easy to dismiss; easy to correct; global controls; say what changed | Horvitz, "Principles of Mixed-Initiative User Interfaces" (1999); Amershi et al., "Guidelines for Human-AI Interaction" (2019) | principle 9, A-19, A-07 |
| Ask before the irreversible; make results easy to refine and revert; consider offering alternatives; most likely option first | Apple's guidelines on generative AI and machine learning | A-07, A-18 |
| Raise automation gradually as trust is earned; every failure has a way forward | Google's People + AI Guidebook | S-06b automatic apply, J-7 |
| Keep direct manipulation beside prompting; let one part change while the rest stays | Nielsen Norman Group | A-07, A-08 |
| Finished-looking output is checked less; present it as a draft | Nielsen Norman Group | A-06 |
| A model's stated reasoning is not a record of what it did | Nielsen Norman Group | A-05 |
| Standing "may be wrong" notices become noise | Nielsen Norman Group | 03 |
| Friction reduces blind acceptance but is disliked; use it only where stakes are high | Buçinca et al. (2021) | A-07 hold to accept |
| An explanation helps only when it makes checking cheaper than trusting | Vasconcelos et al. (2023) | A-06 receipt, A-07 |
| Experienced people supervise by watching and interrupting, not by approving each step | Anthropic's study of agent autonomy (2026) | A-19 |
| Mark AI-made content; drop the mark when a person edits it | IBM Carbon | E-08 "Made by" |

## 4. Research behind the system requirements

From the harness-engineering study and the earlier AI-harness research in this repository. The
grades and limits are theirs.

| Finding | Source | Used in |
|---|---|---|
| A design request needs three kinds of evidence: pixels for symptoms, object identities for targets, the person for intent | the study's design chapter | A-17, 06 |
| A model corrects itself with reliable outside feedback, and not with another prompted model's feedback | Huang et al. (2024); Kamoi et al. (2024) | principle 12, 06 |
| Automated design critique scores well below human critique, and model judges are lenient until calibrated | Duan et al., UICrit (2024); Anthropic (2026) | A-06 "Noticed" goes to the person |
| More revision rounds can lower quality | Si et al., Design2Code (2025) | 06 "what not to build" |
| How often an agent checked its own screenshot didn't predict quality | Braintrust's comparison of two design MCP servers (2026, 67 designs) | 06 |
| A picture can match exactly while the document is no longer editable | the study's own test | A-06 "still editable" |
| On a second request, the commonest silent failure is editing something else while the old result still opens | the study's OpenDesign chapter | A-06 "the target was changed" |
| A renderer's failure can produce a valid, blank picture that gets scored | the study, on Design2Code's tooling | 06 |
| Removing text can improve layout scores | Guo et al., VFLM (2026) | 06 "text not asked about is unchanged" |
| Models find it hard to ask good questions; designers preferred assistants that asked | Li et al., Sketch2Code (2025) | A-17 |
| Several agents help work that splits and hurt work that is sequential | Kim et al. (2025) | 06: one writer per screen |
| AI help raises individual quality and makes results more alike | Doshi & Hauser (2024) | A-18: differ by brief |
| Sampling pays when something can choose among the samples | Brown et al. (2024) | A-18: the person chooses |
| The share of shown suggestions accepted tracks how productive people feel | Ziegler et al. (2022) | A-15, README measures |
| Of 48 logged requests in this project, a third were restyles, a fifth new designs, none multi-screen | the earlier research, one person over two days | priorities; A-20 last |

The 48 requests are one person's activity over two days. They help choose fixtures and
prioritize restyling. They cannot establish general demand or rule out multi-screen workflows.

## 5. Runtime comparison and gaps

The [handoff review](../notes/2026-12-12-design-handoff-review.md) recommended independent
runtime discovery and per-request selection. Its single-provider startup observation predates
the [current implementation](../notes/2026-12-12-astra-progress.md#2-runtime-selection-and-continuity).
Use the following evidence when designing A-04, A-06 and A-13.

| Evidence | What it establishes | What remains open |
|---|---|---|
| [Space comparison](../notes/2026-12-12-astra-progress.md#comparison-with-space-and-provider-boundaries) | Discovery and default selection can be separate from adapter execution. The server pins the runtime and approvals to a run. | Which controls users need to understand effective model, scope and cost |
| [Installed-client checks](../../scripts/test-installed-agents.mjs) | Installed Codex and Claude Code clients exercised local discovery, canvas access and permission paths with simulated replies. | Live sign-in, billing, integrations, delegation and native parity |
| [Checkout and recovery fixtures](../notes/2026-12-12-astra-progress.md#verification-record) | Scripted switching, review, Undo and restart can preserve editable results and recorded decisions. | Real task quality, interaction cost and repeated use under service interruption |

### Validation with real work

Use a disposable copy of a designer's checkout flow. Compare each runtime in its native client
and in the editor with the same model, project instructions, design, scope and budget.
Counterbalance the order. Record time to the first useful result, avoidable questions,
reported usage, context sent, manual corrections and final editable bindings.

Start in Codex, select Claude Code for the next request and interrupt that service. Verify
the original receipt, unsent prompt and attachments, then reopen during review and undo
an accepted change. Repeat in reverse. Check that retry never forwards work without an
explicit choice. Ask designers to compare anonymized outcomes and edit a component afterward.
Record missing coverage and failures alongside successful trials.

### Other gaps

- Sketch, Affinity, Rive, Notion's editor, Arc and Things were not read.
- Material Design's current guidance could not be read.
- No research was found on several agents working on one visual design, or a validated scale for
  design quality.
- Several product names have changed this year (Cursor's documentation now lives under another
  name; Windsurf's under Devin's). Patterns are attributed to the product as documented on the
  day, and the names may date quickly.

## 6. Reading

The primary texts read for this revision, and what each contributed, are listed below.

### Interaction design

| Text | What was read | What it contributed |
|---|---|---|
| Hutchins, Hollan & Norman, "Direct Manipulation Interfaces" (1985) | whole (a course-hosted scan) | The two gulfs: commands must match what the person means, and output must be in the terms of their goal. Language and direct manipulation each have real strengths, and output must be something the next input can point at. Behind "Words or hands?" in the README, and the rule that a run's summary speaks in the terms of the request |
| Shneiderman, "Direct Manipulation: A Step Beyond Programming Languages" (1983), and his Eight Golden Rules | whole | Rapid, incremental, reversible actions with visible effect; an inverse for every operation; reversal in units of an action or a whole group; a failed action leaves things unchanged. He names generating "multiple alternatives rapidly" as the pleasure of design tools, and warns that people find machine praise "an annoyance and a deception" |
| Nielsen, "10 Usability Heuristics" | whole | No action with consequences without informing the person; a clearly marked way out |
| Tognazzini, "First Principles of Interaction Design" | every principle | "Not supporting undo" forces confirmation dialogs; hiding complexity increases it; never change what a habitual action means; show the reach of a revert; status must be accurate; acknowledge within 50 ms; never lose work; test habitual tools over weeks. Behind "No hidden modes", "Undo before confirm" and the testing rule |
| Victor, "Magic Ink" and "Learnable Programming" | in part | Ask only when context can't answer; let the person correct a concrete attempt instead of constructing one; show effects at once, not after "OK"; show comparisons, not just data. He limits this to information software and says manipulation software needs interaction. Behind principle 10 and the previews in E-07 |
| Norman, "Human Error? No, Bad Design", "Signifiers, not affordances", "Error Messages Are Evil" | whole | Mode errors come from modes signalled too subtly; a system should say what it needs before the work is done, and never throw the work away |
| Rams, ten principles | whole | Unobtrusive, to leave room for the person's own expression; honest, never claiming more than is true |
| Graham, "Taste for Makers" | whole | Good design is redesign; a medium that makes change easy; "it's easier to see ugliness than to imagine beauty", which is the case for showing directions |
| Singer, "Shape Up" | chapters 2, 3, 4 and 14, in part | Detail too early commits to the wrong things; describe a flow in words before drawing it; fix the appetite and vary the scope. Behind sketch directions and the flow-in-words plan |
| Freiberg, "Invisible Details of Interaction Design" | whole | Destructive gestures take effect on release; no motion on high-frequency keyboard actions; interruptible motion |
| Saarinen, "Why is quality so rare?" | whole | Nothing half-finished is shipped |
| Ink & Switch, "Upwelling" | nearly whole | A draft is a named unit of review; a draft shows exactly what merging it now would give; incoming changes don't move text under the writer; deletions shown quietly so the text stays readable; writers don't want drafts watched. It argues against choosing change by change, which this spec keeps as the second path, not the first |
| Ink & Switch, "Local-first software", "Malleable software" | selected sections | Never a spinner for one's own work; small changes shouldn't need an AI |
| Dow et al., "Parallel Prototyping Leads to Better Design Results…" (2010) | abstract, introduction, results | 33 people making adverts. Those who made alternatives side by side before feedback got more clicks (445 against 398 per million), longer visits (31 s against 13 s), higher expert ratings, more varied work, and a larger gain in confidence than those who made one at a time. The strongest evidence for A-18 |
| Tohidi, Buxton, Baecker & Sellen, "User Sketches" (2006) | in part | A design seen alone is rated higher than the same design seen among alternatives. One result invites approval; several invite judgement |

**Where these disagree, and the side taken:**
- *Show less* (Rams, Nielsen) against *nothing may be hidden* (Tognazzini). For a tool used all
  day: simplify by removing, never by hiding.
- *Confirm* (Nielsen allows it) against *undo* (Tognazzini). Undo.
- *Change by change* against *the whole draft* (Upwelling). The whole run first; parts when needed.
- *Rough* (Shape Up, Buxton) against *never half-finished* (Saarinen). Rough while exploring,
  finished when accepted.
- *Measure* (Tognazzini) against *judge* (Graham, Saarinen). Measure speed; judge taste.

**Not obtained:** Tesler's own account of modeless editing and Raskin's own writing on modes
(neither is freely available; a secondary summary of Raskin was read and is not relied on);
Buxton's book; the unread parts noted above.

### People working with AI

| Text | What was read | What it found | Used in |
|---|---|---|---|
| Horvitz, "Principles of Mixed-Initiative User Interfaces" (1999) | whole | Twelve principles. Whether to act, ask or do nothing depends on how sure the system is and what a wrong action costs, and that cost rises with how deep the person is in something else. When unsure, do less and do it right. Asking has its own cost | A-17 "When unsure, it does less", timing |
| Amershi et al., "Guidelines for Human-AI Interaction" (2019) | guidelines, method, results | Eighteen guidelines tested by 49 practitioners on 20 products. The most often broken: say how well the system can do what it does, say why it did what it did, give global controls | A-06 receipt, A-13 |
| Weisz et al., "Design Principles for Generative AI Applications" (2024) | principles in full | Draw attention to what differs between outputs; let people edit generated output; use friction only at key decisions | A-18, A-07 |
| Masson et al., "DirectGPT" (2024) | study and results | 12 people editing text, code and vector images. Pointing at the thing instead of describing it: 56 s against 1 min 57 s per task, prompts about 72% shorter, time-outs in 8% of trials against 35%. In chat, checking that nothing else changed was "basically impossible". Small lab study | A-08, A-02 scope, A-06 "Touched" |
| Vasconcelos et al., "Explanations Can Reduce Overreliance on AI Systems During Decision-Making" (2023) | studies 1–2, implications | Five studies, 731 people. An explanation reduces blind acceptance only when it makes checking cheaper than doing the task. A written one that costs as much to read as the task did no better than none | A-07 "No essays" |
| Buçinca et al., "To Trust or to Think" (2021) | conditions, results | 199 people. Forcing a pause before accepting reduced over-reliance, and the designs that reduced it most were liked least and helped mainly people who enjoy effortful thinking | hold-to-accept for deletions only |
| Tankelevitch et al., "The Metacognitive Demands and Opportunities of Generative AI" (2024) | selected sections | Long output discourages checking; fluent, fast output is judged more correct | A-07 parts, ordering |
| Wadinambiarachchi et al., "The Effects of Generative AI on Design Fixation and Divergent Thinking" (2024) | method, results | 60 people sketching. Those given AI images fixated more on the example and produced no more, and no more original, ideas. Their prompts repeated the brief's words, so the images resembled the example in 44% of cases | A-18: briefs that aren't the request's words; "Yours first" |
| Suh et al., "Luminate" (2024) | study, limitations | 14 writers. Forty alternatives at once overwhelmed; people wanted fewer first and more on request | A-18: three, then more |
| Doshi & Hauser (2024) | the preprint, not the published version | 293 writers. AI ideas raised ratings, mostly for the less creative, and made stories more alike; readers credited the writer with less ownership | A-18, E-08 "Made by" |
| Barke et al., "Grounded Copilot" (2023) | findings, recommendations | 20 programmers. People are either going fast (they know what they want; long suggestions are waved away) or exploring (they open several options, and then can't tell them apart) | the four sizes of request; "what differs is said" |
| Mozannar et al., "Reading Between the Lines" (2024) | study, results | 21 programmers. Checking suggestions was the largest single use of time, 22%. Accepting now and checking later comes due | README measures |
| Ziegler et al. (2022) | the workshop version | Acceptance rate predicts how productive people feel, weakly, and nothing about correctness | README measures |
| METR, randomised trial with experienced developers (2025) | abstract, factors | 16 developers, 246 tasks. 19% slower with AI while believing they were 20% faster | why the measures are timed, not asked |
| Duan et al., "UICrit" (2024) | dataset, validation | Without examples, 13% of a model's design critiques were judged valid; with examples it improved and stayed below designers | A-06 "Noticed" is advice, and is dropped when unused |
| Li et al., "Sketch2Code" (2025) | results, interviews | 7 of 8 designers preferred an assistant that asks. Questions written by models made results slightly worse; ones written by experts, about the style and layout of the main parts, helped | A-17: few questions, about the main parts, skippable |
| Chen et al., "The GenUI Study" (2025) | abstract, gaps | 37 professionals over a week. Keeping to the design system "could be the major roadblock" to using generated UI beyond concepts | priority 4; A-06 "Not from the system" |
| Mozannar et al., "Magentic-UI" (2025) | mechanisms, evaluations | An editable plan before acting raised task completion from 30% to 52% with a simulated user; real users' main complaint was waiting | A-17, 04 |
| Dhanorkar et al. (2026), Wu et al. (2026) | parts | Developers skim; plans stand in for the work; 61% of careful reviewers still approve some actions unread | A-17 "where the result departs from the plan"; avoid duplicate approvals |
| Nielsen; Wattenberger; Appleton; Litt; Google's People + AI Guidebook (a 2023 copy); Apple's guidelines on generative AI | essays, mostly whole | Text boxes don't show what is possible; keep a working surface, not only a conversation; partial explanations; no numeric confidence; several meaningfully different results; say what is actually happening | throughout 03 |

**What these say not to build**, all now excluded in 03 or 06: a chat that regenerates the whole
design; a reason written under every change; confidence percentages; "accept all" as the main
button; a prompt to approve every step; dozens of variants; proposals that appear while someone is
mid-edit; an interface that rearranges itself.

**Not found:** any controlled study of designers using AI inside a canvas editor with staged
review, or of AI alternatives side by side in interface design. The nearest are a diary study,
interviews from 2023, and the 2010 experiment on parallel prototypes, which had no AI. vanGogh's
own measures will be the first evidence for its central idea.

The full reports, with every source and what was and wasn't verified, and the downloaded texts,
are in `research/ux-research-2026-12-11/`.
