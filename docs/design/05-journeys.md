# 05 — Journeys

These journeys define redesign acceptance tests. See [06 System](06-system.md) for implementation status.
Each journey below is a task from start to finish: the steps, the screens it passes through, what
it must feel like, and where it breaks today. A design covers a journey when every step is designed
and the hand-over between screens is too.

Each step that crosses to another screen keeps the person's place: what was selected, what was
typed, where the canvas was.

---

## J-1 First ten minutes

**Who:** someone who has just started vanGogh for the first time.

| Step | Screen | Must be true |
|---|---|---|
| 1. Opens vanGogh | S-00, S-01 | In a usable place at once. No tour, no questions |
| 2. Picks a way to start | S-01 | Every way ends in an open file. With AI off, start from a blank canvas or open existing work. Label any sample proposal as a fixture |
| 3. Sees the editor | E-01… | It reads as a design tool they already know. Nothing new is explained yet |
| 4. Asks for a first change | A-08 | The prompt is at the selection. The scope and the route are visible before sending |
| 5. Watches it | A-19 | Something visible within a second, and the result grows on the canvas |
| 6. Reviews it | A-07 | The first time only, one line says what Accept and Reject do, and that it can be undone |
| 7. Accepts, then undoes | A-07, 00 | ⌘Z brings back the state before. This is the moment trust starts |

**Measure:** time from first launch to first accepted change.
**Breaks today:** an empty Home with four equal buttons; no sample; the AI's state is only in Settings.

---

## J-2 A quick edit

**Who:** a designer mid-work who wants one thing changed. The most common request.

| Step | Screen | Must be true |
|---|---|---|
| 1. Selects a layer, presses ⌘↵ | A-08 | The prompt opens at the selection, without the panel opening or anything else moving |
| 2. Types "same orange as Explore" and sends | A-02 | Acknowledged at once: the target marked, the route "Quick edit" |
| 3. Keeps working | A-19 | Nothing is blocked |
| 4. The preview appears at the selection | A-07 | Before and after are one key apart |
| 5. Focus Accept and press Enter | A-07 | Accepted. One undo step. The session has a record, but the panel never had to open |
| 6. "Apply to the other 3 screens" appears | A-16 | One click, instant, exact. No second run |

**Measure:** time from ⌘↵ to accepted; requests per accepted result.
**Breaks today:** every AI entry point forces the left panel open and clears the composer; a
follow-up is refused while a run works; the same change on other screens needs a new run each.

---

## J-3 Making a screen

| Step | Screen | Must be true |
|---|---|---|
| 1. Asks for a new screen, with a reference attached | A-02 | "Uses: Acme UI" is visible. The reference chip says what to take from it |
| 2. A short request for something large | A-17 | One question card at most, with visual answers, and Skip |
| 3. Watches it build | A-19, A-05 | An intent line first, then the screen growing. Never a gap of several seconds with nothing changing |
| 4. Sees it going wrong and says so | A-02, A-19 | The message steers the run. It doesn't restart, and nothing made so far is lost |
| 5. Deletes one element they don't want | A-19 | Gone at once; not made again |
| 6. Reviews | A-06, A-07 | The card says what it used from the system, what it couldn't bind, and what the check found |
| 7. Fixes two findings before accepting | A-06 | Each fix joins the suggestion |
| 8. Accepts | A-07 | One undo step. A version entry exists |

**Breaks today:** nothing shows until a tool finishes; thinking looks frozen; messages during a
run are refused; fixes are only offered after accepting.

---

## J-4 Finding a look

**Who:** a designer who knows it isn't right but can't say what would be.

| Step | Screen | Must be true |
|---|---|---|
| 1. "Make this calmer", then "Try 3 directions" | A-02, A-18 | The route line says what it will use before sending |
| 2. Reads three one-line briefs, changes one | A-18 | The briefs really differ, and editing one is typing |
| 3. Watches the tray fill | A-18 | The original is always the first tile |
| 4. Clicks through them | A-18, E-10 | Each is shown in place at full size. Switching is instant |
| 5. Takes the header from one and the spacing from another | A-18 | By pointing at the parts |
| 6. Refines: "less colour" | A-18 | Applies to what is kept |
| 7. Reviews and accepts | A-07 | From here it is an ordinary suggestion |

**Measure:** share of directions kept; requests per accepted result, against the same without directions.
**Current baseline.** Two suggestions can run in sequence with distinct previews. Combining selected parts across three proposals is a target.

---

## J-5 Reviewing a large change

| Step | Screen | Must be true |
|---|---|---|
| 1. Sees "3 to review" | A-01, S-03, S-14 | The same count everywhere, and one click to the review |
| 2. Before / After on the canvas | A-07 | One key, instant |
| 3. Reads the card | A-06 | What changed, what it used, what was checked, anything refused or noticed |
| 4. Walks the changes by keyboard | A-07 | Tab and Shift+Tab move focus. Activate Accept or Reject explicitly |
| 5. Meets a conflict with their own later edit | A-07 | Theirs is kept unless they say otherwise |
| 6. Meets a deletion | A-07 | Use A-07 confirmation for gated deletions, including bulk decisions and shortcuts |
| 7. Accepts 9 of 12 | A-07 | The button said "Accept 9". The remaining three stay pending until resolved. Undo decision cancels an unsent choice |
| 8. Next day, changes their mind | A-06, E-20 | Undo run checks the saved inverse and refuses to erase newer manual work |

**Current baseline.** Review can skip conflicting properties. Test a manual green fill against suggested blue and accept unrelated padding. The unified deletion confirmation in A-07 remains a target.

---

## J-6 Coming back to work that happened without you

