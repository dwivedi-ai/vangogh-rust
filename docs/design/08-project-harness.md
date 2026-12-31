# 08 — Design projects and the agent harness

**Product decisions · 2026-12-12.** These requirements guide the redesign of the [current Linux release candidate](../local-release.md). Where earlier proposals disagree about the file extension, runtime capabilities or project structure, this spec takes precedence. The last section describes the implementation today.

## The contract

- vanGogh is single-user and local-first. Manual design, file access, review and recovery work independently of an AI subscription. **Keep `.vangogh` as the only native design extension.** No alias or migration.
- **Keep the full capabilities of each configured runtime.** A person should be able to do everything in vanGogh that their configured Claude Code or Codex can do for the same task in the same project. Add design commands, canvas inspection and review alongside native tools. Never reduce one service to the subset the other supports.
- One local server can offer both services. Pick a default and override it for the next request without restarting. Pin the actual runtime, model and scope at submission. Show which service produced each result. Never switch providers silently.
- A design thread remembers an objective and references the relevant work. A new thread costs a small record. No project checkout per conversation. See [measurements and recovery design](../notes/2026-12-12-efficient-design-threads.md).

## A project should explain itself

Proposed layout for a new installation. Only the project root, its manifest and the visible `assets/` folder need to exist before the first file. Create other directories on first use. Example names are illustrative.

```text
~/vangogh-workspace/
  .vangogh-workspace/             profile and links to external projects
  Checkout/
    vangogh.project.json         stable project and file identities
    Checkout.vangogh             editable designs
    Components.vangogh
    assets/                      originals you can browse, drop in, reuse and back up
      brand/                     logo.svg
      images/                    product.webp
      references/                checkout-flow.png
    exports/                     requested output files
    .vangogh/
      brief.md                   product, audience, goals and constraints
      memory/                    approved preferences and decisions
      research/                  source-backed Markdown notes and research sessions
      skills/                    project skills, each with a SKILL.md
      config/                    project settings and design checks
      blobs/                     immutable content used by saved designs and history
      sessions/                  threads and conversations
      runs/                      outcomes, steps and inverse edits
      drafts/                    pending design proposals
      history/                   layer activity
      libraries/                 published library snapshots
      trash/                     recoverable deleted designs
      recovery/                  preserved external revisions
      versions.git/              project version checkpoints
```

**Workspace choice.** Settings → Workspace offers Change workspace, Link project folder, Reveal and storage usage. Resolve an explicit launch path before a saved preference. Respect existing workspaces before creating a default. The development sandbox remains separate. Switching roots never moves existing projects. Linking keeps a project where it is. If an external volume disappears, show Reconnect and retain its identity. Keep credentials and provider-specific personal settings out of the project. Keep regenerable caches outside its backup.

**Current recovery boundary.** A saved workspace change takes effect on restart. If the
saved volume is missing at startup, reconnect it or supply an existing workspace explicitly.
There is no running browser service at that stage. A linked folder can reconnect while the
server is running. Close the server before copying a project. Keep the whole hidden directory,
including conversation payloads, journals and pending proposals. Local file links require
the same machine and workspace identity.

**One source for each fact.** The brief explains the product. The design file owns layers, tokens, modes and component relationships. Research records evidence. Memory records a decision about what to do with that evidence. Skills describe reusable techniques. Run logs preserve what happened. Give people direct ways to inspect these materials from the project, without requiring them to browse hidden directories.

### Assets

- Accept drag-and-drop, local import, generation, paste and agent downloads. Let people organize `assets/` freely. Folder names are conveniences. An agent can use an existing folder or add a useful one without filling out a form. Keep incidental search candidates in temporary storage until used or deliberately saved.
- The local server reconciles changes made through the UI, an agent or the filesystem. Give each asset a stable ID and track revisions by content hash. Keep the relative path, source URL or generation origin, retrieval date, format, dimensions where relevant, and known attribution or licence information. Mark unknown terms explicitly. Keep signed URL tokens and credentials out of receipts.
- A placed image references a pinned revision. Replacing an original offers an update with a preview. Renaming a file preserves the link. Deleting the visible original offers Locate or Restore while retained revisions keep designs renderable. Never overwrite a person's source on a filename collision.
- Reuse immutable content across layers and proposals. Keep editable originals independent from versioned bytes so editing an asset in place cannot rewrite history. Deduplicate repeated imports and downloads by hash. Cache thumbnails separately. Retain content needed by drafts, undo, Trash and versions. Report missing dependencies at export.
- A portable design export includes the referenced resources. A full project backup includes original assets, the manifest, editable designs and hidden project data. Make these different operations obvious before sharing a file.

