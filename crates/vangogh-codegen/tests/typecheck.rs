//! The generated React / Tailwind TSX type-checks under `strict` with React's types (the web
//! app's `tsc` and `@types/react`). Needs `pnpm install` to have run, so it is ignored by default:
//!
//! ```sh
//! cargo test -p vangogh-codegen --test typecheck -- --ignored --nocapture
//! ```
//!
//! Files land in `target/tmp/vangogh-codegen-tsc/`. Code-linked components resolve to stubs.

mod common;

use std::path::PathBuf;
use std::process::Command;

use vangogh_codegen::{Options, Target, emit_files, lower};

#[test]
#[ignore = "needs the web app's node_modules (tsc, @types/react); run with --ignored"]
fn generated_tsx_typechecks() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let web = repo.join("apps/web/node_modules");
    let tsc = web.join(".bin/tsc");
    assert!(tsc.exists(), "run `pnpm install` first ({} missing)", tsc.display());
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vangogh-codegen-tsc");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("components")).unwrap();
    let mut files = Vec::new();
    // The fixtures, and the page of what the canvas draws beyond them (masks, SVG filters, …).
    for f in common::all().into_iter().chain([common::canvas_features()]) {
        let ir = lower(&f.doc, f.root, &f.provider).unwrap();
        for t in [Target::React, Target::Tailwind] {
            let sub = dir.join(f.name).join(t.name());
            std::fs::create_dir_all(&sub).unwrap();
            for file in emit_files(&ir, t, &Options::default()) {
                std::fs::write(sub.join(&file.path), &file.contents).unwrap();
                if file.path.ends_with(".tsx") {
                    files.push(sub.join(&file.path));
                }
            }
        }
    }
    std::fs::write(
        dir.join("css.d.ts"),
        "declare module \"*.module.css\" {\n  const classes: Record<string, string>;\n  export default classes;\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("components/Switch.tsx"),
        "export function Switch(props: { className?: string; checked?: boolean; label?: string; size?: \"sm\" | \"md\" }) {\n  return <div className={props.className} />;\n}\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    for (file, name) in [("card", "Card"), ("icon", "Icon")] {
        std::fs::write(
            dir.join(format!("ui/{file}.tsx")),
            format!("export function {name}(props: {{ className?: string }}) {{\n  return <div className={{props.className}} />;\n}}\n"),
        )
        .unwrap();
    }
    let types = web.join("@types/react");
    let tsconfig = serde_json::json!({
        "compilerOptions": {
            "strict": true,
            "noEmit": true,
            "jsx": "react-jsx",
            "target": "ES2022",
            "module": "ESNext",
            "moduleResolution": "Bundler",
            "skipLibCheck": true,
            "types": [],
            "paths": {
                "@/components/*": ["./components/*"],
                "@/ui/*": ["./ui/*"],
                "react": [types.join("index.d.ts")],
                "react/jsx-runtime": [types.join("jsx-runtime.d.ts")]
            }
        },
        "include": ["**/*.tsx", "css.d.ts"]
    });
    std::fs::write(dir.join("tsconfig.json"), serde_json::to_string_pretty(&tsconfig).unwrap()).unwrap();
    let out = Command::new(&tsc).arg("-p").arg(dir.join("tsconfig.json")).output().expect("run tsc");
    let log = String::from_utf8_lossy(&out.stdout);
    println!("{log}");
    println!("{} TSX files type-checked in {}", files.len(), dir.display());
    assert!(out.status.success(), "tsc reported errors (see above)");
    assert!(files.len() >= 14);
}