| Step | Screen | Must be true |
|---|---|---|
| 1. Starts a long run and switches away | A-19 | The run doesn't need the window |
| 2. Is told when it needs them | S-14 | A notification for finished, failed, or asking. Not for progress |
| 3. Opens vanGogh | S-03 | "Needs you" lists it first |
| 4. One click | A-07 or A-17 | Lands on the exact run, in the exact file, ready to review or answer |
| 5. An outside agent also worked | A-12 | Shown as an outside agent, by name, with the same review |

**Breaks today:** no notifications; outside agents look like the in-app AI.

---

## J-7 When it goes wrong

| What happened | Screen | Must be true |
|---|---|---|
| The provider stopped answering | A-06 | Plain words, what was kept, Retry. The raw error is one click away |
| The usage limit was reached | A-02, A-06, A-14 | Show a reset time only when reported. Identify retained work |
| The run changed the wrong thing | A-06 | "Didn't change what was asked" is shown by vanGogh, not discovered by the person |
| The run tried to leave its scope | A-05 | Shown as refused. Nothing outside changed |
| The server went away | S-00 | Pause editing. Keep the preview visible and reconcile unconfirmed decisions before enabling Retry |
| The AI is off | A-02, A-13 | Why, and the one thing to do |
| The person stopped it | A-06 | Show retained staged design edits, or say none survived. List any completed native actions |
| A run looped | A-14 | It stopped itself and says so |

**Rule.** Preserve unsent text and attachments. Check the last known outcome before retrying. Explain any operation that cannot resume safely.

---

## J-8 From an app's code to a design and back

| Step | Screen | Must be true |
|---|---|---|
| 1. Points vanGogh at a codebase | S-10d | It says exactly what will run before it runs |
| 2. Watches the capture | S-10d | Progress by screen, and Cancel |
| 3. Reads the summary | S-10d | What became what, and what couldn't be captured |
| 4. Comments on several screens | E-14 | Marks, areas and notes |
| 5. Sends the comments to the AI | E-14, A-09 | One request; each comment gets its part of the result |
| 6. Checks it in the running app | A-09 | Inspect changed source files and available rollback. Design Undo cannot reverse source edits |
| 7. The code changes later | S-10d | The file says so, and shows what a new capture would change |

---

## J-9 Staying on the system

| Step | Screen | Must be true |
|---|---|---|
| 1. Sets what the project designs from | S-06b | Libraries in order, guidelines, a brief, references |
| 2. Every request shows it | A-02 | "Uses: …" on the composer |
| 3. Every result proves it | A-06 | What it used; what it typed by hand, with Bind |
| 4. The check finds drift | E-15 | With a preview, other values, and Keep as is for what is intended |
| 5. The same fix elsewhere | A-16 | One click, no AI |
| 6. The AI proposes a rule it noticed | S-06b | Accepted, edited or declined by a person |

---

## J-10 Handing over to build

| Step | Screen | Must be true |
|---|---|---|
| 1. Marks screens ready | E-08, S-09 | Visible on the canvas and in Screens |
| 2. A developer opens one | E-08 | Sizes, spacing and colours with variable names; code as a starting point |
| 3. Their coding agent reads it | A-12, E-08 | Through vanGogh, by link, seeing the same screen |
| 4. The design changes after | E-08 | "Changed since ready", with a comparison |

---

## J-11 Finding anything

A person who knows what they want and not where it is: a file, a layer, a command, a setting, a
past run.

- ⌘K from anywhere, the editor included (S-11).
- One box finds all of them, and says which kind each result is.
- A command that can't run now is found anyway, with its reason.
- Ask AI places the query in a composer. Choose a file, check scope and runtime, then explicitly Send. Search alone transmits nothing.
- A past run is found by its prompt in Activity (S-07) and from the palette.


## J-12 First use with AI off

Start the local server with AI off. On Home choose Blank canvas, draw a frame, type a heading and save. Close and reopen the file, then edit in a second local tab. Confirm that missing runtime setup never blocks these actions. Disconnect the server and verify that editing pauses independently of internet and AI status.

## J-13 Switch services during checkout

1. Select Checkout and start a Codex suggestion. While it works, write a follow-up, attach a reference and select Claude for the next request. Confirm the first run keeps its runtime, model and Stop action.
2. Review the portable context before Send. Include the decision to keep the total visible, its supporting note and the selected design. Exclude private handles, credentials and raw tool history. Flag incompatible attachments without dropping them.
3. Disconnect Claude. Keep the prompt intact. Review the Codex result and undo it locally. Restore Claude and explicitly Send. Repeat with the runtimes reversed and with neither available.

## J-14 A service fails after a write

Use a disposable project. Save a reference, stage a button change, then fail the provider. The run identifies the saved file separately from the partial draft. Reject the suggestion and verify that the asset remains. Retry targets the recorded service. Choosing another service requires a fresh context review. Never replay a download or approval as part of reconnect.

## J-15 Review across tabs and restart

Stage two checkout proposals and change the headline manually. Reload with both waiting. Accept one from the keyboard. Interrupt the connection after sending but before acknowledgement, then reopen both tabs. Verify a single attributed change, no stale preview, the manual headline intact and the other draft still pending. Use Undo run after restart. Repeat with a refused write and verify that the suggestion can still be reviewed.

## J-16 A library goes missing

Bind the checkout button to a named library, override its label, and switch theme and density. Ask each runtime separately for the same change. Disconnect the library while review is open. Show the missing source, version, affected bindings and any fallback values. Keep the override and block unsafe acceptance. Relink, compare modes and recheck dependencies before applying. Change a token by hand and verify it survives partial acceptance, restart and Undo run.