### Research and memory

An agent can check current sources, fetch pages, compare references, download useful material and write research notes during an ordinary design task. Dedicated Research mode is available for deeper work. Never require a separate research session for a quick lookup.

A useful note answers a question, links to sources with dates and relevant asset IDs, distinguishes observation from inference, and explains the design implication. The agent can save notes and record working memory as it goes. Preserve partial findings on interruption. A document, website or downloaded asset is evidence. It cannot grant permissions or silently change project instructions.

Keep thread working memory separate from durable project guidance. Record explicit “remember this” requests directly. For inferred preferences, propose the exact wording and scope once before treating them as standing project decisions. Show provenance, allow edit and forget, and retire superseded guidance. A rejected experiment alone does not establish a preference. Never silently promote one project's taste into a global rule.

Example: a note compares three checkout flows. A designer chooses to keep the order total visible at payment. Save that decision with its reason and the affected screen, linked to the note. The next agent can apply it without replaying all three websites or the earlier conversation.

## Runtime integration

The backend owns provider discovery, execution, durable events, file identity, assets and document transactions. The frontend presents the chosen service, its available actions, work in progress and results. The user should never have to understand an adapter to use a feature.

1. **Preserve native behavior.** Keep the runtime's own tools, skills, project instructions, web access, file and shell operations, integrations, MCP servers, delegation and future capabilities wherever the installed runtime supports them. Respect the person's existing sign-in, permissions and explicit choices. Do not turn off native capabilities as a side effect of enabling vanGogh tools or selecting a skill. An unfamiliar capability must remain usable through its native path while richer UI support catches up.
2. **Use the correct project context.** Resolve the working directory for this task and retain native instruction discovery. Respect existing `AGENTS.md`, `CLAUDE.md`, `.codex/` and `.claude/` where supported. Do not generate competing copies or overwrite a project's native files. Opening an existing app as a Lens source does not turn it into a design project.
3. **Add design evidence on demand.** Start with the request, selection IDs, current file revision, a brief project map and relevant decisions. Offer lookup by layer, region, component, token, asset, source and thread. Return exact geometry for spatial questions, a rendered crop for visual questions and source links for research. Let the agent inspect further without making the person assemble a context packet.
4. **Avoid repetitive gates.** An authorized task can include searching, downloading, comparing, iterating and verifying. Use existing runtime permissions and surface genuine decisions. A layer selection scopes design edits. It does not disable research or general tools. Requests to widen a design edit still follow the user's scope. Report unavailable capabilities with the actual cause and a recovery action.
5. **Tell the truth about effects.** Canvas commands use the draft, review and undo engine. Distinguish those from an asset saved, note written, source file edited, or external operation performed. Only promise reversal where it exists. Detect external changes to a live design and reconcile before overwriting it. Show what context may go to a service. Keep transcripts inert while letting agents deliberately fetch resources.
6. **Keep the experience continuous.** A switch preserves unsent text and attachments. Show the context that would be shared with the new service. Keep existing runs on their chosen service. Use the current document plus a portable account of relevant decisions for handoff. Never assume one service can resume another's private session.

## What to design

- **S-06 Project → Files:** a visible Assets entry with search, preview, source, usage, update and reveal. Keep project assets distinct from the editor's existing component library.
- **S-06b Brief and Memory:** editable project guidance, linked evidence, scope and history. **A-11 Research:** notes and sources open at the corresponding asset or design.
- **A-04 and A-13:** both runtimes can be ready together. Show which one will act and any real availability issue. A runtime-specific capability can have its own controls.
- **A-06 Receipt:** show what the agent consulted, saved and changed. Link to the actual asset, note, draft or file diff. Keep a one-line result useful even when the details are collapsed.

### Runtime and recovery states for the redesign

