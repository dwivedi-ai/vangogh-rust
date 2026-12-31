#!/usr/bin/env sh
# HTML/CSS fidelity check: generated HTML rendered by headless Chrome must match the IR's boxes
# within 0.5 px (VANGOGH_CHROME overrides the browser binary).
set -e
cd "$(dirname "$0")/../../../.."
exec cargo test -p vangogh-codegen --test fidelity -- --ignored --nocapture "$@"
