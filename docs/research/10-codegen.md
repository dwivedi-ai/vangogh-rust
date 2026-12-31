# 10 — Codegen: what it is and what to do with it

*2026-11-20. Code analysis of `vangogh-codegen` and its entry points, its committed golden output, and industry
evidence ([`13-industry-research.md`](13-industry-research.md) §5).*

## What it is

A pipeline `lower()` → `IrDocument` → `emit` (`vangogh-codegen/src/lib.rs:1-20`) that turns design layers into new
standalone source files for six targets: html, tailwind, react, swiftui, compose, and the IR itself
(`:58-74`). About 7.5k production LOC, 2.8k test LOC and 12k lines of golden files.

Entry points:
- Inspect ▸ Code (`CodeSection.tsx`) → `GET /api/files/:id/code` (`server/src/code.rs`)
- CLI `vangogh codegen` (`vangogh-cli/src/main.rs:104, 336`)
- The read-only AI tool `generate_code` (`vangogh-ai/src/codegen.rs`; `tools.rs:47`), also exposed through MCP
  (`vangogh-mcp/src/tools.rs:149`)

## What it produces

The committed golden output, checked byte-for-byte by the golden test **(verified)** —
`crates/vangogh-codegen/tests/golden/login/tailwind/Login.tsx`:

```tsx
export default function Login() {
  // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
  return (
    <div className="relative w-[393px] h-[852px] bg-white overflow-hidden">
      <p className="absolute left-6 top-24 font-['Geist',sans-serif] text-[28px] font-semibold leading-[34px] whitespace-nowrap text-[#111111]">Welcome back</p>
      <div className="absolute left-6 top-[190px] w-[345px] h-12 bg-[#F5F5F7] rounded-[10px] outline ...">
        <p className="absolute left-4 top-3.5 ... text-[#9A9AA0]">you@example.com</p>
      </div>
```

The React target (`card/react/ProductCard.tsx`) produces names like
`styles.designWithAnAiThatEditsThroughTheSameCommandsYouDo`, `styles.text12Mo`, `styles.getStarted2`, and a CSS
reset preamble in every module.

## Why it isn't usable in real work

1. **New standalone files only.** Each is `export default function X()` with no props and hard-coded strings. The
   email input is a `<p>`; the "Sign in" button is a `div`.
2. **Absolute positioning** wherever a frame lacks auto layout — and Lens captures are exactly that case (pinned
   sizes, one text layer per line, absolute fallback), so a captured screen regenerates *worse* code than the code
   it came from.
3. **Names come from layer text.**
4. **It doesn't know the user's stack.** Tailwind v3 default-scale or arbitrary values; never reads
   `tailwind.config` or `@theme`. Tokens appear only if the design binds vanGogh variables. Components map to the
   user's own only when a designer manually sets `semantics.codeLink` (`lower.rs:237`; `ir.rs:843-851`), which
   Lens never sets.
5. **No link to existing code.** `IrNode.source` is a design node id, not a file location. It outputs whole files,
   never a patch.

## The industry agrees

- Figma's Code Connect benchmark (2026-08-05): with component mappings, task time −19.6%, tokens −29.5%, quality
  2 → 3 of 4; **mapping coverage was "the single biggest factor"**; without mappings agents rebuild UI from
  primitives — "visually close" but "not even functional".
- Thoughtworks Radar Vol 35 (2026-11-04): Code Connect at Trial; "Figma-to-code generation is only as reliable as
  the underlying design system"; per component, not per screen.
- Raw exports get thrown away for the same reasons as above (absolute positioning, no component boundaries, no
  tokens/state/logic; cleaning costs more than rewriting).
- The market converged on **an agent edits the real repo with the design as the spec, ending in a reviewable
  change** (Figma Make on local code, Builder Fusion, Onlook, Cursor, AI Studio's GitHub sync).

## What to do with it

1. **Keep the IR; repurpose it as the spec.** The IR is a typed description of layout intent: stack or grid, gap,
   padding, hug/fill/fixed sizing, alignment, token references, semantics and component props. A before/after IR
   diff ("node X: gap 16 → 24, fill token primary → accent, text changed") is a precise, framework-neutral
   instruction for an agent editing real code — much better than a screenshot. This becomes Lens's design → code
   path ([`09-lens.md`](09-lens.md), L5).
2. **Get Code Connect for free from Lens.** Lens's source map tells every captured layer its component and
   file:line. That fills `codeLink` automatically, which is exactly the mapping Figma's study found decisive.
3. **Shrink the emitters.** Keep a copyable CSS/JSX snippet in Inspect (like Dev Mode's CSS panel). Delete or
   feature-gate SwiftUI and Compose (~2k lines). Unify the two auto-layout → CSS mappings
   (`vangogh-layout/src/css.rs` vs `codegen/src/emit/web.rs:750-840`) and the TS `cssFor` in Inspect into one.
4. **Keep a greenfield export** (prototype → starter project) only if it's wanted later; it's not the main path.