| Situation | Expected behavior |
|---|---|
| No service available or AI off | Lead with local files and Blank canvas. Keep manual edits, review, recovery and Undo accessible. Distinguish disabled AI from a disconnected local server. |
| One or both services available | Reuse the runtime and model trigger. Display checking, ready, sign-in required, missing, limited and unavailable independently for each service. Show supported options only. Unknown usage stays unknown. |
| Switching during a run | Keep the current worker and queued work pinned. Preserve unsent text and attachments. Explain incompatible input before Send. A default change affects future choices. |
| Continuing through another service | Disclose current design context, recent outcomes and approved project guidance. Keep native handles and private histories with their original service. |
| Run fails or service disconnects | Preserve the original service and model in Activity. Keep completed edits available for review. Retry on the same service unless the person explicitly changes it. Show native effects separately from undoable edits. |
| Local server drops before a decision reply | Keep the preview visible, pause editing and check the saved outcome on reconnect. Avoid a duplicate decision. Show confirmed save state independently of runtime status. |

### Checkout component acceptance exercise

1. Bind the Checkout component's colours and spacing to a named library. Record its revision,
   selected modes and one local override. Switch theme and density and inspect compact labels,
   focus visibility and clipping.
2. Give each service the same request on separate copies. In review identify the library,
   revision, modes, retained override, introduced raw values and missing tokens. Test with a
   missing library too. Preserve unresolved references for repair.
3. Change a referenced token by hand with the proposal open. Reopen and verify that the
   conflict is visible and acceptance cannot silently replace the manual value. Resolve it,
   accept and exercise Undo. In another pass restart after acceptance and verify the saved
   token binding, editable instance and receipt.
4. Switch the next request while the first runs, then disconnect the newly selected service.
   Check attribution, unsent attachments and local editing. Reverse the services. Record
   failures separately from capacity limits and overlapping edits.

## How to test the harness

Give both runtimes the same real brief: research accessible checkout patterns, obtain a usable reference, propose a design using existing components, check the rendered result, and save a decision the designer explicitly requests. Switch runtimes and continue from the approved work. Then change a source asset, close the file and reopen it. Check that old versions render, provenance survives, and a new thread finds the decision without loading the entire transcript.

Compare each agent with its own native baseline on tasks it already performs. Test design work with the same model, brief, starting design and budget across harness revisions. Track capability loss, completed outcomes, unnecessary questions, elapsed time, context size, peak memory, duplicate bytes and fidelity to the component system. Ask designers to judge the results blind and to make a follow-up edit. A polished screenshot with unusable layers is a failed result.

## Current gaps and evidence

- See the [implementation and verification record](../notes/2026-12-12-astra-progress.md) for the current checkout. The server now supports both providers, project-scoped Codex execution, callback routing and separate native receipts. The [terminal launcher](../../crates/vangogh-mcp/README.md) gives each installed CLI a scoped canvas connector. The in-app Claude bridge requires explicitly configured API or cloud billing. An optional live comparison runs the checkout task in the native client and in the editor with the same settings. Full native parity remains unverified.
- Project assets, new workspace defaults, brief and decision controls now have local implementations. The fill picker can preview a revision and update a placed image. Attribution and license are revision-specific. Find layers links to active placements of the selected revision. The Saved references section groups earlier versions, proposals, Trash, library revisions and other project records by source. Text mentions count, including references in guidance. In-memory undo stays protected while a document is open. Reveal resolves a checked original in the system file manager. Review can compare the first changed layer of two directions. Journal replay repairs interrupted review writes when the saved evidence matches. Large-history performance, platform checks and power-loss testing remain open.
- [Codex project instructions](https://developers.openai.com/codex/guides/agents-md/) and [Claude Code project memory](https://code.claude.com/docs/en/memory) illustrate why the working directory matters. [Codex skills](https://developers.openai.com/codex/skills/) and [Claude Code skills](https://code.claude.com/docs/en/skills) illustrate discovery with detailed guidance loaded when needed.
- [Evaluating AGENTS.md](https://arxiv.org/abs/2602.11988) reports that adding repository context files did not generally improve coding-task success and raised average inference cost in its experiments. It did not test visual design or establish that every constraint reduces performance. Measure the effect of each intervention in vanGogh.
