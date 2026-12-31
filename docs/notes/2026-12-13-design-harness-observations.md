# vanGogh design agent review

**Recorded 13 December 2026 at 04:33 IST (12 December, 23:03 UTC).** All run times below use IST on 13 December. The recommendations are open.

**Finding.** Codex chose the illustrated layer icons and restored a blue selection stripe. vanGogh then blocked a valid attempt to remove the stripe from a selected row. The run history also shows lost design context, weak feedback on design-system regressions and repeated inspection work. Changing models alone would leave the scope failure in place.

## What prompted the investigation

The designer repeatedly had to redirect work from the sample checkout to the editor around it, call out a misaligned 75% zoom label, question decorative layer icons and request removal of a blue edge. Earlier requests had already asked for neutral charcoal, restrained focus treatment and consistent use of the design foundations.

I compared the classic editor's saved `t1` conversations, initial contexts, tool inputs and results, verification records and saved node data. These runs used Codex `gpt-6.3-astra` on the classic editor at port 18643, backed by port 18642. Run suffixes identify the local receipts without copying private transcripts. The source links below point to the current checkout. They help explain the observations, but do not establish identical behavior in the newer build on port 7410 or in Claude Code.

## Run evidence

| Start | Run suffix | Task | Duration | Tool steps | Layer reads | Snapshots | Result |
|---|---|---|---:|---:|---:|---:|---|
| 03:54:44 | `77HMC64K` | Improve the editor | 12m 52s | 260 | 148 | 18 | Added illustrated thumbnails and restored a left stroke |
| 04:10:20 | `4WWBPK42` | Reconsider layer icons | 9m 00s | 257 | 167 | 20 | Replaced illustrations with reusable symbols and added filters and counts |
| 04:21:20 | `6WF95QXJ` | Remove the selected row's blue edge | 2m 10s | 24 | 10 | 8 | Four rejected edits, no canvas change |
| 04:25:43 | `28R9AP8R` | Check the whole file for similar styling | 3m 29s | 543 | 524 | 10 | Applied at 04:29:12. All five affected rows had no stroke in the saved file |

Layer reads count `get_node`, `get_outline` and `find_layers` attempts. Steps include failed calls. Earlier runs such as `K2DWNSES` and `9G4EPS33` explicitly hit the local 60-call limit. None of the four runs above recorded an early stop. Removing a cap and reducing repeated work are separate engineering tasks.

## Causes, inferences and proposed fixes

### 1. Preserve approved design decisions across sessions

**Evidence.** The first run's handoff carried the request count, acceptance status and last question. It omitted the earlier preferences about charcoal, focus decoration and hardcoded values. The [local summary](../../crates/vangogh-server/src/handoff.rs#L137) records counts and outcome. The saved handoff cannot establish everything the model knew through other channels.

**Inference and fix.** A new conversation can lose the rationale behind earlier edits. Carry approved project preferences and relevant decisions forward with their scope and source. Let the designer inspect, revise or remove them. Verify that a new thread can recover the rules without treating every rejection as a permanent instruction.

### 2. Separate editor UI from example artwork

**Evidence.** In `XZJT582T`, the agent acknowledged misreading the target after the designer redirected it away from Payment. The [style digest](../../crates/vangogh-ai/src/context.rs#L35) recommends frequently used values. The whole-file prompt mixed editor tokens with raw colours used by the artwork.

**Inference and fix.** Frequency alone can make artwork look like brand guidance. Identify the intended surface, its owning component and its applicable variables. Label surrounding examples as context. Test an editor-only request against a document containing checkout artwork and verify the artwork is unchanged.

### 3. Use design-system checks alongside visual review

**Evidence.** The redesign recorded zero lint issues after fixes, yet [verification](../../crates/vangogh-ai/src/verify.rs#L297) counted 85 newly unbound solid-colour usages. The share bound to variables or styles on affected screens fell from 79.58% to 77.07%. Those are usages, not 85 distinct colours. The zoom label also needed a separate alignment correction in `V08XY72A`.

**Inference and fix.** Clean lint and multiple snapshots give limited assurance about visual quality. Surface new unbound values, compare nearby alignment at actual size and show the relevant before-and-after crop. Distinguish permitted artwork colours from regressions in editor components.

### 4. Reduce duplicate inspection

**Evidence.** The whole-file cleanup made 470 individual node reads. Before the first edit at step 488, it made 442 such reads for 240 distinct inputs. All 202 reads in steps 279–480 repeated earlier inputs and returned identical results. A valid stroke query had already succeeded at step 4.

**Inference and fix.** The model repeated work. The receipts do not establish why or how much time it cost. Return requested fields in [layer searches](../../crates/vangogh-ai/src/find.rs#L16), support grouped inspection and reuse unchanged results within the same readable scope and document revision. Test that manual edits invalidate stale results. Track duplicate reads, elapsed time and final accuracy together.

### 5. Let scoped edits record instance overrides safely

**Confirmed cause.** The selected Payment row was `2447687654:2405161620`. Editing it requires [override bookkeeping](../../crates/vangogh-commands/src/overrides.rs#L27) on its enclosing Editor/Layers instance `452:3`. The [scope check](../../crates/vangogh-ai/src/agent.rs#L1328) rejected the parent operation four times, including a stroke-only request targeting just the row. The run ended as completed with no edit. The later whole-file request succeeded.

**Fix and test.** Permit only engine-generated override bookkeeping proven to affect the authorized child and property. Keep direct parent, sibling and master changes blocked. Test undo and redo, and report a blocked edit distinctly from a successful change.

### 6. Catch reintroduced styling

**Evidence.** Run `TX1KY7HM` removed the stroke on Payment in component row `419:117`. The redesign read an empty stroke list at step 32 and explicitly restored a 2 px left focus stroke at step 86. The designer's explicit objection to that stripe came later.

**Inference and fix.** Reversing an earlier simplification can be deliberate or accidental. Compare changed component states with prior decisions and flag reversals of approved rules. Preserve keyboard focus visibility when simplifying selected-row styling.

### 7. Evaluate whether a design choice serves the product

**Evidence.** At step 141 the model authored seven miniature illustrations, including a basket, river and lorry. The correction used reusable device and layer symbols. It also expanded the work to filters and review counts.

**Inference and fix.** The model had latitude under a broad request. Ask it to establish what a cue communicates, which real data produces it and how it behaves for an unfamiliar layer. Prefer accurate type symbols or real content previews. Keep unrelated feature additions separate from focused corrections.

## Handoff warning

At 04:33, the saved `t1` file had zero illustrated screen-thumbnail layers and zero remaining instances of the identified blue left stroke. The `Atelier` copy saved at 04:17:35 still had 28 thumbnail layers and three matching strokes. The copy predates both corrections. Compare the two before using either as the frontend reference, preserving edits made independently in either file.

This review inspected existing records and saved node properties. It did not rerun a provider, change either design, test the proposed fixes or establish a model-to-model quality ranking.
