#!/usr/bin/env python3
"""A Codex CLI that dies at start-up, saying why on stderr."""
import sys

sys.stderr.write("starting\nerror: the configured model provider is unreachable\n")
sys.exit(1)
