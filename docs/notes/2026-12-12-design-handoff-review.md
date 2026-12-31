# vanGogh design handoff review · 12 December 2026

I reviewed the nine files in [the screen specification](../design/README.md), inspected a saved copy of the Shared components and App shell pages in `test/t1.vangogh`, and rendered selected frames locally. Frame IDs below refer to that snapshot. Missing examples may exist in other design files. The recommendations below leave the original designs and specifications intact.

## Keep the design direction

Keep the pixel mark, Geist hierarchy, warm primary action, distinct working and review states, and the side-by-side Current and Suggested preview on Home. The most useful feature of that screen is that a returning designer can evaluate a change before opening the file. Preserve the direct paths to Blank canvas, Try a sample, Import code and Open a folder.

## 00 · Foundations

1. **Correct the control edge token.** The Foundations board (`132:1`) labels the strong border 3:1. I calculated relative luminance contrast from the saved opaque sRGB variables. These are token comparisons, not a whole-screen accessibility audit. Apply [WCAG non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) to edges needed to identify a control or state. Decorative separators can stay quiet.

   | Strong border | Canvas | Surface | Raised |
   | --- | ---: | ---: | ---: |
   | Dark current #3B3E55 | 1.88 | 1.77 | 1.62 |
   | Dark candidate #666D89 | 3.85 | 3.62 | 3.32 |
   | Light current #8F8A80 | 3.15 | 3.43 | 2.96 |
   | Light candidate #898479 | 3.42 | 3.72 | 3.21 |

   The existing dark high-contrast mode already clears this test. Check focus at compact density, including the Keep file example, at fractional zoom. The [outside border report](2026-12-12-outside-border-cut-off.md) remains a separate rendering question.
