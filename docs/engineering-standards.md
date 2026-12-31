# Product decisions and engineering standards

## Product decisions

**Use prescriptive examples.** Specify what to accomplish and how to check it. Leave the method and visual
language open. Write actionable instructions with a context, intent and observable result. Give agents the tools and evidence
to make good choices. Let them choose their own sequence, layout methods, composition and tool granularity.
Avoid fixed numbers, mandatory rituals and reference designs that quietly become everyone's template.
Keep exact values when the person, a binding, a documented requirement or the chosen medium supplies them.

| When | Example instruction for the agent | How to evaluate it |
| --- | --- | --- |
| The brief asks for comparable rows | Align the specified edges. Preserve the requested gaps after text wraps. | Measure final edges and gaps with short and long content. Preserve any intentional indent. |
| The brief leaves typography open | Choose available faces suited to the audience and medium. Make the reading order clear. | Check the rendered faces, glyphs, hierarchy and wrapping at intended sizes. |
| A designer requests a one-off exception | Apply it to the named target and preserve the surrounding system. | Check the target, a sibling, another file and a subsequent session. |
| A blank project needs a direction | Establish a coherent visual language for this brief and use it consistently. | Compare dissimilar briefs. Each should suit its purpose without inheriting another project's palette or layout. |

Teach transferable principles such as hierarchy, grouping, rhythm, legibility and feedback. Choose a
design philosophy for the audience and task. Treat heuristics as starting points. Keep taste in deliberately
scoped preferences and concrete project conventions in components, tokens, styles and approved decisions.
The [earlier redesign learnings](notes/2026-12-15-design-learnings.md) include project-specific prescriptions.
Keep their evidence. Do not turn their button sizes, icon choices, bans or critique schedule into global policy.

## Engineering standards for every change

1. **Understand the existing path.** Read the working tree, contracts, callers and tests. Reproduce the
   failure. Compare viable solutions on correctness, simplicity, compatibility, cost and maintainability.
   Fix the owner of the behavior. Reuse working mechanisms. Avoid prompt patches and speculative frameworks.
2. **Keep the core agent-agnostic.** Follow the [adapter contract](notes/2026-12-15-harness-execution.md#2-add-a-runtime).
   Keep provider-specific code, configuration, models, auth, protocols, replay, lifecycle, UI and tests
   in the respective adapters. The core consumes capabilities. Prove a third runtime works by registration
   and preserve native capabilities, cancellation, continuation and accurate accounting.
3. **Protect the work.** Keep authorization, scope, document integrity, existing files, undo and revision
   checks intact. Handle failure and retry explicitly. Keep changes small and coherent. Remove superseded
   code in the same workstream. Keep unrelated user changes untouched.
4. **Make efficiency part of correctness.** Keep routine reads proportional to the affected scope. Reuse
   existing indexes and versioned evidence. Avoid redundant provider turns, full document scans and
   repeated serialization on the interaction path. Measure CPU, memory, bytes and latency against the
   same workload. Check that a speedup preserves output quality, recovery and responsiveness.
5. **Prove the result.** Start with failing fixtures, add positive and negative controls, then run the
   relevant Rust, browser, MCP and adapter suites. Check real rendered output and important interactions.
   Follow [CI](../.github/workflows/ci.yml) for formatting, crate boundaries, Clippy, generated contracts,
   typechecking and tests. For release work run the production builds and `bash scripts/bundle-size.sh --check`.
6. **Report honestly.** Attach the failing case, fix, checks run, before/after measurements, residual risk
   and any untested paths. Keep measured results separate from hypotheses.
   A clean lint score alone cannot establish that the requested design is correct.
