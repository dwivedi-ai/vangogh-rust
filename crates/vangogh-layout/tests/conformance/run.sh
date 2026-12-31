#!/usr/bin/env sh
# Run the CSS conformance suite (needs headless Chrome; VANGOGH_CHROME overrides the binary).
set -e
cd "$(dirname "$0")/../../../.."
exec cargo test -p vangogh-layout --test conformance -- --ignored --nocapture "$@"