2. **Separate three kinds of status.** The local server can be connected while the internet is down. The file can be saved while Codex needs sign-in. A review can be waiting while another run works. Give connection, save/decision and AI status independent labels. In [00, lines 48–58](../design/00-foundations.md#L48), replace blanket offline queueing with “Local server disconnected. Editing paused.” For a sent request without a reply, show “Checking whether your last change was saved…” until the document is reconciled. Preserve the visible draft and avoid duplicate sends. See [client reconnect logic](../../packages/engine/src/sync.ts#L269).
3. **Define one reusable runtime and model control.** Add it to [00, lines 260–276](../design/00-foundations.md#L260). A compact trigger can read “Codex · Default”. In the popover show each runtime's name, availability and model choices. Cover both ready, one ready, neither installed, sign-in required, checking, temporarily limited, unavailable, and AI off. Test long names at both densities. Hide unsupported controls. Unknown usage must never appear as zero.
4. **Scope Undo to the thing being reversed.** [00, lines 62–90](../design/00-foundations.md#L62) combines editor undo, pending review cancellation, restoring rejected work, reverting an applied run, restoring from Trash and permanent deletion. Give each its own verb and lifetime. State what survives closing a tab or restarting. Make destructive confirmation accessible to keyboard users. A shortcut must pass the same check as a pointer action.
5. **Prove the variants once.** The snapshot has Theme modes Dark, Dark high contrast and Light, plus Default and Compact density. Show a compact, narrow shell with long labels and a keyboard focus path. Check a component across modes before duplicating screens. The saved shell contains 1,914 text layers including repeated instances, with 904 text style references and 16 direct font-size bindings. Audit the recurring 12–14 px labels for density behavior before treating every unbound layer as a defect.

## 01 · App Shell

| Surface | Specific handoff change |
| --- | --- |
| S-00 · `77:144`, `136:1` and light counterparts | Keep one Copy command, `pnpm dev:server`. Remove the three obsolete shortcuts. Today the terminal asks for Claude, Codex or AI off. Show “Reconnected” after recovery. Only show a count of synced edits if the server confirms one. |
| S-01 · `77:172` | Replace the model-only Sonnet example with the shared runtime control. Add a no-AI state that makes Blank canvas prominent. Keep the prompt and attachments intact when switching. Give an empty project a direct New file action. |
| S-02 · Shell/Sidebar | All 30 top-level compositions containing the sidebar use the primary colour on Home, including All files, Starred, Project Settings, Trash and Notifications. Drive selection from the actual route. Set the current project on project pages. Separate the runtime control from Collapse sidebar so each has its own focus target. |
| S-03 · `77:2` | Keep the review preview. Show what takes its place when nothing needs review. Make Recent files the first useful content when AI is off. Distinguish a card link from its selection affordance. |
| S-06 · `265:975` | The rendered Checkout heading shows a missing glyph beside the title. Verify the editor font and use the same edit icon as the description. “Project only” needs to describe web tools separately from what a provider receives. Specify which deletions require approval. Show ordered libraries, active modes and missing dependencies in the Design system tab. |
| S-07 / S-14 | Preserve runtime and model on historical runs, even after switching. For a notification, open the exact file and review. In-app notifications must work if OS permissions are denied. Remove human mention flows for the single-user release. |
| S-10 | Show the existing-build path and commands before running project scripts. Reconfirm changed commands. Put the capture summary before opening the screen, or make it available in the opened file. |
| S-11 · `77:201` | Selecting “Ask AI” should put the query in the composer with runtime, scope and attachments visible. Require Send. A search must never silently transmit local names or text. If no file is open, let the user choose one. |
| S-12 · `77:227` | Keep the specific “Keep file” label and focus it. The spec currently asks for a Cancel button it also forbids. Keep permanent deletion separate from moving to Trash. |
| S-13 | Use Profile for local identity. AI settings should show both runtime connections, each with its own diagnostics, version, sign-in state, models and usage if available. Changing the default only affects future requests. |

I found no separately labelled S-10 or S-13 frames on the saved shell page. Check for them elsewhere before creating anything. Project Settings and global Settings solve different jobs.

## Runtime choice after the new UI

**Today** the [server startup](../../crates/vangogh-server/src/main.rs#L63) selects one provider for the process. **Target** one local server can make Claude Code and Codex available together. The user chooses one for each request. This does not require two agents writing the same screen.

XO Space separates [runtime discovery and default resolution](https://github.com/quirq-ai/xo-space/blob/main/services/cowork_agent/registry/agent_registry.py) from [adapter capabilities](https://github.com/quirq-ai/xo-space/blob/main/services/cowork_agent/adapters/loader.py). Its [developer guide](https://github.com/quirq-ai/xo-space/blob/main/DEVELOPING.md) describes the distinction between a default and an explicitly targeted capability. Adopt those boundaries in Rust. A small registry of two adapters is sufficient for vanGogh.

- **Backend** discovers each CLI independently, reports capabilities, validates model and request compatibility, and owns credentials, execution, cancellation, usage and provider errors. Project permissions, editing commands and review rules stay common.
- **Frontend** renders available choices, remembers the preferred runtime and each runtime's last model, and shows the effective choice before sending. Keep the session choice stable when the global default changes. Keep AI off available.
- **At send** record runtime, model, scope, references and applicable design-system versions. A running or queued request retains that choice. Switching services should preserve a draft prompt and flag unsupported inputs. Disclose which prior context will be shared before continuing a conversation through a different service.
- **At failure** keep completed work available for review. Retry on the original service or explicitly choose another. Never silently forward a prompt to another provider. Show only limits and reset times actually reported by that service. Keep vanGogh run budgets distinct.
- **Acceptance exercise** start a Codex run, switch the next request to Claude, let the first finish, then disconnect Claude. Verify that the Codex result is labelled correctly, Claude's unsent prompt survives, and local editing, review and Undo still work. Repeat with the roles reversed.

## Remaining specification changes

| Document | Resolve before implementation |
| --- | --- |
| [README](../design/README.md#L154) | Record single-user scope as decided. Local links reopen work on the same machine. Keep local attribution and multiple tabs. Retire stale Share and light-theme assumptions. The snapshot already includes light designs. Separate design completion from shipped features. |
| [02 Editor](../design/02-editor.md#L655) | Remove shared-user filters and permission language. Align page and thread deletion with Foundations. Resolve Prototype as either deferred or actionable. Give unconfirmed changes, concurrent local tabs and recovered drafts explicit states. |
| [03 AI](../design/03-ai.md#L25) | Replace “Nothing leaves” with a clear distinction between local file storage, provider context, web tools and external agents. Distinguish staged design changes from edits to source files. Reconcile A-04, A-06, A-07 and A-13 with runtime choice. Never widen scope on Skip. Use one destructive decision rule across keyboard, pointer, bulk acceptance and automatic apply. |
| [04 Build notes](../design/04-build-notes.md#L134) | Separate a measured baseline from a target. Measure feedback, intentional Undo grace time and server acknowledgement separately. Replace the archived benchmark path. Include the [large-draft replay](2026-12-12-accept-all-fails-and-flickers.md) with refusal, retry, reload and visual stability checks. |
| [05 Journeys](../design/05-journeys.md#L95) | J-5 uses Tab to navigate while A-07 assigns it acceptance. Prefer explicit Accept and stable keyboard navigation. Add no-AI first use, runtime switch, service failure, restart during review, and missing-library journeys. |
| [06 System](../design/06-system.md#L17) | Separate current behavior from proposed guarantees. Define Stop versus discard, how conflicts preserve manual work, what survives restart, and how the shell gets status without an open editor. Keep provider capacity separate from whether two changes overlap. |
| [07 Evidence](../design/07-evidence.md#L206) | Retain the source caveats. Remove the stale live-presence question. Record the runtime comparison and validate switching and recovery with real tasks. The 48-request sample from one person helps prioritize work, but cannot establish general demand. |

## A design-system quality check

Use one Checkout component to test the entire product. Bind its colours and spacing to a named library, override one property locally, switch theme and density, then ask each runtime separately for the same change. Review should show the source library, version, mode, retained overrides, raw values introduced and any missing tokens. Change a token manually while the draft is open. Verify that an accepted result respects the manual edit, survives a restart and can be reversed. This exercise connects the visual system to the editor's data model and makes quality inspectable.
